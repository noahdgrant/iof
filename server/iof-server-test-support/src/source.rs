//! A local HTTPS server that publishes plugins, and publishers with keys made for the test.

use std::collections::HashMap;
use std::io::Cursor;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::IntoResponse;
use axum_server::tls_rustls::RustlsConfig;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha2::{Digest, Sha256};

/// Who signs plugins.
pub struct Publisher {
    /// The base64 line of its `minisign.pub`.
    pub key: String,
    pub fingerprint: String,
    pair: minisign::KeyPair,
}

impl Default for Publisher {
    fn default() -> Self {
        Self::new()
    }
}

impl Publisher {
    pub fn new() -> Self {
        let pair = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let key = pair.pk.to_base64();
        let bytes = BASE64.decode(&key).unwrap();
        Self {
            fingerprint: hex::encode(Sha256::digest(&bytes[10..])),
            key,
            pair,
        }
    }

    /// A `.minisig` file over `data` with this trusted comment.
    pub fn sign_as(&self, data: &[u8], trusted_comment: &str) -> String {
        minisign::sign(
            Some(&self.pair.pk),
            &self.pair.sk,
            Cursor::new(data),
            Some(trusted_comment),
            None,
        )
        .unwrap()
        .into_string()
    }

    pub fn sign(&self, component: &[u8], name: &str, version: &str) -> String {
        self.sign_as(
            component,
            &format!("iof-plugin name:{name} version:{version}"),
        )
    }
}

#[derive(Clone)]
enum Answer {
    Bytes(Vec<u8>),
    Status(StatusCode),
    Redirect(String),
    /// Answers 503 this many times, then the bytes.
    Flaky(u32, Vec<u8>),
    /// Answers 403 as a forge that limits the rate does this many times, then the bytes.
    Limited(u32, Vec<u8>),
    /// Closes the connection with no answer.
    Drop,
    /// Closes the connection partway through the answer.
    Cut,
    /// Answers with more headers than a client reads.
    Overfull,
}

#[derive(Clone, Default)]
struct Files {
    served: Arc<Mutex<HashMap<String, Answer>>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// The `User-Agent` of each request.
    agents: Arc<Mutex<Vec<String>>>,
}

pub struct Source {
    /// `https://127.0.0.1:<port>`.
    pub url: String,
    /// The certificate that signs the server's, in DER and PEM.
    pub root: Vec<u8>,
    pub pem: String,
    files: Files,
}

async fn answer(
    State(files): State<Files>,
    uri: Uri,
    headers: HeaderMap,
) -> axum::response::Response {
    let path = uri.path().to_owned();
    files.asked.lock().unwrap().push(path.clone());
    let agent = headers
        .get(header::USER_AGENT)
        .and_then(|agent| agent.to_str().ok())
        .unwrap_or_default();
    files.agents.lock().unwrap().push(agent.to_owned());
    let mut served = files.served.lock().unwrap();
    // What is published with a query answers only that query.
    let whole = uri.path_and_query().map_or("", |whole| whole.as_str());
    let key = if served.contains_key(whole) {
        whole.to_owned()
    } else {
        path
    };
    match served.get_mut(&key) {
        Some(Answer::Bytes(bytes)) => bytes.clone().into_response(),
        Some(Answer::Status(status)) => status.into_response(),
        Some(Answer::Redirect(to)) => {
            (StatusCode::FOUND, [(header::LOCATION, to.clone())]).into_response()
        }
        Some(Answer::Flaky(0, bytes)) => bytes.clone().into_response(),
        Some(Answer::Flaky(left, _)) => {
            *left -= 1;
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Some(Answer::Limited(0, bytes)) => bytes.clone().into_response(),
        Some(Answer::Limited(left, _)) => {
            *left -= 1;
            (StatusCode::FORBIDDEN, [("x-ratelimit-remaining", "0")]).into_response()
        }
        Some(Answer::Drop) => {
            drop(served);
            panic!("the connection is dropped");
        }
        Some(Answer::Cut) => {
            let part: [Result<&str, std::io::Error>; 2] = [
                Ok("part"),
                Err(std::io::Error::other("the answer is cut off")),
            ];
            Body::from_stream(futures_util::stream::iter(part)).into_response()
        }
        Some(Answer::Overfull) => {
            let mut headers = HeaderMap::new();
            for _ in 0..200 {
                headers.append(header::VARY, HeaderValue::from_static("accept"));
            }
            headers.into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

impl Source {
    pub fn start() -> Self {
        let issued = rcgen::generate_simple_self_signed(["127.0.0.1".to_string()]).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![issued.cert.der().clone()], key.into())
            .unwrap();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("https://{}", listener.local_addr().unwrap());
        let files = Files::default();
        let router = Router::new().fallback(answer).with_state(files.clone());
        // Its own thread and runtime, so a test with none can use it too.
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    axum_server::from_tcp_rustls(
                        listener,
                        RustlsConfig::from_config(Arc::new(tls)),
                    )
                    .unwrap()
                    .serve(router.into_make_service())
                    .await
                    .unwrap();
                });
        });
        Self {
            url,
            root: issued.cert.der().to_vec(),
            pem: issued.cert.pem(),
            files,
        }
    }

    fn answer(&self, path: &str, answer: Answer) {
        self.files
            .served
            .lock()
            .unwrap()
            .insert(path.to_owned(), answer);
    }

    pub fn put(&self, path: &str, bytes: &[u8]) {
        self.answer(path, Answer::Bytes(bytes.to_vec()));
    }

    pub fn status(&self, path: &str, status: StatusCode) {
        self.answer(path, Answer::Status(status));
    }

    pub fn redirect(&self, path: &str, to: &str) {
        self.answer(path, Answer::Redirect(to.to_owned()));
    }

    pub fn flaky(&self, path: &str, times: u32, bytes: &[u8]) {
        self.answer(path, Answer::Flaky(times, bytes.to_vec()));
    }

    pub fn limited(&self, path: &str, times: u32, bytes: &[u8]) {
        self.answer(path, Answer::Limited(times, bytes.to_vec()));
    }

    pub fn agents(&self) -> Vec<String> {
        self.files.agents.lock().unwrap().clone()
    }

    pub fn drop_connection(&self, path: &str) {
        self.answer(path, Answer::Drop);
    }

    pub fn cut_off(&self, path: &str) {
        self.answer(path, Answer::Cut);
    }

    pub fn overfill(&self, path: &str) {
        self.answer(path, Answer::Overfull);
    }

    pub fn remove(&self, path: &str) {
        self.files.served.lock().unwrap().remove(path);
    }

    /// Publishes `component` at `path` with its checksum and `signature`, and returns its
    /// URL.
    pub fn publish(&self, path: &str, component: &[u8], signature: &str) -> String {
        self.put(path, component);
        let sums = format!("{}  plugin.wasm\n", sha256(component));
        self.put(&format!("{path}.sha256"), sums.as_bytes());
        self.put(&format!("{path}.minisig"), signature.as_bytes());
        format!("{}{path}", self.url)
    }

    /// Every path asked for so far.
    pub fn asked(&self) -> Vec<String> {
        self.files.asked.lock().unwrap().clone()
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
