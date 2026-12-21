use std::fmt;

use serde::{Deserialize, Serialize};

wire_enum! {
    /// Problem codes the `/v1` routes return. Branch on the code, never on
    /// title or detail. New codes can appear inside v1; treat an unknown code
    /// by its HTTP status.
    pub enum ProblemCode {
        InvalidRequest = "invalid_request",
        Unauthorized = "unauthorized",
        Forbidden = "forbidden",
        NotFound = "not_found",
        Conflict = "conflict",
        PayloadTooLarge = "payload_too_large",
        UnsupportedMediaType = "unsupported_media_type",
        /// 426: this client version is no longer accepted. See
        /// [`ApiError::minimum_version`].
        UpgradeRequired = "upgrade_required",
        RateLimited = "rate_limited",
        Internal = "internal",
        BadGateway = "bad_gateway",
        Unavailable = "unavailable",
    }
}

impl ProblemCode {
    /// Every code this crate knows, in spec order.
    pub const ALL: [ProblemCode; 12] = [
        Self::InvalidRequest,
        Self::Unauthorized,
        Self::Forbidden,
        Self::NotFound,
        Self::Conflict,
        Self::PayloadTooLarge,
        Self::UnsupportedMediaType,
        Self::UpgradeRequired,
        Self::RateLimited,
        Self::Internal,
        Self::BadGateway,
        Self::Unavailable,
    ];
}

/// The RFC 9457 `application/problem+json` body of a `/v1` error.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Problem {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<ProblemCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// On `upgrade_required`: the oldest client version the runtime accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_version: Option<String>,
    /// On `rate_limited` and `unavailable`: seconds to wait before retrying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    /// On `invalid_request`: where in the body each problem is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<FieldError>>,
}

/// One invalid spot in a request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// Keys and array indexes from the body root, such as `["turns", 0, "text"]`.
    pub path: Vec<PathSegment>,
}

/// One step of a [`FieldError`] path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PathSegment {
    Key(String),
    Index(i64),
}

/// A non-2xx response. On `/v1` the body is a [`Problem`] and `code` is its
/// stable code. `code` is `None` when the body carried none.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ApiError {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub code: Option<ProblemCode>,
    pub type_: Option<String>,
    pub title: Option<String>,
    /// The runtime's explanation for this one response. Not part of
    /// `Display`, and not stable: do not branch on it.
    pub detail: Option<String>,
    pub instance: Option<String>,
    /// Set on 426 `upgrade_required` when the runtime names the oldest client
    /// version it accepts.
    pub minimum_version: Option<String>,
    /// Set on `rate_limited` and `unavailable`: seconds to wait before
    /// retrying.
    pub retry_after: Option<u64>,
    /// Set on `invalid_request`: where in the body each problem is.
    pub errors: Vec<FieldError>,
}

impl ApiError {
    pub(crate) fn new(method: &str, path: &str, status: u16, body: &[u8]) -> Self {
        let p: Problem = serde_json::from_slice(body).unwrap_or_default();
        Self::from_problem(method, path, status, p)
    }

    /// An error for `method path` that answered `status` with `problem`.
    pub fn from_problem(method: &str, path: &str, status: u16, p: Problem) -> Self {
        ApiError {
            method: method.to_owned(),
            path: path.to_owned(),
            status,
            code: p.code,
            type_: p.type_,
            title: p.title,
            detail: p.detail,
            instance: p.instance,
            minimum_version: p.minimum_version,
            retry_after: p.retry_after,
            errors: p.errors.unwrap_or_default(),
        }
    }

    /// True for 426 `upgrade_required`: update the client before retrying.
    pub fn is_upgrade_required(&self) -> bool {
        self.status == 426 || self.code == Some(ProblemCode::UpgradeRequired)
    }
}

/// Names the route, status and code. Never quotes the response body, so it is
/// safe to log.
impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oz: {} {}: HTTP {}", self.method, self.path, self.status)?;
        if let Some(code) = &self.code {
            write!(f, " {code}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ApiError {}

/// Everything a call can fail with.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The runtime answered with a non-2xx status.
    Api(Box<ApiError>),
    /// The request never got a response: DNS, TLS, connect, timeout.
    Transport(reqwest::Error),
    /// A 2xx response whose body did not decode.
    Decode {
        method: String,
        path: String,
        source: serde_json::Error,
    },
    /// Refused before sending: a bad base URL, a blank token, or a body that
    /// fails the checks the client can make.
    Invalid(String),
}

impl Error {
    /// The API error, when the runtime answered with a non-2xx status.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e.as_ref()),
            _ => None,
        }
    }

    /// The problem code, when the runtime answered with one.
    pub fn code(&self) -> Option<&ProblemCode> {
        self.api().and_then(|e| e.code.as_ref())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(e) => e.fmt(f),
            Error::Transport(e) => write!(f, "oz: {e}"),
            Error::Decode { method, path, .. } => {
                write!(f, "oz: {method} {path}: decode response")
            }
            Error::Invalid(msg) => write!(f, "oz: {msg}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Api(e) => Some(e.as_ref()),
            Error::Transport(e) => Some(e),
            Error::Decode { source, .. } => Some(source),
            Error::Invalid(_) => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::Transport(e.without_url())
    }
}
