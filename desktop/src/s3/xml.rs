//! S3's XML answers as typed values, checked at the boundary. Listings are
//! asked for with `encoding-type=url`, since a key may hold characters that
//! XML 1.0 cannot carry, and their keys are decoded here.

use anyhow::{Context as _, Result};

/// One page of a listing.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Page {
    pub objects: Vec<Object>,
    /// The folders directly inside: each one's key, ending in the delimiter.
    pub prefixes: Vec<String>,
    /// The next page's continuation token, when there is one.
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Object {
    pub key: String,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    /// The version listed, as `etag` reads it.
    pub etag: Option<String>,
}

/// An `<Error>` answer.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Failure {
    /// S3's code, such as `NoSuchBucket`.
    pub code: String,
    pub message: String,
    /// Where the bucket is, when a provider says so of a wrong region.
    pub region: Option<String>,
    /// The provider's clock, when it refused this computer's.
    pub server_time: Option<String>,
}

const UNREADABLE: &str = "the storage provider sent an answer BoxBox does not understand";

/// A ListObjectsV2 page.
pub(crate) fn page(xml: &str) -> Result<Page> {
    let document = parse(xml)?;
    let root = document.root_element();
    anyhow::ensure!(root.tag_name().name() == "ListBucketResult", UNREADABLE);
    let encoded = text(root, "EncodingType") == Some("url");
    let key = |raw: &str| if encoded { decode(raw) } else { Some(raw.to_string()) };
    let mut page = Page::default();
    for node in root.children().filter(roxmltree::Node::is_element) {
        match node.tag_name().name() {
            "Contents" => {
                // A key that does not decode to text cannot be named, so it is left out.
                let Some(key) = text(node, "Key").and_then(key) else { continue };
                let size = text(node, "Size").and_then(|size| size.trim().parse().ok()).context(UNREADABLE)?;
                let modified = text(node, "LastModified").and_then(|time| chrono::DateTime::parse_from_rfc3339(time.trim()).ok()).map(|time| time.timestamp_millis());
                page.objects.push(Object { key, size, modified, etag: text(node, "ETag").and_then(etag) });
            }
            "CommonPrefixes" => page.prefixes.extend(text(node, "Prefix").and_then(key)),
            _ => {}
        }
    }
    if text(root, "IsTruncated").is_some_and(|truncated| truncated.trim() == "true") {
        let next = text(root, "NextContinuationToken").filter(|token| !token.is_empty());
        page.next = Some(next.context("the storage provider said there is more but not where it continues")?.to_string());
    }
    Ok(page)
}

/// An `<Error>` answer, if `xml` is one.
pub(crate) fn failure(xml: &str) -> Option<Failure> {
    let document = parse(xml).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "Error" {
        return None;
    }
    let owned = |name: &str| text(root, name).map(|value| value.trim().to_string());
    Some(Failure { code: owned("Code")?, message: owned("Message").unwrap_or_default(), region: owned("Region"), server_time: owned("ServerTime") })
}

/// An ETag without its quotes or a weak one's `W/`, which a listing, a
/// HeadObject and a proxy between may write differently; none when empty.
pub(crate) fn etag(raw: &str) -> Option<String> {
    let bare = raw.trim().trim_start_matches("W/").trim_matches('"');
    (!bare.is_empty()).then(|| bare.to_string())
}

/// Whether `xml` is the result `root` names, returning its ETag if present.
/// With `require_etag`, refuses results without a non-empty ETag.
pub(crate) fn result_etag(xml: &str, root: &str, require_etag: bool) -> Option<Option<String>> {
    let document = parse(xml).ok()?;
    let element = document.root_element();
    if element.tag_name().name() != root {
        return None;
    }
    let tag = text(element, "ETag").and_then(etag);
    if require_etag && tag.is_none() {
        return None;
    }
    Some(tag)
}

