//! The client against the fake S3 server, which checks every signature
//! against what arrived: listings across pages, both address styles and
//! each AWS partition's host, a download's exact bytes, uploads in one
//! request and in parts, aborts on cancel, failure and removal, copies on
//! the provider and downloads that read one version of their source, by
//! its ETag alone, and refusals in plain words.

use std::io::Read as _;

use super::client::Version;
use super::fake::{keys, FakeS3, Meanwhile, BUCKET, KEY_ID};
use super::service::{Bucket, Style};
use super::{Client, Keys, Problem};
use crate::progress::Progress;

fn said(error: anyhow::Error) -> String {
    error.to_string()
}

/// Copies `from` as the bucket provider does: the version its HeadObject finds.
fn copy_found(client: &Client, from: &str, to: &str, size: u64) -> anyhow::Result<Version> {
    let seen = client.head(from)?.map(|head| head.version).unwrap_or_default();
    client.copy(from, &seen, to, size)
}

/// Another app writes `bytes` at `key` once the request `after` is handled.
fn meanwhile(fake: &FakeS3, after: &str, key: &str, bytes: &[u8]) {
    fake.state().meanwhile = Some(Meanwhile { after: after.into(), key: key.into(), bytes: bytes.to_vec() });
}

#[test]
fn a_listing_pages_through_continuation_tokens_and_shows_folders() {
    let fake = FakeS3::start();
    for key in ["2024/a.jpg", "2024/b.jpg", "2024/c d.jpg", "2024/summer/x.jpg", "2024/winter/y.jpg", "2025/z.jpg", "top.txt"] {
        fake.put(key, b"bytes");
    }
    fake.state().page_size = 2;
    let page = fake.client(Style::Path).list("2024/", true).unwrap();
    let keys: Vec<&str> = page.objects.iter().map(|object| object.key.as_str()).collect();
    assert_eq!(keys, ["2024/a.jpg", "2024/b.jpg", "2024/c d.jpg"]);
    assert_eq!(page.prefixes, ["2024/summer/", "2024/winter/"]);
    assert_eq!((page.objects[0].size, page.objects[0].modified), (5, Some(1_767_323_045_000)));
    let lines = fake.lines();
    assert_eq!(lines.len(), 3, "five entries two at a time: {lines:?}");
    assert!(lines[0].starts_with("GET /photos?delimiter=%2F&encoding-type=url&list-type=2&prefix=2024%2F"), "{}", lines[0]);
    assert!(lines[1].contains("continuation-token=") && lines[2].contains("continuation-token="), "{lines:?}");
    // Without the delimiter, every key below.
    let all = fake.client(Style::Path).list("2024/", false).unwrap();
    assert_eq!(all.objects.len(), 5);
    assert!(all.prefixes.is_empty());
}

#[test]
fn a_listing_leaves_out_keys_outside_its_prefix() {
    let fake = FakeS3::start();
    fake.put("2024/a.jpg", b"bytes");
    // Shorter than the prefix, a character split where the prefix ends, a
    // neighbour, and a folder elsewhere.
    fake.state().strays = ["x", "202\u{20ac}/b.jpg", "2025/c.jpg", "2026/"].map(String::from).to_vec();
    for delimited in [true, false] {
        let page = fake.client(Style::Path).list("2024/", delimited).unwrap();
        let keys: Vec<&str> = page.objects.iter().map(|object| object.key.as_str()).collect();
        assert_eq!((keys, page.prefixes), (vec!["2024/a.jpg"], Vec::<String>::new()), "delimited: {delimited}");
    }
}

#[test]
fn path_style_and_virtual_hosted_requests_are_signed_as_sent() {
    let fake = FakeS3::start();
    for style in [Style::Path, Style::VirtualHosted] {
        let client = fake.client(style);
        client.put("notes/a b+c.txt", b"hello").unwrap();
        let mut bytes = Vec::new();
        client.get("notes/a b+c.txt", &Version::default()).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"hello");
        assert_eq!(client.head("notes/a b+c.txt").unwrap().map(|head| head.size), Some(5));
        assert_eq!(client.head("notes/missing").unwrap(), None);
    }
    let seen: Vec<(String, String)> = fake.state().requests.iter().map(|seen| (seen.host.clone(), seen.target.clone())).collect();
    let port = fake.addr.port();
    assert_eq!(seen[0], (format!("127.0.0.1:{port}"), "/photos/notes/a%20b%2Bc.txt".to_string()), "MinIO's style names the bucket in the path");
    assert_eq!(seen[4], (format!("photos.s3.test:{port}"), "/notes/a%20b%2Bc.txt".to_string()), "AWS's names it in the host");
    let named = crate::local::mime::from_name(std::path::Path::new("a b+c.txt")).unwrap_or_else(|| "application/octet-stream".into());
    assert_eq!(fake.state().stored.get("notes/a b+c.txt"), Some(&vec![("content-type".to_string(), named)]), "served as its name says");
}

