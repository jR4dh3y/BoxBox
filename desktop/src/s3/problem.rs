//! Why a bucket refused or did not answer, in plain words, from S3's error
//! code, the status, and what was being done.

/// What a request was for, so a refusal says what is not allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    List,
    Read,
    Write,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The access key ID is unknown, or the secret does not match it.
    WrongKeys,
    NoSuchBucket { bucket: String },
    /// The keys work but may not do this.
    NotAllowed(Action),
    /// The bucket is in another region, named when the provider said which.
    WrongRegion { region: Option<String> },
    /// This computer's clock is off by about this many minutes, when known.
    ClockSkew { minutes: Option<i64> },
    Unreachable { host: String },
    /// The item is no longer there.
    Gone,
    /// The object is no longer the version a copy began with: another app
    /// replaced it meanwhile.
    Changed,
    /// The bucket was removed from BoxBox here, so nothing is sent with its keys.
    Removed,
    /// Any other refusal, in the provider's words.
    Refused { code: String, message: String },
}

impl std::fmt::Display for Problem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let allowed = |what: &str| format!("These keys are not allowed to {what}. Give them access to the bucket in your storage provider’s dashboard.");
        let text = match self {
            Self::WrongKeys => "The access key ID or the secret access key is wrong. Check them in your storage provider’s dashboard.".to_string(),
            Self::NoSuchBucket { bucket } => format!("There is no bucket named “{bucket}” here. Check the bucket’s name and region."),
            Self::NotAllowed(Action::List) => allowed("see what is in this bucket"),
            Self::NotAllowed(Action::Read) => allowed("download from this bucket"),
            Self::NotAllowed(Action::Write) => allowed("add files to this bucket"),
            Self::NotAllowed(Action::Delete) => allowed("delete files in this bucket"),
            Self::WrongRegion { region: Some(region) } => format!("This bucket is in the region {region}. Enter that region and try again."),
            Self::WrongRegion { region: None } => "This bucket is in another region. Enter its region and try again.".to_string(),
            Self::ClockSkew { minutes: Some(minutes) } => {
                format!("This computer’s clock is {} off, so the storage provider refuses it. Set the correct date and time, then try again.", plural(minutes.unsigned_abs()))
            }
            Self::ClockSkew { minutes: None } => "This computer’s clock is off, so the storage provider refuses it. Set the correct date and time, then try again.".to_string(),
            Self::Unreachable { host } => format!("BoxBox cannot reach {host}. Check the address and your internet connection."),
            Self::Gone => "This item is no longer in the bucket.".to_string(),
            Self::Changed => "This item changed while BoxBox was copying it.".to_string(),
            Self::Removed => "This bucket was removed from BoxBox on this computer.".to_string(),
            Self::Refused { code, message } if message.is_empty() => format!("The storage provider refused: {code}."),
            Self::Refused { code, message } => format!("The storage provider refused: {message} ({code})"),
        };
        formatter.write_str(&text)
    }
}

impl std::error::Error for Problem {}

fn plural(minutes: u64) -> String {
    if minutes == 1 { "1 minute".into() } else { format!("{minutes} minutes") }
}

impl Problem {
    /// The problem an answer with `status` and an error `code` (absent for
    /// a body-less HEAD) describes.
    pub(crate) fn of(status: u16, failure: Option<super::xml::Failure>, context: Context<'_>) -> Self {
        // Only the ETag a copy or a move's download names is a precondition BoxBox sends.
        if status == 412 {
            return Self::Changed;
        }
        let Some(failure) = failure else {
            return match status {
                401 => Self::WrongKeys,
                403 => Self::NotAllowed(context.action),
                404 => Self::Gone,
                301 | 307 => Self::WrongRegion { region: context.region.map(str::to_string) },
                _ => Self::Refused { code: format!("HTTP {status}"), message: String::new() },
            };
        };
        match failure.code.as_str() {
            "InvalidAccessKeyId" | "SignatureDoesNotMatch" | "InvalidToken" | "InvalidSecurity" | "Unauthorized" => Self::WrongKeys,
            "NoSuchBucket" => Self::NoSuchBucket { bucket: context.bucket.to_string() },
            "AccessDenied" | "AllAccessDisabled" | "Forbidden" => Self::NotAllowed(context.action),
            "AuthorizationHeaderMalformed" | "PermanentRedirect" | "IllegalLocationConstraintException" | "TemporaryRedirect" => {
                Self::WrongRegion { region: failure.region.or_else(|| context.region.map(str::to_string)) }
            }
            "RequestTimeTooSkewed" => {
                let server = failure.server_time.as_deref().and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok());
                Self::ClockSkew { minutes: server.map(|server| (context.sent - server.with_timezone(&chrono::Utc)).num_seconds().saturating_add(30).div_euclid(60)) }
            }
            "NoSuchKey" | "NoSuchUpload" => Self::Gone,
            "PreconditionFailed" => Self::Changed,
            code => Self::Refused { code: clean(code, 64), message: clean(&failure.message, 300) },
        }
    }
}

