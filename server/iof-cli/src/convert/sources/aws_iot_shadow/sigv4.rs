//! AWS Signature Version 4, as AWS IoT's control and data planes take it: a header that
//! signs the method, the URL, the headers and the body with a key made from the secret
//! access key, the date, the region and the service. It is the documented algorithm, held
//! to AWS's published test vectors, so the converter needs no AWS SDK.

use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use reqwest::header::{HeaderName, HeaderValue};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::convert::Secret;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// The AWS credentials a call is signed with.
pub struct Keys {
    pub access_key_id: Secret,
    pub secret_access_key: Secret,
    /// For temporary credentials, sent as `x-amz-security-token`.
    pub session_token: Option<Secret>,
}

/// What a request is signed for.
pub struct Scope<'a> {
    pub region: &'a str,
    /// The service's signing name, such as `iot` or `iotdata`.
    pub service: &'a str,
}

/// Signs `request` at `now`: sets `x-amz-date`, `x-amz-security-token` with temporary
/// credentials, and `authorization`, which is marked sensitive.
pub fn sign(
    request: &mut reqwest::Request,
    keys: &Keys,
    scope: &Scope,
    now: SystemTime,
) -> Result<(), Error> {
    let time = amz_date(now);
    let invalid = |what: &str| Error::CannotRun(format!("the {what} is not valid in a header"));
    let headers = request.headers_mut();
    headers.insert(
        HeaderName::from_static("x-amz-date"),
        HeaderValue::from_str(&time).expect("a date is ASCII"),
    );
    if let Some(token) = &keys.session_token {
        let mut value =
            HeaderValue::from_str(token.expose()).map_err(|_| invalid("AWS session token"))?;
        value.set_sensitive(true);
        headers.insert(HeaderName::from_static("x-amz-security-token"), value);
    }
    let url = request.url();
    let host = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_owned(),
    };
    let mut signed: Vec<(String, String)> = vec![("host".to_owned(), host)];
    for (name, value) in request.headers() {
        let value = value.to_str().map_err(|_| invalid(name.as_str()))?;
        signed.push((name.as_str().to_owned(), value.to_owned()));
    }
    let body = request
        .body()
        .and_then(reqwest::Body::as_bytes)
        .unwrap_or_default();
    let request_text = Request {
        method: request.method().as_str(),
        path: url.path(),
        query: url.query().unwrap_or_default(),
        headers: &signed,
        body,
    };
    let authorization = authorization(&request_text, keys, scope, &time);
    let mut value = HeaderValue::from_str(&authorization).map_err(|_| invalid("AWS access key ID"))?;
    value.set_sensitive(true);
    request
        .headers_mut()
        .insert(reqwest::header::AUTHORIZATION, value);
    Ok(())
}

/// A request as signed: its path and query as they are sent, encoded.
pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    /// Every header to sign, `host` included, by any case of its name.
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
}

/// The `authorization` header's value for `request` at `time`, `YYYYMMDDTHHMMSSZ`.
pub fn authorization(request: &Request, keys: &Keys, scope: &Scope, time: &str) -> String {
    let date = &time[..8];
    let mut headers: Vec<(String, String)> = request
        .headers
        .iter()
        .map(|(name, value)| {
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            (name.to_ascii_lowercase(), value)
        })
        .collect();
    headers.sort();
    let names: Vec<&str> = headers.iter().map(|(name, _)| name.as_str()).collect();
    let signed_headers = names.join(";");
    let canonical_headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    let canonical = format!(
        "{}\n{}\n{}\n{canonical_headers}\n{signed_headers}\n{}",
        request.method,
        canonical_path(request.path),
        canonical_query(request.query),
        hex::encode(Sha256::digest(request.body)),
    );
    let credential_scope = format!("{date}/{}/{}/aws4_request", scope.region, scope.service);
    let string_to_sign = format!(
        "{ALGORITHM}\n{time}\n{credential_scope}\n{}",
        hex::encode(Sha256::digest(canonical.as_bytes()))
    );
    let key = signing_key(&keys.secret_access_key, date, scope);
    let signature = hex::encode(hmac(&key, string_to_sign.as_bytes()));
    format!(
        "{ALGORITHM} Credential={}/{credential_scope}, SignedHeaders={signed_headers}, \
         Signature={signature}",
        keys.access_key_id.expose()
    )
}