#[test]
fn a_download_streams_its_exact_bytes() {
    let fake = FakeS3::start();
    let bytes: Vec<u8> = (0..3 * 1024 * 1024 + 17).map(|index: u32| (index * 31 % 251) as u8).collect();
    fake.put("big.bin", &bytes);
    let mut got = Vec::new();
    fake.client(Style::Path).get("big.bin", &Version::default()).unwrap().read_to_end(&mut got).unwrap();
    assert!(got == bytes, "the bytes arrive as they were kept");
    let missing = fake.client(Style::Path).get("gone.bin", &Version::default()).err().unwrap();
    assert_eq!(missing.downcast_ref::<Problem>(), Some(&Problem::Gone));
}

#[test]
fn a_download_of_one_version_is_refused_once_the_object_changed() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"before");
    let client = fake.client(Style::Path);
    let seen = client.head("a.txt").unwrap().unwrap().version;
    let read = |version: &Version| -> anyhow::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        client.get("a.txt", version)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    assert_eq!(read(&seen).unwrap(), b"before");
    fake.put("a.txt", b"after");
    assert_eq!(read(&seen).unwrap_err().downcast_ref::<Problem>(), Some(&Problem::Changed), "If-Match refuses another version");
    assert_eq!(read(&Version::default()).unwrap(), b"after", "with no ETag, whatever is there");
    // A server that ignores If-Match sends what is there now.
    fake.state().ignore_conditions = true;
    assert_eq!(read(&seen).unwrap(), b"after");
}

#[test]
fn small_files_go_in_one_request_and_large_ones_in_parts() {
    let fake = FakeS3::start();
    let client = fake.client(Style::Path).with_part_size(4);
    let progress = Progress::default();
    progress.scope(|| client.upload("small.txt", &mut &b"abc"[..], 3)).unwrap();
    assert_eq!(fake.lines(), ["PUT /photos/small.txt"]);
    progress.scope(|| client.upload("large.bin", &mut &b"0123456789"[..], 10)).unwrap();
    assert_eq!(fake.object("large.bin").as_deref(), Some(&b"0123456789"[..]));
    let lines = fake.lines();
    assert_eq!(lines[1], "POST /photos/large.bin?uploads=");
    assert_eq!(lines[2..5], ["PUT /photos/large.bin?partNumber=1&uploadId=upload-1", "PUT /photos/large.bin?partNumber=2&uploadId=upload-1", "PUT /photos/large.bin?partNumber=3&uploadId=upload-1"]);
    assert_eq!(lines[5], "POST /photos/large.bin?uploadId=upload-1");
    assert_eq!(progress.done(), 13, "every byte counted once");
    assert!(fake.state().uploads.is_empty());
    // A file that grew while it was read is not completed.
    let grown = client.upload("grown.bin", &mut &b"0123456789AB"[..], 10).unwrap_err();
    assert!(said(grown).contains("changed"));
    assert!(fake.state().uploads.is_empty() && fake.object("grown.bin").is_none(), "its parts were dropped");
}

