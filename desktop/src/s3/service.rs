//! Where a bucket answers. Each preset fills in its provider's endpoint from
//! the one thing that provider asks for; MinIO and the rest give their own
//! address. The bucket is named in the host (virtual-hosted) where the
//! provider and the name allow it, else in the path.

use serde::{Deserialize, Serialize};

use super::sigv4::encode;

/// A storage provider and what it needs to find a bucket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Service {
    Aws { region: String },
    R2 { account_id: String },
    Backblaze { region: String },
    Wasabi { region: String },
    /// MinIO or any other S3-compatible server, by its address. An empty
    /// region signs as `us-east-1`, which servers without regions accept.
    Other { endpoint: String, region: String },
}

/// Which preset, as the dialog offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Aws,
    R2,
    Backblaze,
    Wasabi,
    Other,
}

impl Kind {
    pub(crate) const OPTIONS: [(Self, &'static str); 5] =
        [(Self::Aws, "Amazon S3"), (Self::R2, "Cloudflare R2"), (Self::Backblaze, "Backblaze B2"), (Self::Wasabi, "Wasabi"), (Self::Other, "MinIO or another")];

    pub(crate) fn name(self) -> &'static str {
        Self::OPTIONS.iter().find(|(kind, _)| *kind == self).map_or("", |(_, name)| name)
    }
}

/// How a request's URL names the bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    /// `https://<bucket>.<endpoint>/<key>`
    VirtualHosted,
    /// `https://<endpoint>/<bucket>/<key>`
    Path,
}

const DEFAULT_REGION: &str = "us-east-1";

impl Service {
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Aws { .. } => Kind::Aws,
            Self::R2 { .. } => Kind::R2,
            Self::Backblaze { .. } => Kind::Backblaze,
            Self::Wasabi { .. } => Kind::Wasabi,
            Self::Other { .. } => Kind::Other,
        }
    }

    /// The bucket `name` at this provider, checked; the error is what the dialog shows.
    pub(crate) fn bucket(&self, name: &str) -> Result<Bucket, String> {
        if !valid_bucket_name(name) {
            return Err("Enter the bucket’s name as your storage provider shows it.".into());
        }
        // A name with dots breaks the provider's TLS certificate as a host.
        let hosted = if dns_safe(name) { Style::VirtualHosted } else { Style::Path };
        let bucket = |host: String, region: &str, style: Style| Bucket { scheme: "https", host, base: String::new(), name: name.to_string(), region: region.to_string(), style };
        Ok(match self {
            Self::Aws { region } => bucket(format!("s3.{}.{}", checked_region(region, "us-east-1")?, aws_domain(region)), region.as_str(), hosted),
            Self::R2 { account_id } => {
                if !valid_account(account_id) {
                    return Err("Enter the account ID from your Cloudflare dashboard.".into());
                }
                bucket(format!("{account_id}.r2.cloudflarestorage.com"), "auto", Style::Path)
            }
            Self::Backblaze { region } => bucket(format!("s3.{}.backblazeb2.com", checked_region(region, "us-west-004")?), region.as_str(), hosted),
            Self::Wasabi { region } => bucket(format!("s3.{}.wasabisys.com", checked_region(region, "us-east-1")?), region.as_str(), hosted),
            Self::Other { endpoint, region } => {
                let url = url::Url::parse(&endpoint_url(endpoint)?).map_err(|_| ENDPOINT.to_string())?;
                let region = if region.is_empty() { DEFAULT_REGION } else { checked_region(region, "us-east-1")? };
                let host = match url.port() {
                    Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
                    None => url.host_str().unwrap_or_default().to_string(),
                };
                let scheme = if url.scheme() == "http" { "http" } else { "https" };
                Bucket { scheme, host, base: url.path().trim_end_matches('/').to_string(), name: name.to_string(), region: region.to_string(), style: Style::Path }
            }
        })
    }
}

const ENDPOINT: &str = "Enter the endpoint URL, such as http://192.168.1.10:9000.";