/// The key derived for `date`, `YYYYMMDD`, and the scope.
fn signing_key(secret: &Secret, date: &str, scope: &Scope) -> Vec<u8> {
    let key = hmac(
        format!("AWS4{}", secret.expose()).as_bytes(),
        date.as_bytes(),
    );
    let key = hmac(&key, scope.region.as_bytes());
    let key = hmac(&key, scope.service.as_bytes());
    hmac(&key, b"aws4_request")
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// The path as sent with each segment encoded once more, as every service but S3 takes it.
fn canonical_path(path: &str) -> String {
    if path.is_empty() {
        return "/".to_owned();
    }
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// The query's names and values, decoded, encoded as AWS encodes them and sorted.
fn canonical_query(query: &str) -> String {
    let mut pairs: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (encode(&decode(name)), encode(&decode(value)))
        })
        .collect();
    pairs.sort();
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// `text` with every byte but the unreserved ones, `A-Z a-z 0-9 - _ . ~`, as `%XX`.
pub fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// `text` with each `%XX` as its byte. A `+` stays a `+`.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                at += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// `now` as `YYYYMMDDTHHMMSSZ` in UTC.
fn amz_date(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let days = i64::try_from(seconds / 86_400).expect("the date fits");
    let of_day = seconds % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60
    )
}

/// The year, month and day of the day `days` after 1970-01-01, by Howard Hinnant's
/// `civil_from_days`.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::{Keys, Request, Scope, Secret, authorization};

    /// The credentials, time and scope of AWS's Signature Version 4 test suite.
    fn keys() -> Keys {
        Keys {
            access_key_id: Secret::new("AKIDEXAMPLE".to_owned()),
            secret_access_key: Secret::new("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".to_owned()),
            session_token: None,
        }
    }

    const TIME: &str = "20150830T123600Z";

    fn signature(method: &str, path: &str, query: &str, headers: &[(&str, &str)], service: &str) -> String {
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let request = Request {
            method,
            path,
            query,
            headers: &headers,
            body: b"",
        };
        let scope = Scope {
            region: "us-east-1",
            service,
        };
        let header = authorization(&request, &keys(), &scope, TIME);
        header.rsplit_once("Signature=").unwrap().1.to_owned()
    }

    const VANILLA: &[(&str, &str)] = &[
        ("Host", "example.amazonaws.com"),
        ("X-Amz-Date", TIME),
    ];

    #[test]
    fn the_published_vectors_sign_as_aws_says() {
        // get-vanilla
        assert_eq!(
            signature("GET", "/", "", VANILLA, "service"),
            "5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
        // get-vanilla-query-order-key-case
        assert_eq!(
            signature("GET", "/", "Param2=value2&Param1=value1", VANILLA, "service"),
            "b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500"
        );
        // get-utf8: the suite gives the path before encoding, which signing encodes once.
        assert_eq!(
            signature("GET", "/ሴ", "", VANILLA, "service"),
            "8318018e0b0f223aa2bbf98705b62bb787dc9c0e678f255a891fd03141be5d85"
        );
        // The worked example of AWS's guide to signing a request, IAM's ListUsers.
        assert_eq!(
            signature(
                "GET",
                "/",
                "Action=ListUsers&Version=2010-05-08",
                &[
                    ("Content-Type", "application/x-www-form-urlencoded; charset=utf-8"),
                    ("Host", "iam.amazonaws.com"),
                    ("X-Amz-Date", TIME),
                ],
                "iam",
            ),
            "5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7"
        );
    }

    #[test]
    fn the_header_names_the_key_scope_and_headers_and_never_the_secret() {
        let header = authorization(
            &Request {
                method: "GET",
                path: "/",
                query: "",
                headers: &[("Host".to_owned(), "example.amazonaws.com".to_owned())],
                body: b"",
            },
            &keys(),
            &Scope {
                region: "eu-west-1",
                service: "iotdata",
            },
            TIME,
        );
        assert!(
            header.starts_with(
                "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/eu-west-1/iotdata/aws4_request, \
                 SignedHeaders=host, Signature="
            ),
            "{header}"
        );
        assert!(!header.contains("wJalr"), "{header}");
    }

    #[test]
    fn a_query_is_signed_decoded_and_encoded_as_aws_encodes_it() {
        assert_eq!(super::canonical_query("b=2&a=x%2By+z&a=%2F"), "a=%2F&a=x%2By%2Bz&b=2");
        assert_eq!(super::canonical_path("/things/a%3Ab/shadow"), "/things/a%253Ab/shadow");
    }

    #[test]
    fn the_date_is_utc_in_aws_form() {
        let at = |seconds| super::amz_date(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(1_440_938_160), TIME);
        assert_eq!(at(951_782_400), "20000229T000000Z");
        assert_eq!(at(0), "19700101T000000Z");
    }
}
