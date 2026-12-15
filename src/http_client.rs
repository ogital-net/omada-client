//! Pluggable HTTP transport abstraction for [`crate::OmadaClient`].
//!
//! By default the `reqwest` feature is enabled and [`reqwest::Client`]
//! implements [`HttpClient`]. To bring your own HTTP client (such as a custom
//! `hyper` / `hyper-util` wrapper or middleware stack), disable default
//! features and implement [`HttpClient`] for your type, or enable the optional
//! `hyper-util` feature for a built-in implementation on
//! `hyper_util::client::legacy::Client`.

use std::{fmt::Display, future::Future, sync::Arc};

use bytes::Bytes;
use http::{
    HeaderMap, Method, Request, Response, Uri,
    header::{HeaderName, HeaderValue},
};
use log::{Level, log_enabled, trace};

use crate::{Error, Result, json};

/// Type-erased transport error returned by an [`HttpClient`] implementation.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Async HTTP transport used by [`crate::OmadaClient`] and
/// [`crate::AuthSession`].
///
/// Built on the standard [`http`] and [`bytes`] vocabulary types so any client
/// in the `hyper` / `tower` / `reqwest` ecosystem can be plugged in directly.
///
/// Blanket implementations are provided for `&H`, [`Arc<H>`], and [`Box<H>`],
/// so you can share a single client instance across your application without
/// cloning or recreating its connection pool.
///
/// # Example: implementing for a custom `hyper-util` wrapper
///
/// ```ignore
/// use omada_client::{bytes::Bytes, http::{Request, Response}, HttpClient};
/// use http_body_util::{BodyExt as _, Full};
///
/// impl HttpClient for MyHyperClient {
///     type Error = MyError;
///
///     async fn send(&self, request: Request<Bytes>) -> Result<Response<Bytes>, Self::Error> {
///         let resp = self.inner.request(request.map(Full::new)).await?;
///         let (parts, body) = resp.into_parts();
///         let bytes = body.collect().await?.to_bytes();
///         Ok(Response::from_parts(parts, bytes))
///     }
/// }
/// ```
pub trait HttpClient: Send + Sync {
    /// Transport error type returned when sending a request or reading the
    /// response body fails.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Sends an HTTP request with a buffered byte body and returns the full
    /// buffered HTTP response.
    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = std::result::Result<Response<Bytes>, Self::Error>> + Send;
}

impl<H: HttpClient + ?Sized> HttpClient for &H {
    type Error = H::Error;

    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = std::result::Result<Response<Bytes>, Self::Error>> + Send {
        (**self).send(request)
    }
}

impl<H: HttpClient + ?Sized> HttpClient for Arc<H> {
    type Error = H::Error;

    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = std::result::Result<Response<Bytes>, Self::Error>> + Send {
        (**self).send(request)
    }
}

impl<H: HttpClient + ?Sized> HttpClient for Box<H> {
    type Error = H::Error;

    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = std::result::Result<Response<Bytes>, Self::Error>> + Send {
        (**self).send(request)
    }
}

// ── Built-in `reqwest::Client` implementation ─────────────────────────────────

#[cfg(feature = "reqwest")]
impl HttpClient for reqwest::Client {
    type Error = reqwest::Error;

    async fn send(
        &self,
        request: Request<Bytes>,
    ) -> std::result::Result<Response<Bytes>, Self::Error> {
        let (parts, body) = request.into_parts();
        let mut builder = self.request(parts.method, parts.uri.to_string());
        for (name, value) in &parts.headers {
            builder = builder.header(name, value);
        }
        if !body.is_empty() {
            builder = builder.body(body);
        }

        let resp = builder.send().await?;
        let status = resp.status();
        let version = resp.version();
        let headers = resp.headers().clone();
        let bytes = resp.bytes().await?;

        let mut out = Response::new(bytes);
        *out.status_mut() = status;
        *out.version_mut() = version;
        *out.headers_mut() = headers;
        Ok(out)
    }
}

// ── Built-in `hyper_util::client::legacy::Client` implementation ──────────────