#[test]
fn a_cancelled_or_failed_upload_is_aborted_and_leaves_no_parts() {
    let fake = FakeS3::start();
    let client = fake.client(Style::Path).with_part_size(4);
    let progress = Progress::default();
    let cancel = progress.clone();
    fake.state().on_part = Some(Box::new(move |_| cancel.cancel()));
    let cancelled = progress.scope(|| client.upload("big.bin", &mut &[7u8; 20][..], 20)).unwrap_err();
    assert_eq!(said(cancelled), "Cancelled");
    let lines = fake.lines();
    assert_eq!(lines.iter().filter(|line| line.contains("partNumber=")).count(), 1, "no part after the cancel: {lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some("DELETE /photos/big.bin?uploadId=upload-1"));
    assert!(fake.state().uploads.is_empty() && fake.object("big.bin").is_none());

    fake.state().on_part = None;
    fake.state().fail_part = Some(2);
    let failed = client.upload("big.bin", &mut &[7u8; 20][..], 20).unwrap_err();
    assert!(said(failed).contains("InternalError"), "the provider's own words");
    assert_eq!(fake.lines().last().map(String::as_str), Some("DELETE /photos/big.bin?uploadId=upload-2"));
    assert!(fake.state().uploads.is_empty() && fake.object("big.bin").is_none());
}

#[test]
fn copies_stay_on_the_provider_and_large_ones_go_in_parts() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4);
    copy_found(&client, "a.txt", "small/a.txt", 8).unwrap();
    copy_found(&client, "a.txt", "large/a b.txt", 10).unwrap();
    assert_eq!(fake.object("small/a.txt").as_deref(), Some(&b"0123456789"[..]));
    assert_eq!(fake.object("large/a b.txt").as_deref(), Some(&b"0123456789"[..]));
    assert_eq!(fake.lines().iter().filter(|line| line.contains("partNumber=")).count(), 3);
    assert!(fake.state().uploads.is_empty());
    let missing = copy_found(&client, "gone.txt", "b.txt", 1).unwrap_err();
    assert_eq!(missing.downcast_ref::<Problem>(), Some(&Problem::Gone));
    client.delete("small/a.txt").unwrap();
    assert_eq!(fake.keys(), ["a.txt", "large/a b.txt"]);
}

#[test]
fn a_write_is_done_only_when_its_answer_says_so() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"01234567");
    fake.put("big.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4).with_part_size(4);
    let unreadable = "the storage provider sent an answer BoxBox does not understand";
    // Empty, broken, someone else's, or a result without its ETag, and nothing was written.
    for answer in ["", "<CopyObjectResult", "<html><body>OK</body></html>", "<CopyObjectResult></CopyObjectResult>"] {
        fake.state().odd_answer = Some((answer.into(), false));
        assert_eq!(said(copy_found(&client, "a.txt", "b.txt", 8).unwrap_err()), unreadable, "{answer:?}");
        assert_eq!(said(copy_found(&client, "big.txt", "c.txt", 10).unwrap_err()), unreadable, "in parts: {answer:?}");
        assert_eq!(said(client.upload("d.bin", &mut &b"0123456789"[..], 10).unwrap_err()), unreadable, "an upload in parts: {answer:?}");
        assert_eq!(fake.keys(), ["a.txt", "big.txt"]);
        assert!(fake.state().uploads.is_empty());
    }
    // An answer that says nothing, for a write that happened: the object is there, at its size.
    fake.state().odd_answer = Some((String::new(), true));
    copy_found(&client, "big.txt", "b.txt", 10).unwrap();
    copy_found(&client, "a.txt", "e.txt", 8).unwrap();
    assert_eq!(fake.object("b.txt").as_deref(), Some(&b"0123456789"[..]));
    assert!(fake.lines().iter().any(|line| line == "HEAD /photos/e.txt"), "looked for: {:?}", fake.lines());
}

#[test]
fn a_cancel_while_the_last_part_goes_aborts_instead_of_completing() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4).with_part_size(4);
    for copy in [false, true] {
        let progress = Progress::default();
        let cancel = progress.clone();
        // Ten bytes in parts of four: the third part is the last.
        fake.state().on_part = Some(Box::new(move |number| {
            if number == 3 {
                cancel.cancel();
            }
        }));
        let cancelled = match copy {
            true => progress.scope(|| copy_found(&client, "a.txt", "copy.txt", 10).map(drop)),
            false => progress.scope(|| client.upload("up.bin", &mut &b"0123456789"[..], 10)),
        };
        assert_eq!(said(cancelled.unwrap_err()), "Cancelled");
        let lines = fake.lines();
        assert!(!lines.iter().any(|line| line.starts_with("POST") && line.contains("?uploadId=")), "no completion: {lines:?}");
        assert!(lines.last().is_some_and(|line| line.starts_with("DELETE") && line.contains("?uploadId=")), "aborted: {lines:?}");
        assert_eq!(fake.keys(), ["a.txt"]);
        assert!(fake.state().uploads.is_empty());
    }
}