/// An endpoint as typed, as the address it is kept as: http or https, a
/// host, no account or query; the error is what the dialog shows.
pub(crate) fn endpoint_url(text: &str) -> Result<String, String> {
    let url = url::Url::parse(text.trim()).map_err(|_| ENDPOINT.to_string())?;
    let usable = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !usable {
        return Err(ENDPOINT.into());
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// The domain of the AWS partition `region` belongs to, as AWS's
/// `partitions.json` names them. GovCloud (`us-gov-*`) uses the commercial one.
fn aws_domain(region: &str) -> &'static str {
    const PARTITIONS: [(&str, &str); 6] = [
        ("cn-", "amazonaws.com.cn"),
        ("eusc-", "amazonaws.eu"),
        ("us-iso-", "c2s.ic.gov"),
        ("us-isob-", "sc2s.sgov.gov"),
        ("us-isof-", "csp.hci.ic.gov"),
        ("eu-isoe-", "cloud.adc-e.uk"),
    ];
    PARTITIONS.iter().find(|(prefix, _)| region.starts_with(*prefix)).map_or("amazonaws.com", |(_, domain)| *domain)
}

fn checked_region<'a>(region: &'a str, example: &str) -> Result<&'a str, String> {
    let valid = (1..=40).contains(&region.len())
        && region.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !region.starts_with('-')
        && !region.ends_with('-');
    if valid { Ok(region) } else { Err(format!("Enter the region, such as {example}.")) }
}