/// Whether `xml` is the result `root` names, as a write that worked
/// answers; with `etag`, one that names the new object's ETag.
#[cfg(test)]
pub(crate) fn result(xml: &str, root: &str, etag: bool) -> bool {
    result_etag(xml, root, etag).is_some()
}

/// The ID CreateMultipartUpload gives.
pub(crate) fn upload_id(xml: &str) -> Result<String> {
    let document = parse(xml)?;
    let root = document.root_element();
    anyhow::ensure!(root.tag_name().name() == "InitiateMultipartUploadResult", UNREADABLE);
    Ok(text(root, "UploadId").filter(|id| !id.trim().is_empty()).context(UNREADABLE)?.trim().to_string())
}

/// The part's ETag in an UploadPartCopy answer.
pub(crate) fn copied_part(xml: &str) -> Result<String> {
    let document = parse(xml)?;
    let root = document.root_element();
    anyhow::ensure!(root.tag_name().name() == "CopyPartResult", UNREADABLE);
    Ok(text(root, "ETag").filter(|tag| !tag.trim().is_empty()).context(UNREADABLE)?.trim().to_string())
}

/// CompleteMultipartUpload's body: each part's number and ETag, in order.
pub(crate) fn complete(parts: &[(u32, String)]) -> String {
    let parts: String = parts.iter().map(|(number, tag)| format!("<Part><PartNumber>{number}</PartNumber><ETag>{}</ETag></Part>", escape(tag))).collect();
    format!(r#"<CompleteMultipartUpload xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{parts}</CompleteMultipartUpload>"#)
}

/// No DTDs, so no entity can expand.
fn parse(xml: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse(xml).context(UNREADABLE)
}

fn text<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children().find(|child| child.is_element() && child.tag_name().name() == name)?.text()
}

/// A key as `encoding-type=url` sends it: `+` for a space, `%XX` for other bytes.
fn decode(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' => {
                let hex = bytes.get(index + 1..index + 3).filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))?;
                decoded.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
                index += 2;
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_page_with_folders_files_and_a_next_page() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>photos</Name><Prefix>2024%2F</Prefix><KeyCount>3</KeyCount><MaxKeys>2</MaxKeys>
  <Delimiter>%2F</Delimiter><EncodingType>url</EncodingType><IsTruncated>true</IsTruncated>
  <NextContinuationToken>1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J/wm36Hy4vbOwM=</NextContinuationToken>
  <Contents><Key>2024%2Fa+b%2Bc.jpg</Key><LastModified>2026-01-02T03:04:05.000Z</LastModified><ETag>"x"</ETag><Size>434234</Size></Contents>
  <Contents><Key>2024%2F%01%E2%80%AEgpj.exe</Key><Size>1</Size></Contents>
  <Contents><Key>2024%2F%FF</Key><Size>1</Size></Contents>
  <CommonPrefixes><Prefix>2024%2Fsummer%2F</Prefix></CommonPrefixes>