#[test]
fn a_source_that_changes_while_it_is_copied_is_refused_and_leaves_no_parts() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4);
    // Replaced once the first part is copied: the provider refuses the second, and the upload is aborted.
    meanwhile(&fake, "PUT /photos/copy.txt?partNumber=1&uploadId=upload-1", "a.txt", b"ABCDEFGHIJ");
    let refused = copy_found(&client, "a.txt", "copy.txt", 10).unwrap_err();
    assert_eq!(refused.downcast_ref::<Problem>(), Some(&Problem::Changed));
    let lines = fake.lines();
    assert_eq!(
        lines[lines.len() - 2..],
        ["PUT /photos/copy.txt?partNumber=2&uploadId=upload-1", "DELETE /photos/copy.txt?uploadId=upload-1"],
        "the refused part, then the abort and no completion: {lines:?}"
    );
    assert!(fake.state().uploads.is_empty() && fake.object("copy.txt").is_none(), "no parts are left");
    assert_eq!(fake.object("a.txt").as_deref(), Some(&b"ABCDEFGHIJ"[..]), "the other app's bytes stay");

    // In one CopyObject: a version seen before the source changed is refused, and the one there now copies.
    let seen = client.head("a.txt").unwrap().unwrap().version;
    fake.put("a.txt", b"abcdefgh");
    let stale = client.copy("a.txt", &seen, "b.txt", 8).unwrap_err();
    assert_eq!(stale.downcast_ref::<Problem>(), Some(&Problem::Changed));
    assert_eq!(fake.object("b.txt"), None);
    let now = client.head("a.txt").unwrap().unwrap().version;
    assert_ne!(now, seen);
    assert_eq!(client.copy("a.txt", &now, "b.txt", 8).unwrap(), now, "it says which version it copied");
    assert_eq!(fake.object("b.txt").as_deref(), Some(&b"abcdefgh"[..]));
}

#[test]
fn where_a_bucket_keeps_versions_keys_that_may_not_read_a_chosen_one_still_copy() {
    // HeadObject names a version ID, and the fake refuses any request that
    // names one, as AWS refuses keys without s3:GetObjectVersion.
    let fake = FakeS3::start();
    fake.state().versioned = true;
    fake.put("a.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4);
    let first = copy_found(&client, "a.txt", "small.txt", 8).unwrap();
    copy_found(&client, "a.txt", "large.txt", 10).unwrap();
    let mut bytes = Vec::new();
    client.get("a.txt", &first).unwrap().read_to_end(&mut bytes).unwrap();
    assert_eq!((bytes.as_slice(), fake.object("large.txt").as_deref()), (&b"0123456789"[..], Some(&b"0123456789"[..])));
    assert!(fake.lines().iter().all(|line| !line.contains("versionId")), "{:?}", fake.lines());
    // The ETag alone keeps a copy in parts to one version: a replacement between parts is refused.
    meanwhile(&fake, "PUT /photos/copy.txt?partNumber=1&uploadId=upload-2", "a.txt", b"ABCDEFGHIJ");
    assert_eq!(copy_found(&client, "a.txt", "copy.txt", 10).unwrap_err().downcast_ref::<Problem>(), Some(&Problem::Changed));
    assert!(fake.state().uploads.is_empty() && fake.object("copy.txt").is_none(), "no parts are left");
    // A move then keeps the original, which is not the version copied.
    assert_eq!(client.delete_original("a.txt", &first).unwrap_err().downcast_ref::<Problem>(), Some(&Problem::Changed));
    assert_eq!(fake.object("a.txt").as_deref(), Some(&b"ABCDEFGHIJ"[..]));
}

#[test]
fn a_moves_original_is_deleted_only_while_it_is_the_version_copied() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"0123456789");
    let client = fake.client(Style::Path).with_copy_parts(8, 4);
    // A server that ignores the condition copies a mix of both versions, as before.
    fake.state().ignore_conditions = true;
    meanwhile(&fake, "PUT /photos/copy.txt?partNumber=1&uploadId=upload-1", "a.txt", b"ABCDEFGHIJ");
    let copied = copy_found(&client, "a.txt", "copy.txt", 10).unwrap();
    assert_eq!(fake.object("copy.txt").as_deref(), Some(&b"0123EFGHIJ"[..]));
    // The original is no longer the version copied, so it stays.
    assert_eq!(client.delete_original("a.txt", &copied).unwrap_err().downcast_ref::<Problem>(), Some(&Problem::Changed));
    assert_eq!(fake.object("a.txt").as_deref(), Some(&b"ABCDEFGHIJ"[..]));
    assert!(fake.lines().iter().all(|line| line != "DELETE /photos/a.txt"));
    // Unchanged, it goes; already gone, nothing is sent; with no ETag to compare, it goes unchecked.
    let now = client.head("a.txt").unwrap().unwrap().version;
    client.delete_original("a.txt", &now).unwrap();
    assert_eq!(fake.object("a.txt"), None);
    let before = fake.lines().len();
    client.delete_original("a.txt", &now).unwrap();
    assert_eq!(fake.lines()[before..], ["HEAD /photos/a.txt"]);
    client.delete_original("copy.txt", &Version::default()).unwrap();
    assert_eq!(fake.lines().last().map(String::as_str), Some("DELETE /photos/copy.txt"));
    assert!(fake.keys().is_empty());
}