/// What a refusal is read against.
pub(crate) struct Context<'a> {
    pub action: Action,
    pub bucket: &'a str,
    /// `x-amz-bucket-region`, which AWS sends with a wrong region's refusal.
    pub region: Option<&'a str>,
    /// When the request said it was made.
    pub sent: chrono::DateTime<chrono::Utc>,
}

/// A provider's words on one line.
fn clean(text: &str, limit: usize) -> String {
    text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::super::xml::Failure;
    use super::*;

    fn context(action: Action) -> Context<'static> {
        Context { action, bucket: "photos", region: None, sent: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().with_timezone(&chrono::Utc) }
    }

    fn coded(code: &str) -> Option<Failure> {
        Some(Failure { code: code.into(), ..Failure::default() })
    }

    #[test]
    fn refusals_read_in_plain_words() {
        let said = |status, failure, action| Problem::of(status, failure, context(action)).to_string();
        assert_eq!(said(403, coded("InvalidAccessKeyId"), Action::List), "The access key ID or the secret access key is wrong. Check them in your storage provider’s dashboard.");
        assert_eq!(Problem::of(403, coded("SignatureDoesNotMatch"), context(Action::List)), Problem::WrongKeys);
        assert_eq!(said(404, coded("NoSuchBucket"), Action::List), "There is no bucket named “photos” here. Check the bucket’s name and region.");
        assert_eq!(said(403, coded("AccessDenied"), Action::List), "These keys are not allowed to see what is in this bucket. Give them access to the bucket in your storage provider’s dashboard.");
        assert!(said(403, None, Action::Write).contains("not allowed to add files"), "a HEAD or PUT refused without a body");
        assert!(said(403, coded("AccessDenied"), Action::Delete).contains("not allowed to delete files"));
        assert_eq!(Problem::of(404, None, context(Action::Read)), Problem::Gone);
        for (status, failure) in [(412, coded("PreconditionFailed")), (412, None), (200, coded("PreconditionFailed"))] {
            assert_eq!(Problem::of(status, failure, context(Action::Write)), Problem::Changed, "{status}");
        }
        let unknown = Problem::of(500, Some(Failure { code: "InternalError".into(), message: "We encountered an\ninternal error.".into(), ..Failure::default() }), context(Action::Read));
        assert_eq!(unknown.to_string(), "The storage provider refused: We encountered an internal error. (InternalError)");
    }

    #[test]
    fn a_skewed_clock_says_by_how_much() {
        let skewed = Failure { code: "RequestTimeTooSkewed".into(), server_time: Some("2026-01-01T00:20:00Z".into()), ..Failure::default() };
        let problem = Problem::of(403, Some(skewed), context(Action::List));
        assert_eq!(problem, Problem::ClockSkew { minutes: Some(-20) });
        assert_eq!(problem.to_string(), "This computer’s clock is 20 minutes off, so the storage provider refuses it. Set the correct date and time, then try again.");
        assert_eq!(Problem::of(403, coded("RequestTimeTooSkewed"), context(Action::List)), Problem::ClockSkew { minutes: None });
    }

    #[test]
    fn a_wrong_region_names_the_right_one() {
        let malformed = Failure { code: "AuthorizationHeaderMalformed".into(), region: Some("eu-west-1".into()), ..Failure::default() };
        assert_eq!(Problem::of(400, Some(malformed), context(Action::List)).to_string(), "This bucket is in the region eu-west-1. Enter that region and try again.");
        let redirected = Problem::of(301, None, Context { region: Some("ap-south-1"), ..context(Action::List) });
        assert_eq!(redirected, Problem::WrongRegion { region: Some("ap-south-1".into()) });
    }
}
