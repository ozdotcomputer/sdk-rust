use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::{Method, RequestBuilder, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{ApiError, Error};

/// This crate's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Sent on every request. It names the client and nothing else.
pub const USER_AGENT: &str = concat!("sdk-rust/", env!("CARGO_PKG_VERSION"));

/// How much of a response body the client reads.
const MAX_RESPONSE_BYTES: usize = 1 << 20;

/// Sized for an audio upload on a slow link.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Calls one runtime as one paired device. Cheap to clone; clones share one
/// connection pool.
#[derive(Clone)]
pub struct Client {
    base_url: String,
    auth: HeaderValue,
    http: reqwest::Client,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .field("auth", &"<redacted>")
            .finish()
    }
}

/// Builds a [`Client`] with options.
pub struct ClientBuilder {
    base_url: String,
    device_token: String,
    http: Option<reqwest::Client>,
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl ClientBuilder {
    /// Sets the HTTP client. The default has a two minute timeout and the
    /// `User-Agent` set. A client passed here keeps its own settings, and the
    /// `User-Agent` is still sent on every request.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Checks the base URL and token and builds the client.
    pub fn build(self) -> Result<Client, Error> {
        let base_url = check_base_url(&self.base_url)?;
        let token = self.device_token.trim();
        if token.is_empty() {
            return Err(Error::Invalid("device token is required".into()));
        }
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
            Error::Invalid("device token has characters a header cannot carry".into())
        })?;
        auth.set_sensitive(true);
        let http = match self.http {
            Some(http) => http,
            None => reqwest::Client::builder()
                .timeout(DEFAULT_TIMEOUT)
                .user_agent(USER_AGENT)
                .build()?,
        };
        Ok(Client {
            base_url,
            auth,
            http,
        })
    }
}

impl Client {
    /// A client for the runtime at `base_url`, authenticated with the device
    /// token the runtime issued for this device. `base_url` must use https;
    /// http is accepted only for localhost and loopback addresses.
    pub fn new(base_url: &str, device_token: &str) -> Result<Client, Error> {
        Client::builder(base_url, device_token).build()
    }

    /// A builder, to set options before [`ClientBuilder::build`].
    pub fn builder(base_url: &str, device_token: &str) -> ClientBuilder {
        ClientBuilder {
            base_url: base_url.to_owned(),
            device_token: device_token.to_owned(),
            http: None,
        }
    }

    /// The runtime URL this client calls, without a trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{}", self.base_url, path))
            .header(AUTHORIZATION, self.auth.clone())
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(ACCEPT, "application/json, application/problem+json")
    }

    /// Sends `body` as JSON (`None` sends no body) and decodes a 2xx response.
    pub(crate) async fn json<B: Serialize, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, Error> {
        let mut req = self.request(method.clone(), path);
        if let Some(body) = body {
            let bytes = serde_json::to_vec(body).map_err(|e| Error::Invalid(e.to_string()))?;
            req = req.header(CONTENT_TYPE, "application/json").body(bytes);
        }
        self.send(method, path, req).await
    }

    pub(crate) async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        req: RequestBuilder,
    ) -> Result<T, Error> {
        let mut res = req.send().await?;
        let status = res.status();
        let mut raw = Vec::new();
        while let Some(chunk) = res.chunk().await? {
            let room = MAX_RESPONSE_BYTES - raw.len();
            raw.extend_from_slice(&chunk[..chunk.len().min(room)]);
            if raw.len() == MAX_RESPONSE_BYTES {
                break;
            }
        }
        if !status.is_success() {
            return Err(Error::Api(Box::new(ApiError::new(
                method.as_str(),
                path,
                status.as_u16(),
                &raw,
            ))));
        }
        serde_json::from_slice(&raw).map_err(|source| Error::Decode {
            method: method.as_str().to_owned(),
            path: path.to_owned(),
            source,
        })
    }
}

/// Refuses anything but https, except on loopback, so a device token never
/// crosses a network in the clear.
fn check_base_url(raw: &str) -> Result<String, Error> {
    let base = raw.trim().trim_end_matches('/');
    let bad = || Error::Invalid(format!("base URL must be a full https URL, got {raw:?}"));
    let url = Url::parse(base).map_err(|_| bad())?;
    let Some(host) = url.host_str() else {
        return Err(bad());
    };
    match url.scheme() {
        "https" => Ok(base.to_owned()),
        "http" if is_loopback(host) => Ok(base.to_owned()),
        "http" => Err(Error::Invalid(format!(
            "base URL must use https (http is only allowed for localhost), got {raw:?}"
        ))),
        _ => Err(bad()),
    }
}

fn is_loopback(host: &str) -> bool {
    if host == "localhost" {
        return true;
    }
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_needs_https_off_loopback() {
        for u in [
            "http://runtime.example.test",
            "ftp://runtime.example.test",
            "runtime.example.test",
            "",
        ] {
            assert!(check_base_url(u).is_err(), "accepted {u:?}");
        }
        for u in [
            "https://runtime.example.test/",
            "http://localhost:8080",
            "http://127.0.0.1:1",
            "http://[::1]:1",
        ] {
            assert!(check_base_url(u).is_ok(), "refused {u:?}");
        }
        assert_eq!(
            check_base_url("https://runtime.example.test/").unwrap(),
            "https://runtime.example.test"
        );
    }
}
