//! An S3-compatible bucket reached from this computer: where the bucket
//! answers (`service`), requests signed with AWS Signature Version 4
//! (`sigv4`), S3's XML read at the boundary (`xml`), refusals in plain
//! words (`problem`), and the requests themselves (`client`). No request
//! goes through a BoxBox server.

pub(crate) mod client;
pub(crate) mod problem;
pub(crate) mod service;
pub(crate) mod sigv4;
mod xml;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod client_test;

pub(crate) use client::Client;
pub(crate) use problem::Problem;
pub(crate) use service::Service;
pub(crate) use sigv4::Keys;