</ListBucketResult>"#;
        let page = page(xml).unwrap();
        assert_eq!(
            page.objects,
            [
                Object { key: "2024/a b+c.jpg".into(), size: 434234, modified: Some(1_767_323_045_000), etag: Some("x".into()) },
                Object { key: "2024/\u{1}\u{202e}gpj.exe".into(), size: 1, modified: None, etag: None },
            ],
            "a key that is not text is left out"
        );
        assert_eq!(page.prefixes, ["2024/summer/"]);
        assert_eq!(page.next.as_deref(), Some("1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J/wm36Hy4vbOwM="));
    }

    #[test]
    fn a_provider_that_ignores_url_encoding_is_read_as_sent() {
        let xml = "<ListBucketResult><IsTruncated>false</IsTruncated><Contents><Key>a+b%20c</Key><Size>3</Size></Contents></ListBucketResult>";
        assert_eq!(page(xml).unwrap(), Page { objects: vec![Object { key: "a+b%20c".into(), size: 3, modified: None, etag: None }], prefixes: Vec::new(), next: None });
    }

    #[test]
    fn unreadable_answers_are_refused() {
        for xml in [
            "not xml",
            "<Error><Code>x</Code></Error>",
            "<ListBucketResult><IsTruncated>true</IsTruncated></ListBucketResult>",
            "<ListBucketResult><Contents><Key>a</Key><Size>-1</Size></Contents></ListBucketResult>",
            r#"<!DOCTYPE x [<!ENTITY a "aaaa">]><ListBucketResult>&a;</ListBucketResult>"#,
        ] {
            assert!(page(xml).is_err(), "{xml}");
        }
    }

    #[test]
    fn errors_name_their_code_region_and_clock() {
        let skewed = "<Error><Code>RequestTimeTooSkewed</Code><Message>The difference between the request time and the current time is too large.</Message><RequestTime>20260101T000000Z</RequestTime><ServerTime>2026-01-01T00:20:00Z</ServerTime></Error>";
        assert_eq!(failure(skewed).unwrap(), Failure { code: "RequestTimeTooSkewed".into(), message: "The difference between the request time and the current time is too large.".into(), region: None, server_time: Some("2026-01-01T00:20:00Z".into()) });
        let region = "<Error><Code>AuthorizationHeaderMalformed</Code><Region>eu-west-1</Region></Error>";
        assert_eq!(failure(region).unwrap().region.as_deref(), Some("eu-west-1"));
        assert_eq!(failure("<CopyObjectResult><ETag>x</ETag></CopyObjectResult>"), None);
        assert_eq!(failure(""), None);
    }

    #[test]
    fn only_the_result_a_write_expects_counts_as_done() {
        assert!(result(r#"<CopyObjectResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ETag>"x"</ETag></CopyObjectResult>"#, "CopyObjectResult", true));
        assert!(result("<CompleteMultipartUploadResult><Key>k</Key></CompleteMultipartUploadResult>", "CompleteMultipartUploadResult", false));
        for xml in ["", "not xml", "<CopyObjectResult/>", "<CopyObjectResult><ETag> </ETag></CopyObjectResult>", "<CompleteMultipartUploadResult><ETag>x</ETag></CompleteMultipartUploadResult>", "<html>ok</html>"] {
            assert!(!result(xml, "CopyObjectResult", true), "{xml:?}");
        }
    }

    #[test]
    fn an_etag_reads_the_same_however_it_is_quoted() {
        for raw in ["\"9b2cf535f27731c974343645a3985328\"", "9b2cf535f27731c974343645a3985328", " W/\"9b2cf535f27731c974343645a3985328\" "] {
            assert_eq!(etag(raw).as_deref(), Some("9b2cf535f27731c974343645a3985328"), "{raw:?}");
        }
        assert_eq!((etag(""), etag("\"\"")), (None, None));
    }

    #[test]
    fn multipart_answers_and_the_completion_body() {
        assert_eq!(upload_id("<InitiateMultipartUploadResult><Bucket>b</Bucket><Key>k</Key><UploadId>VXBsb2Fk</UploadId></InitiateMultipartUploadResult>").unwrap(), "VXBsb2Fk");
        assert!(upload_id("<InitiateMultipartUploadResult><UploadId></UploadId></InitiateMultipartUploadResult>").is_err());
        assert_eq!(copied_part(r#"<CopyPartResult><ETag>"abc"</ETag></CopyPartResult>"#).unwrap(), "\"abc\"");
        assert_eq!(
            complete(&[(1, "\"a\"".into()), (2, "b&c".into())]),
            r#"<CompleteMultipartUpload xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Part><PartNumber>1</PartNumber><ETag>&quot;a&quot;</ETag></Part><Part><PartNumber>2</PartNumber><ETag>b&amp;c</ETag></Part></CompleteMultipartUpload>"#
        );
    }
}