/// Error returned by the built-in [`hyper_util::client::legacy::Client`]
/// [`HttpClient`] implementation.
#[cfg(feature = "hyper-util")]
#[derive(Debug, thiserror::Error)]
pub enum HyperUtilError {
    /// Failed to send the HTTP request.
    #[error(transparent)]
    Client(#[from] hyper_util::client::legacy::Error),

    /// Failed to collect the HTTP response body.
    #[error("failed to read response body: {0}")]
    Body(#[source] BoxError),
}

#[cfg(feature = "hyper-util")]
impl<C, B> HttpClient for hyper_util::client::legacy::Client<C, B>
where
    C: hyper_util::client::legacy::connect::Connect + Clone + Send + Sync + 'static,
    B: http_body::Body + From<Bytes> + Send + Unpin + 'static,
    B::Data: Send,
    B::Error: Into<BoxError>,
{
    type Error = HyperUtilError;

    async fn send(
        &self,
        request: Request<Bytes>,
    ) -> std::result::Result<Response<Bytes>, Self::Error> {
        use http_body_util::BodyExt as _;

        let resp = self.request(request.map(B::from)).await?;
        let (parts, body) = resp.into_parts();
        let bytes = body
            .collect()
            .await
            .map_err(|e| HyperUtilError::Body(Box::new(e)))?
            .to_bytes();
        Ok(Response::from_parts(parts, bytes))
    }
}

// ── Internal request builder & trace logging ──────────────────────────────────

/// Returns `true` for header names whose values carry credentials or session
/// tokens and should be redacted in logs.
fn is_sensitive_header(name: &HeaderName) -> bool {
    name == http::header::AUTHORIZATION
        || name == http::header::COOKIE
        || name == http::header::SET_COOKIE
        || name.as_str().eq_ignore_ascii_case("csrf-token")
}

/// Logs the request line, headers (with credentials redacted), and UTF-8 body
/// at TRACE level.
fn log_request(req: &Request<Bytes>) {
    trace!("--> {} {}", req.method(), req.uri());
    for (name, value) in req.headers() {
        if is_sensitive_header(name) {
            trace!("    {name}: <redacted>");
        } else {
            trace!("    {name}: {}", value.to_str().unwrap_or("<binary>"));
        }
    }
    if !req.body().is_empty() {
        trace!("    {}", String::from_utf8_lossy(req.body()));
    }
}

/// Logs the response status line and headers (with cookies redacted) at TRACE
/// level.
fn log_response_head(resp: &Response<Bytes>) {
    trace!("<-- {}", resp.status());
    for (name, value) in resp.headers() {
        if is_sensitive_header(name) {
            trace!("    {name}: <redacted>");
        } else {
            trace!("    {name}: {}", value.to_str().unwrap_or("<binary>"));
        }
    }
}

/// Internal ergonomic request builder over any [`HttpClient`].
pub(crate) struct HttpRequest<'a, H: ?Sized> {
    client: &'a H,
    method: Method,
    url: String,
    has_query: bool,
    headers: HeaderMap,
    body: Bytes,
    build_err: Option<BoxError>,
}

impl<'a, H: HttpClient + ?Sized> HttpRequest<'a, H> {
    fn new(client: &'a H, method: Method, url: impl Into<String>) -> Self {
        let url = url.into();
        let has_query = url.contains('?');
        Self {
            client,
            method,
            url,
            has_query,
            headers: HeaderMap::new(),
            body: Bytes::new(),
            build_err: None,
        }
    }

    pub(crate) fn header(mut self, name: &str, value: impl AsRef<str>) -> Self {
        if self.build_err.is_none() {
            match (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(value.as_ref()),
            ) {
                (Ok(h_name), Ok(h_val)) => {
                    self.headers.append(h_name, h_val);
                }
                (Err(e), _) => self.build_err = Some(Box::new(e)),
                (_, Err(e)) => self.build_err = Some(Box::new(e)),
            }
        }
        self
    }

    pub(crate) fn query<K: AsRef<str>, V: Display>(mut self, pairs: &[(K, V)]) -> Self {
        if pairs.is_empty() {
            return self;
        }
        let mut ser = form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(k.as_ref(), &v.to_string());
        }
        let encoded = ser.finish();
        if !encoded.is_empty() {
            self.url.push(if self.has_query { '&' } else { '?' });
            self.url.push_str(&encoded);
            self.has_query = true;
        }
        self
    }

    pub(crate) fn body_json<B: serde::Serialize>(mut self, body: &B) -> Result<Self> {
        let bytes = json::to_vec(body).map_err(Error::Json)?;
        self.body = Bytes::from(bytes);
        self.headers.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        Ok(self)
    }

    pub(crate) async fn send_json<T>(self) -> Result<T>
    where
        T: for<'de> serde::Deserialize<'de>,
    {
        if let Some(err) = self.build_err {
            return Err(Error::Http(err));
        }

        let uri: Uri = self.url.parse().map_err(|e| Error::Http(Box::new(e)))?;
        let mut req = Request::new(self.body);
        *req.method_mut() = self.method;
        *req.uri_mut() = uri;
        *req.headers_mut() = self.headers;

        let do_log = log_enabled!(Level::Trace);
        if do_log {
            log_request(&req);
        }

        let resp = self
            .client
            .send(req)
            .await
            .map_err(|e| Error::Http(Box::new(e)))?;

        if do_log {
            log_response_head(&resp);
        }

        let status = resp.status();
        let bytes = resp.into_body();
        if do_log && !bytes.is_empty() {
            trace!("    {}", String::from_utf8_lossy(&bytes));
        }

        match json::from_slice::<T>(&bytes) {
            Ok(parsed) => Ok(parsed),
            Err(_) if !status.is_success() => Err(Error::HttpStatus {
                status,
                body: String::from_utf8_lossy(&bytes).into_owned(),
            }),
            Err(err) => Err(Error::Json(err)),
        }
    }
}

/// Internal convenience methods mirroring `reqwest::Client`'s verb helpers.
pub(crate) trait HttpClientExt: HttpClient {
    fn get(&self, url: impl Into<String>) -> HttpRequest<'_, Self> {
        HttpRequest::new(self, Method::GET, url)
    }

    fn post(&self, url: impl Into<String>) -> HttpRequest<'_, Self> {
        HttpRequest::new(self, Method::POST, url)
    }

    fn put(&self, url: impl Into<String>) -> HttpRequest<'_, Self> {
        HttpRequest::new(self, Method::PUT, url)
    }

    fn patch(&self, url: impl Into<String>) -> HttpRequest<'_, Self> {
        HttpRequest::new(self, Method::PATCH, url)
    }

    fn delete(&self, url: impl Into<String>) -> HttpRequest<'_, Self> {
        HttpRequest::new(self, Method::DELETE, url)
    }
}

impl<H: HttpClient + ?Sized> HttpClientExt for H {}