#[test]
fn a_copy_in_parts_keeps_the_headers_its_original_has() {
    let fake = FakeS3::start();
    fake.put("film.mkv", b"0123456789");
    let kept: Vec<(String, String)> = [
        ("content-type", "video/x-matroska"),
        ("content-disposition", "attachment; filename=\"Holiday.mkv\""),
        ("content-encoding", "identity"),
        ("cache-control", "max-age=60"),
        ("x-amz-meta-camera", "X100V"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .to_vec();
    fake.state().stored.insert("film.mkv".into(), kept.clone());
    let client = fake.client(Style::Path).with_copy_parts(8, 4);
    copy_found(&client, "film.mkv", "large.mkv", 10).unwrap();
    copy_found(&client, "film.mkv", "small.mkv", 8).unwrap();
    let state = fake.state();
    let sorted = |key: &str| {
        let mut headers = state.stored.get(key).cloned().unwrap_or_default();
        headers.sort();
        headers
    };
    let mut expected = kept;
    expected.sort();
    assert_eq!(sorted("large.mkv"), expected, "as CopyObject keeps them");
    assert_eq!(sorted("small.mkv"), expected);
}

#[test]
fn an_ended_client_sends_nothing_and_stops_its_downloads() {
    let fake = FakeS3::start();
    fake.put("big.bin", &vec![1u8; 2 * 1024 * 1024]);
    let client = fake.client(Style::Path);
    let copy = client.clone();
    let mut download = copy.get("big.bin", &Version::default()).unwrap();
    let mut first = [0u8; 16];
    download.read_exact(&mut first).unwrap();
    let before = fake.lines().len();
    client.end();
    let removed = "This bucket was removed from BoxBox on this computer.";
    assert_eq!(said(copy.list("", true).unwrap_err()), removed, "every copy of the client ended");
    assert_eq!(said(client.delete("big.bin").unwrap_err()), removed);
    let stopped = download.read_to_end(&mut Vec::new()).unwrap_err();
    assert_eq!(stopped.get_ref().and_then(|inner| inner.downcast_ref::<Problem>()), Some(&Problem::Removed));
    assert_eq!(fake.lines().len(), before, "nothing reached the provider");
    assert!(fake.object("big.bin").is_some());
}

#[test]
fn a_bucket_removed_while_parts_go_still_aborts_them_and_sends_nothing_else() {
    let fake = FakeS3::start();
    fake.put("a.txt", b"0123456789");
    for copy in [false, true] {
        let client = fake.client(Style::Path).with_part_size(4).with_copy_parts(8, 4);
        // Remove from BoxBox ends the client once the first part is kept.
        let ended = client.clone();
        fake.state().on_part = Some(Box::new(move |_| ended.end()));
        let before = fake.lines().len();
        let failed = match copy {
            true => copy_found(&client, "a.txt", "copy.txt", 10).map(drop),
            false => client.upload("up.bin", &mut &b"0123456789"[..], 10),
        };
        assert_eq!(failed.unwrap_err().downcast_ref::<Problem>(), Some(&Problem::Removed));
        let lines = fake.lines()[before..].to_vec();
        let first = lines.iter().position(|line| line.contains("partNumber=1")).expect("the first part went");
        assert!(matches!(&lines[first + 1..], [abort] if abort.starts_with("DELETE") && abort.contains("?uploadId=")), "only the abort after the removal: {lines:?}");
        assert!(fake.state().uploads.is_empty(), "no parts are left");
        // The keys the upload kept aborted it and nothing else.
        assert!(client.list("", true).is_err() && client.delete("a.txt").is_err());
        assert_eq!(fake.lines().len(), before + lines.len(), "nothing more reached the provider");
    }
    assert_eq!(fake.keys(), ["a.txt"]);
}

#[test]
fn amazon_s3_names_each_partitions_host() {
    let fake = FakeS3::start();
    let partitions = [
        ("us-east-1", "amazonaws.com"),
        ("cn-north-1", "amazonaws.com.cn"),
        ("cn-northwest-1", "amazonaws.com.cn"),
        ("us-gov-west-1", "amazonaws.com"),
        ("us-gov-east-1", "amazonaws.com"),
        ("eusc-de-east-1", "amazonaws.eu"),
        ("us-iso-east-1", "c2s.ic.gov"),
        ("us-isob-east-1", "sc2s.sgov.gov"),
        ("us-isof-south-1", "csp.hci.ic.gov"),
        ("eu-isoe-west-1", "cloud.adc-e.uk"),
    ];
    for (region, domain) in partitions {
        fake.state().region = region.into();
        let client = |bucket: &str| Client::new(super::Service::Aws { region: region.into() }.bucket(bucket).unwrap().over_http(), keys()).resolving_to(fake.addr);
        // Virtual-hosted, signed for the region and the host it went to.
        client(BUCKET).put("a.txt", b"hello").unwrap();
        let mut bytes = Vec::new();
        client(BUCKET).get("a.txt", &Version::default()).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"hello", "{region}");
        // A dotted name goes path-style to the same endpoint; the fake knows no such bucket, after checking the signature.
        let dotted = client("my.photos").put("a.txt", b"hello").unwrap_err();
        assert!(said(dotted).starts_with("There is no bucket named “my.photos” here"), "{region}");
        let seen: Vec<(String, String)> = fake.state().requests.drain(..).map(|seen| (seen.host, seen.target)).collect();
        let (hosted, path) = (format!("{BUCKET}.s3.{region}.{domain}"), format!("s3.{region}.{domain}"));
        assert_eq!(seen, [(hosted.clone(), "/a.txt".into()), (hosted, "/a.txt".into()), (path, "/my.photos/a.txt".into())], "{region}");
    }
}

#[test]
fn refusals_and_an_unreachable_endpoint_read_in_plain_words() {
    let fake = FakeS3::start();
    let with = |keys: Keys| Client::new(fake.bucket(), keys).resolving_to(fake.addr);
    let wrong = "The access key ID or the secret access key is wrong. Check them in your storage provider’s dashboard.";
    assert_eq!(said(with(Keys { id: KEY_ID.into(), secret: "not-it".into() }).check("").unwrap_err()), wrong);
    assert_eq!(said(with(Keys { id: "AKIDOTHER".into(), ..keys() }).check("").unwrap_err()), wrong);
    let skewed = with(keys()).with_clock(|| chrono::Utc::now() - chrono::Duration::minutes(61));
    let problem = skewed.check("").unwrap_err();
    assert!(matches!(problem.downcast_ref::<Problem>(), Some(Problem::ClockSkew { minutes: Some(-62..=-60) })), "{problem:?}");
    assert!(said(problem).starts_with("This computer’s clock is 6"), "the minutes are named");
    fake.state().deny_list = true;
    assert!(said(with(keys()).check("").unwrap_err()).starts_with("These keys are not allowed to see what is in this bucket."));
    let other = Client::new(Bucket::at(&fake.addr.to_string(), "other", Style::Path), keys()).resolving_to(fake.addr);
    assert_eq!(said(other.check("").unwrap_err()), "There is no bucket named “other” here. Check the bucket’s name and region.");
    // Nothing listens on a port just freed.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let unreachable = Client::new(Bucket::at(&closed.to_string(), BUCKET, Style::Path), keys());
    assert_eq!(said(unreachable.check("").unwrap_err()), format!("BoxBox cannot reach {closed}. Check the address and your internet connection."));
}

#[test]
fn a_listing_stops_when_accumulated_entries_or_bytes_exceed_the_cap() {
    let fake = FakeS3::start();
    for index in 0..6 {
        fake.put(&format!("dir/file-{index:02}.txt"), b"x");
    }
    fake.state().page_size = 2;
    let unreadable = "the storage provider sent an answer BoxBox does not understand";
    let by_entries = fake.client(Style::Path).with_list_limits(5, 1024 * 1024).list("dir/", true).unwrap_err();
    assert_eq!(said(by_entries), unreadable);
    let by_bytes = fake.client(Style::Path).with_list_limits(100, 60).list("dir/", true).unwrap_err();
    assert_eq!(said(by_bytes), unreadable);
    // Within both caps, all six arrive.
    let ok = fake.client(Style::Path).with_list_limits(6, 1024).list("dir/", true).unwrap();
    assert_eq!(ok.objects.len(), 6);
}
