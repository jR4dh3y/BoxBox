//! AWS Signature Version 4, as S3 checks it: a canonical request, the
//! string to sign, and a key derived from the secret for the day, region
//! and service. Checked against AWS's published test vectors.

use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::{Digest as _, Sha256};

/// An access key ID and its secret.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Keys {
    pub id: String,
    pub secret: String,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Keys").field("id", &self.id).finish_non_exhaustive()
    }
}

/// The SHA-256 of an empty body.
pub(crate) const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// What is signed of a request.
pub(crate) struct Request<'a> {
    pub method: &'a str,
    /// The path as sent, each segment already `encode`d.
    pub path: &'a str,
    /// Query pairs before encoding.
    pub query: &'a [(&'a str, String)],
    /// Every header here is signed, `host` among them.
    pub headers: &'a [(&'a str, String)],
    /// The body's SHA-256 in hex.
    pub payload: &'a str,
}

/// Where and when a signature holds.
pub(crate) struct Scope<'a> {
    pub region: &'a str,
    pub service: &'a str,
    pub time: DateTime<Utc>,
}

/// `x-amz-date`'s form.
pub(crate) fn amz_date(time: DateTime<Utc>) -> String {
    time.format("%Y%m%dT%H%M%SZ").to_string()
}

/// The `Authorization` header that signs `request`.
pub(crate) fn authorization(request: &Request<'_>, scope: &Scope<'_>, keys: &Keys) -> String {
    let (canonical, signed) = canonical_request(request);
    let day = scope.time.format("%Y%m%d").to_string();
    let credential_scope = format!("{day}/{}/{}/aws4_request", scope.region, scope.service);
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{}\n{credential_scope}\n{}", amz_date(scope.time), sha256_hex(canonical.as_bytes()));
    let key = [day.as_str(), scope.region, scope.service, "aws4_request"].iter().fold(format!("AWS4{}", keys.secret).into_bytes(), |key, part| hmac(&key, part.as_bytes()));
    let signature = hex::encode(hmac(&key, string_to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed}, Signature={signature}", keys.id)
}

/// The canonical request, and the names of the headers it signs.
fn canonical_request(request: &Request<'_>) -> (String, String) {
    let mut headers: Vec<(String, String)> = request.headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), squeeze(value))).collect();
    headers.sort();
    let listed: String = headers.iter().map(|(name, value)| format!("{name}:{value}\n")).collect();
    let signed = headers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(";");
    let canonical = format!("{}\n{}\n{}\n{listed}\n{signed}\n{}", request.method, request.path, query(request.query), request.payload);
    (canonical, signed)
}