fn valid_account(account: &str) -> bool {
    (1..=64).contains(&account.len()) && account.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// What S3-compatible providers allow, a little wider than AWS: some allow
/// capitals and underscores. Dots alone would read as a path step.
pub(crate) fn valid_bucket_name(name: &str) -> bool {
    (1..=255).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')) && !name.bytes().all(|byte| byte == b'.')
}

/// A name that can be a host label: lower case, digits and inner hyphens.
fn dns_safe(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// A bucket's address: everything a request needs but the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    scheme: &'static str,
    /// The endpoint's host, with its port when it is not the scheme's own.
    host: String,
    /// The endpoint's own path, encoded, without a trailing slash.
    base: String,
    name: String,
    region: String,
    style: Style,
}

/// Where one request goes, and the host and path it signs.
pub(crate) struct Address {
    pub url: String,
    pub host: String,
    pub path: String,
}

impl Bucket {
    /// A bucket at a test server, `http://<host>`.
    #[cfg(test)]
    pub(crate) fn at(host: &str, name: &str, style: Style) -> Self {
        Self { scheme: "http", host: host.into(), base: String::new(), name: name.into(), region: DEFAULT_REGION.into(), style }
    }

    /// This bucket over plain HTTP, for a test server that answers its host.
    #[cfg(test)]
    pub(crate) fn over_http(self) -> Self {
        Self { scheme: "http", ..self }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn region(&self) -> &str {
        &self.region
    }

    /// The endpoint's host, as messages name it.
    pub(crate) fn host(&self) -> &str {
        &self.host
    }

    /// The endpoint as one server, whichever way its address was typed or
    /// a preset made it: host, port and path in lower case, no scheme.
    pub(crate) fn endpoint(&self) -> String {
        format!("{}{}", self.host, self.base).to_ascii_lowercase()
    }

    /// Where a request about `key`, or about the bucket itself, goes.
    pub(crate) fn address(&self, key: Option<&str>) -> Address {
        let key = key.map(|key| encode(key, true));
        let (host, path) = match self.style {
            Style::VirtualHosted => (format!("{}.{}", self.name, self.host), format!("{}/{}", self.base, key.unwrap_or_default())),
            Style::Path => {
                let bucket = format!("{}/{}", self.base, encode(&self.name, false));
                (self.host.clone(), key.map_or_else(|| bucket.clone(), |key| format!("{bucket}/{key}")))
            }
        };
        Address { url: format!("{}://{host}{path}", self.scheme), host, path }
    }

    /// `x-amz-copy-source` for `key` in this bucket, or for one version of it.
    pub(crate) fn copy_source(&self, key: &str, version: Option<&str>) -> String {
        let source = format!("{}/{}", encode(&self.name, false), encode(key, true));
        match version {
            Some(id) => format!("{source}?versionId={}", encode(id, false)),
            None => source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(service: &Service, bucket: &str, key: Option<&str>) -> String {
        service.bucket(bucket).unwrap().address(key).url
    }

    #[test]
    fn presets_fill_in_each_providers_endpoint() {
        let aws = Service::Aws { region: "eu-west-1".into() };
        assert_eq!(url(&aws, "photos", Some("2024/a b.jpg")), "https://photos.s3.eu-west-1.amazonaws.com/2024/a%20b.jpg");
        assert_eq!(url(&aws, "photos", None), "https://photos.s3.eu-west-1.amazonaws.com/");
        // A dotted name stays out of the host, where TLS would refuse it.
        assert_eq!(url(&aws, "my.photos", Some("a")), "https://s3.eu-west-1.amazonaws.com/my.photos/a");
        let r2 = Service::R2 { account_id: "0123abcd".into() };
        assert_eq!(url(&r2, "photos", Some("a")), "https://0123abcd.r2.cloudflarestorage.com/photos/a");
        assert_eq!(r2.bucket("photos").unwrap().region(), "auto");
        assert_eq!(url(&Service::Backblaze { region: "us-west-004".into() }, "photos", None), "https://photos.s3.us-west-004.backblazeb2.com/");
        assert_eq!(url(&Service::Wasabi { region: "eu-central-1".into() }, "photos", Some("a")), "https://photos.s3.eu-central-1.wasabisys.com/a");
        // China has its own domain; each partition's host is checked against the fake in `client_test`.
        let china = Service::Aws { region: "cn-north-1".into() };
        assert_eq!(url(&china, "photos", Some("a")), "https://photos.s3.cn-north-1.amazonaws.com.cn/a");
        assert_eq!(url(&china, "my.photos", Some("a")), "https://s3.cn-north-1.amazonaws.com.cn/my.photos/a");
    }

    #[test]
    fn one_server_is_one_endpoint_however_it_was_typed() {
        let endpoint = |service: Service| service.bucket("photos").unwrap().endpoint();
        let aws = endpoint(Service::Aws { region: "eu-west-1".into() });
        assert_eq!(aws, "s3.eu-west-1.amazonaws.com");
        assert_eq!(endpoint(Service::Other { endpoint: "https://S3.EU-WEST-1.amazonaws.com:443/".into(), region: "eu-west-1".into() }), aws, "a preset and the same address typed out");
        assert_eq!(endpoint(Service::Other { endpoint: "http://NAS:9000/S3".into(), region: String::new() }), endpoint(Service::Other { endpoint: "https://nas:9000/s3/".into(), region: String::new() }));
        assert_ne!(endpoint(Service::Other { endpoint: "http://nas:9000".into(), region: String::new() }), endpoint(Service::Other { endpoint: "http://nas:9001".into(), region: String::new() }));
    }

    #[test]
    fn minio_and_other_servers_use_path_style_at_their_address() {
        let minio = Service::Other { endpoint: "http://192.168.1.10:9000".into(), region: String::new() };
        let bucket = minio.bucket("photos").unwrap();
        let address = bucket.address(Some("a/b.txt"));
        assert_eq!((address.url.as_str(), address.host.as_str(), address.path.as_str()), ("http://192.168.1.10:9000/photos/a/b.txt", "192.168.1.10:9000", "/photos/a/b.txt"));
        assert_eq!((bucket.address(None).path.as_str(), bucket.region()), ("/photos", "us-east-1"));
        // A default port is not named, and a path the endpoint has is kept.
        let proxied = Service::Other { endpoint: "https://files.example.com:443/s3/".into(), region: "home".into() };
        assert_eq!(url(&proxied, "photos", Some("a")), "https://files.example.com/s3/photos/a");
        assert_eq!(proxied.bucket("photos").unwrap().copy_source("a b", None), "photos/a%20b");
        assert_eq!(proxied.bucket("photos").unwrap().copy_source("a b", Some("3/L4kq+tJl")), "photos/a%20b?versionId=3%2FL4kq%2BtJl");
    }

    #[test]
    fn what_each_preset_needs_is_checked_in_plain_words() {
        let error = |service: Service, bucket: &str| service.bucket(bucket).unwrap_err();
        assert_eq!(error(Service::Aws { region: String::new() }, "photos"), "Enter the region, such as us-east-1.");
        assert_eq!(error(Service::Backblaze { region: "US West".into() }, "photos"), "Enter the region, such as us-west-004.");
        assert_eq!(error(Service::R2 { account_id: "not an id".into() }, "photos"), "Enter the account ID from your Cloudflare dashboard.");
        for endpoint in ["", "files.example.com", "ftp://files.example.com", "http://user:pass@nas:9000", "http://nas:9000/?x=1"] {
            assert_eq!(error(Service::Other { endpoint: endpoint.into(), region: String::new() }, "photos"), ENDPOINT, "{endpoint:?}");
        }
        for name in ["", "..", "a/b", "a b", "名前"] {
            assert!(Service::Aws { region: "us-east-1".into() }.bucket(name).is_err(), "{name:?}");
        }
        assert_eq!(endpoint_url(" http://nas:9000/ ").unwrap(), "http://nas:9000");
    }
}
