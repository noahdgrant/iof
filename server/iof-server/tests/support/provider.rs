//! A test OIDC provider on a local port: its discovery document, its keys (one P-256 and
//! one RSA key), and a token endpoint that answers the codes a test gives it.
//!
//! `rsa-test-key.pk8` beside this file is a 2048-bit RSA key made for these tests only,
//! in PKCS#8 DER, because `ring` signs with RSA but cannot make a key.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL;
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair, RsaPublicKeyComponents};
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub const CLIENT_ID: &str = "iof-ui";
pub const CLIENT_SECRET: &str = "client-secret";

pub struct TestProvider {
    pub server: MockServer,
    pub issuer: String,
    ec: SigningKey,
    rsa: RsaKeyPair,
}

impl TestProvider {
    /// A provider that publishes its discovery document and both keys.
    pub async fn start() -> Self {
        let provider = Self::unpublished().await;
        provider.publish().await;
        provider
    }

    /// A provider that answers nothing yet.
    pub async fn unpublished() -> Self {
        let server = MockServer::start().await;
        let issuer = server.uri();
        Self {
            server,
            issuer,
            ec: SigningKey::from_slice(&[0x22; 32]).unwrap(),
            rsa: RsaKeyPair::from_pkcs8(include_bytes!("rsa-test-key.pk8")).unwrap(),
        }
    }

    pub fn discovery(&self) -> Value {
        json!({
            "issuer": self.issuer,
            "authorization_endpoint": format!("{}/authorize", self.issuer),
            "token_endpoint": format!("{}/token", self.issuer),
            "jwks_uri": format!("{}/jwks", self.issuer),
        })
    }

    pub fn jwks(&self) -> Value {
        let point = self.ec.verifying_key().to_encoded_point(false);
        let rsa = RsaPublicKeyComponents::<Vec<u8>>::from(self.rsa.public());
        json!({"keys": [
            {
                "kty": "EC", "crv": "P-256", "kid": "ec-1", "use": "sig", "alg": "ES256",
                "x": BASE64URL.encode(point.x().unwrap()),
                "y": BASE64URL.encode(point.y().unwrap()),
            },
            {
                "kty": "RSA", "kid": "rsa-1", "use": "sig",
                "n": BASE64URL.encode(&rsa.n),
                "e": BASE64URL.encode(&rsa.e),
            },
        ]})
    }

    pub async fn publish(&self) {
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(self.discovery()))
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/jwks"))
            .respond_with(ResponseTemplate::new(200).set_body_json(self.jwks()))
            .mount(&self.server)
            .await;
    }

    /// Claims for a token this provider issues to `CLIENT_ID`, valid until `exp`.
    pub fn claims(&self, subject: &str, nonce: &str, exp: i64) -> Value {
        json!({
            "iss": self.issuer,
            "aud": CLIENT_ID,
            "sub": subject,
            "exp": exp,
            "iat": exp - 600,
            "nonce": nonce,
        })
    }

    /// A token with `header` and `claims`, signed with ES256 by the P-256 key.
    pub fn es256_with(&self, header: Value, claims: &Value) -> String {
        let signed = signed_part(&header, claims);
        let signature: p256::ecdsa::Signature = self.ec.sign(signed.as_bytes());
        format!("{signed}.{}", BASE64URL.encode(signature.to_bytes()))
    }

    pub fn es256(&self, claims: &Value) -> String {
        self.es256_with(json!({"alg": "ES256", "kid": "ec-1"}), claims)
    }

    /// A token signed with RS256 by the RSA key.
    pub fn rs256(&self, claims: &Value) -> String {
        let signed = signed_part(&json!({"alg": "RS256", "kid": "rsa-1"}), claims);
        let mut signature = vec![0; self.rsa.public().modulus_len()];
        self.rsa
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .unwrap();
        format!("{signed}.{}", BASE64URL.encode(signature))
    }

    /// Answers a code exchange for `code` from `CLIENT_ID` with `id_token`.
    pub async fn answer_code(&self, code: &str, id_token: &str) {
        let basic = base64::engine::general_purpose::STANDARD
            .encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"));
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(header("authorization", format!("Basic {basic}").as_str()))
            .and(body_string_contains(format!("code={code}")))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code_verifier="))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id_token": id_token, "token_type": "Bearer"})),
            )
            .mount(&self.server)
            .await;
    }
}

fn signed_part(header: &Value, claims: &Value) -> String {
    format!(
        "{}.{}",
        BASE64URL.encode(header.to_string()),
        BASE64URL.encode(claims.to_string())
    )
}