/// A header value trimmed, with each run of spaces made one.
fn squeeze(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The query string as sent and as signed: each name and value encoded,
/// sorted by name, then value.
pub(crate) fn query(pairs: &[(&str, String)]) -> String {
    let mut encoded: Vec<(String, String)> = pairs.iter().map(|(name, value)| (encode(name, false), encode(value, false))).collect();
    encoded.sort();
    encoded.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("&")
}

/// `text` URI-encoded as SigV4 asks: letters, digits and `-._~` stay, `/`
/// stays when `slash` is set, and every other byte becomes `%XX`.
pub(crate) fn encode(text: &str, slash: bool) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => encoded.push(byte as char),
            b'/' if slash => encoded.push('/'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(&Sha256::digest(bytes)[..])
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    /// The `aws-signing-test-suite` (awslabs/aws-c-auth) credentials and time.
    fn suite() -> (Keys, DateTime<Utc>) {
        (Keys { id: "AKIDEXAMPLE".into(), secret: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".into() }, at("2015-08-30T12:36:00Z"))
    }

    fn signature(authorization: &str) -> &str {
        authorization.rsplit_once("Signature=").unwrap().1
    }

    /// A vector from the suite: a GET to example.amazonaws.com for "service" in us-east-1.
    fn suite_case(path: &str, query: &[(&str, String)], extra: &[(&str, String)]) -> (String, String) {
        let (keys, time) = suite();
        let mut headers = vec![("Host", "example.amazonaws.com".to_string()), ("X-Amz-Date", amz_date(time))];
        headers.extend(extra.iter().cloned());
        let request = Request { method: "GET", path, query, headers: &headers, payload: EMPTY_SHA256 };
        let (canonical, _) = canonical_request(&request);
        (canonical, authorization(&request, &Scope { region: "us-east-1", service: "service", time }, &keys))
    }

    #[test]
    fn the_signing_suites_vectors() {
        let (canonical, signed) = suite_case("/", &[], &[]);
        assert_eq!(canonical, "GET\n/\n\nhost:example.amazonaws.com\nx-amz-date:20150830T123600Z\n\nhost;x-amz-date\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(signed, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
        // get-vanilla-query-order-key-case: names sort by their bytes.
        let (canonical, signed) = suite_case("/", &[("Param2", "value2".into()), ("Param1", "value1".into())], &[]);
        assert!(canonical.contains("\n/\nParam1=value1&Param2=value2\n"), "{canonical}");
        assert_eq!(signature(&signed), "b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500");
        // get-vanilla-utf8-query.
        let (canonical, signed) = suite_case("/", &[("ሴ", "bar".into())], &[]);
        assert!(canonical.contains("\n%E1%88%B4=bar\n"), "{canonical}");
        assert_eq!(signature(&signed), "2cdec8eed098649ff3a119c94853b13c643bcf08f8b0a1d91e12c9027818dd04");
        // get-utf8: the path is encoded once.
        assert_eq!(encode("/ሴ", true), "/%E1%88%B4");
        assert_eq!(signature(&suite_case("/%E1%88%B4", &[], &[]).1), "8318018e0b0f223aa2bbf98705b62bb787dc9c0e678f255a891fd03141be5d85");
        // get-header-value-trim: values are trimmed and their runs of spaces squeezed.
        let (canonical, signed) = suite_case("/", &[], &[("My-Header1", " value1".into()), ("My-Header2", "\"a   b   c\"".into())]);
        assert!(canonical.contains("my-header1:value1\nmy-header2:\"a b c\"\n"), "{canonical}");
        assert_eq!(signature(&signed), "acc3ed3afb60bb290fc8d2dd0098b9911fcaa05412b367055dee359757a9c736");
    }

    /// The examples in S3's "Signature Calculations for the Authorization Header".
    #[test]
    fn s3s_documented_examples() {
        let keys = Keys { id: "AKIAIOSFODNN7EXAMPLE".into(), secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into() };
        let time = at("2013-05-24T00:00:00Z");
        let scope = Scope { region: "us-east-1", service: "s3", time };
        let host = || ("host", "examplebucket.s3.amazonaws.com".to_string());
        let dated = |mut headers: Vec<(&'static str, String)>, payload: &str| {
            headers.push(("x-amz-content-sha256", payload.to_string()));
            headers.push(("x-amz-date", amz_date(time)));
            headers
        };

        // GET Object, with a range.
        let headers = dated(vec![host(), ("range", "bytes=0-9".into())], EMPTY_SHA256);
        let request = Request { method: "GET", path: "/test.txt", query: &[], headers: &headers, payload: EMPTY_SHA256 };
        assert_eq!(sha256_hex(canonical_request(&request).0.as_bytes()), "7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972");
        assert_eq!(
            authorization(&request, &scope, &keys),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );

        // PUT Object: a key with `$`, and a body.
        let body = sha256_hex(b"Welcome to Amazon S3.");
        assert_eq!(body, "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072");
        let headers = dated(vec![("date", "Fri, 24 May 2013 00:00:00 GMT".into()), host(), ("x-amz-storage-class", "REDUCED_REDUNDANCY".into())], &body);
        let path = format!("/{}", encode("test$file.text", true));
        assert_eq!(path, "/test%24file.text");
        let request = Request { method: "PUT", path: &path, query: &[], headers: &headers, payload: &body };
        assert_eq!(signature(&authorization(&request, &scope, &keys)), "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd");

        // GET Bucket Lifecycle: a subresource with no value.
        let headers = dated(vec![host()], EMPTY_SHA256);
        let request = Request { method: "GET", path: "/", query: &[("lifecycle", String::new())], headers: &headers, payload: EMPTY_SHA256 };
        assert_eq!(signature(&authorization(&request, &scope, &keys)), "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543");

        // GET Bucket (list objects).
        let request = Request { method: "GET", path: "/", query: &[("max-keys", "2".into()), ("prefix", "J".into())], headers: &headers, payload: EMPTY_SHA256 };
        assert_eq!(signature(&authorization(&request, &scope, &keys)), "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7");
    }

    #[test]
    fn encoding_keeps_only_unreserved_characters() {
        assert_eq!(encode("a b+c/d~e", false), "a%20b%2Bc%2Fd~e");
        assert_eq!(encode("photos/été 1.jpg", true), "photos/%C3%A9t%C3%A9%201.jpg");
        assert_eq!(encode("\u{0}\n", true), "%00%0A");
        assert!(!format!("{:?}", Keys { id: "id".into(), secret: "hidden".into() }).contains("hidden"), "a secret is never printed");
    }
}
