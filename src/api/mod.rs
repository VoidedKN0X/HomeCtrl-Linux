// SPDX-License-Identifier: GPL-3.0-only
//! Talking to Home Assistant over HTTP: one [Session] per server, on the address that answers
//! (the local one first, then the remote one), carrying its access token (refreshed when it runs
//! out) and its pinned certificate. The token only goes to that server: a redirect to another host
//! is refused. Answers are size-limited, so a broken server can't fill the phone's memory.

pub mod dial;
pub mod ha;
pub mod tls;
pub mod ws;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;

use crate::data::servers::{self, Server, Tokens};
use crate::i18n::{f, t};

pub const USER_AGENT: &str = concat!("HomeCtrl/", env!("CARGO_PKG_VERSION"), " (Linux)");
pub const MAX_JSON_BYTES: usize = 48 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum ApiError {
    Status(u16, Option<String>),
    /// The access token was refused.
    Unauthorized,
    /// The refresh token was refused (revoked, or the user removed): sign in again.
    SignedOut,
    NotHomeAssistant,
    UntrustedCertificate,
    PinMismatch,
    UnknownHost,
    Refused,
    Timeout,
    Tls(String),
    Network,
    /// The phone has no route there (IPv6 or a VPN that leads nowhere).
    NoRoute,
    /// Reset or closed halfway.
    Broken,
    TooLarge,
    RedirectRefused(String),
    /// A change that would have gone on as a GET (to this host).
    Moved(String),
    Locked,
    /// The keyring didn't answer: the sign-in can't be read now.
    Silent,
    /// The saved sign-in can't be opened any more (in words): sign in again.
    Unreadable(String),
    NoAddress,
    Message(String),
    /// An error result over the WebSocket API: its code ("config_not_found") and message.
    #[allow(dead_code)]
    Ha(String, String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, fm: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fm.write_str(&self.message())
    }
}
impl std::error::Error for ApiError {}

impl ApiError {
    pub fn message(&self) -> String {
        match self {
            ApiError::Status(404, _) => t("Not found on the server. It may have been removed, or the integration isn't set up.").into(),
            ApiError::Status(403, _) => t("Not allowed: your Home Assistant user needs to be an administrator for this.").into(),
            ApiError::Status(c, d) => f("The server answered with an error ({code}). {detail}", &[("code", c), ("detail", &d.clone().unwrap_or_default())]).trim().to_string(),
            ApiError::Unauthorized => t("Home Assistant refused the access token. Sign in again.").into(),
            ApiError::SignedOut => t("You were signed out of Home Assistant. Sign in again.").into(),
            ApiError::NotHomeAssistant => t("Something answered at this address, but it isn't Home Assistant. Check the address and port.").into(),
            ApiError::UntrustedCertificate => t("The server's certificate isn't trusted by this phone.").into(),
            ApiError::PinMismatch => t("The server's certificate has changed since you trusted it. If you replaced it yourself, trust the new one in the server's settings.").into(),
            ApiError::UnknownHost => t("Can't find the server. Check the address and that you're on the right network.").into(),
            ApiError::Refused => t("Connection refused. Is Home Assistant running, and is the port right?").into(),
            ApiError::Timeout => t("The server took too long to answer.").into(),
            ApiError::Tls(m) => f("Secure connection failed: {reason}", &[("reason", m)]),
            ApiError::Network => t("Network error").into(),
            ApiError::NoRoute => t("There's no way to the server on this connection. Check the network, and your VPN if you use one.").into(),
            ApiError::Broken => t("The connection to the server was broken off.").into(),
            ApiError::TooLarge => t("The server sent an unexpectedly large answer, so HomeCtrl didn't read it.").into(),
            ApiError::RedirectRefused(h) => f("Refused to send this request on to another server ({host}).", &[("host", h)]),
            ApiError::Moved(h) => f("The server sent this change on to another address ({host}), so it wasn't carried out. Check the server address in HomeCtrl.", &[("host", h)]),
            ApiError::Locked => t("HomeCtrl is locked. Unlock it and try again.").into(),
            ApiError::Silent => servers::Silent.to_string(),
            ApiError::NoAddress => t("No address is set for this server.").into(),
            ApiError::Message(m) | ApiError::Unreadable(m) => m.clone(),
            ApiError::Ha(_, m) if !m.is_empty() => m.clone(),
            ApiError::Ha(..) => t("Home Assistant couldn't do that.").into(),
        }
    }

    pub fn from_reqwest(e: &reqwest::Error) -> ApiError {
        if let Some(t) = tls_problem(e) {
            return t;
        }
        if e.is_timeout() {
            return ApiError::Timeout;
        }
        let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
        while let Some(c) = cur {
            let text = c.to_string().to_lowercase();
            if text.contains("redirect refused:") {
                return ApiError::RedirectRefused(text.split("redirect refused:").nth(1).unwrap_or("").trim().to_string());
            }
            if text.contains("change sent on:") {
                return ApiError::Moved(text.split("change sent on:").nth(1).unwrap_or("").trim().to_string());
            }
            if text.contains("dns error") || text.contains("failed to lookup") || text.contains("name or service not known") || text.contains("no address associated") {
                return ApiError::UnknownHost;
            }
            if text.contains("connection refused") {
                return ApiError::Refused;
            }
            if text.contains("timed out") {
                return ApiError::Timeout;
            }
            if text.contains("network is unreachable") || text.contains("no route to host") || text.contains("host is unreachable") {
                return ApiError::NoRoute;
            }
            if text.contains("connection reset") || text.contains("broken pipe") || text.contains("connection closed before") || text.contains("unexpected eof") {
                return ApiError::Broken;
            }
            cur = c.source();
        }
        ApiError::Network
    }

    pub fn from_io(e: &std::io::Error) -> ApiError {
        use std::io::ErrorKind as K;
        match e.kind() {
            K::ConnectionRefused => ApiError::Refused,
            K::TimedOut => ApiError::Timeout,
            K::NetworkUnreachable | K::HostUnreachable | K::AddrNotAvailable => ApiError::NoRoute,
            K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof => ApiError::Broken,
            K::NotFound => ApiError::UnknownHost,
            // What the resolver says has no kind of its own.
            _ if e.to_string().contains("lookup") => ApiError::UnknownHost,
            _ => ApiError::Network,
        }
    }

    /// Worth trying the other address (the server can't be reached on this one).
    pub fn unreachable(&self) -> bool {
        matches!(self, ApiError::UnknownHost | ApiError::Refused | ApiError::Timeout | ApiError::Network | ApiError::NoRoute | ApiError::Broken)
    }
}

/// A certificate problem somewhere in `e`'s causes.
pub fn tls_problem(e: &(dyn std::error::Error + 'static)) -> Option<ApiError> {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(c) = cur {
        let text = c.to_string();
        if text.contains(tls::PIN_MISMATCH) {
            return Some(ApiError::PinMismatch);
        }
        if let Some(r) = c.downcast_ref::<rustls::Error>() {
            return Some(match r {
                rustls::Error::General(g) if g.contains(tls::PIN_MISMATCH) => ApiError::PinMismatch,
                rustls::Error::InvalidCertificate(_) => ApiError::UntrustedCertificate,
                other => ApiError::Tls(other.to_string()),
            });
        }
        if text.contains("invalid peer certificate") || text.contains("UnknownIssuer") {
            return Some(ApiError::UntrustedCertificate);
        }
        cur = c.source();
    }
    None
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        if e.downcast_ref::<servers::Locked>().is_some() {
            return ApiError::Locked;
        }
        if e.downcast_ref::<servers::Silent>().is_some() {
            return ApiError::Silent;
        }
        if let Some(e) = e.downcast_ref::<servers::Unreadable>() {
            return ApiError::Unreadable(e.to_string());
        }
        match e.downcast::<ApiError>() {
            Ok(a) => a,
            Err(e) => ApiError::Message(e.to_string()),
        }
    }
}

fn origin_of(u: &url::Url) -> String {
    format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(0))
}

/// "host:port" of an address: the key its trusted certificate is kept under.
pub fn pin_key(u: &url::Url) -> String {
    format!("{}:{}", u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(0))
}

/// `changes`: for everything that isn't a GET. After 301, 302 or 303 a change goes on as a GET, and its "200 OK"
/// would only say that the page is there: that is an error. 307 and 308 keep the change.
pub fn http_client(pin: Option<String>, changes: bool) -> reqwest::Client {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        // The token never follows a redirect to another server.
        let first = attempt.previous().first().cloned();
        if attempt.previous().len() > 5 {
            return attempt.error("too many redirects");
        }
        match first {
            Some(f) if origin_of(&f) == origin_of(attempt.url()) => {
                if changes && !matches!(attempt.status().as_u16(), 307 | 308) {
                    let host = attempt.url().host_str().unwrap_or("").to_string();
                    return attempt.error(format!("change sent on: {host}"));
                }
                attempt.follow()
            }
            _ => {
                let host = attempt.url().host_str().unwrap_or("").to_string();
                attempt.error(format!("redirect refused: {host}"))
            }
        }
    });
    reqwest::Client::builder().referer(false).use_preconfigured_tls(tls::client_config(pin)).user_agent(USER_AGENT).connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30)).redirect(policy).build().expect("http client")
}

pub async fn bytes_at_most(r: reqwest::Response, max: usize) -> Result<Vec<u8>, ApiError> {
    if r.content_length().is_some_and(|l| l as usize > max) {
        return Err(ApiError::TooLarge);
    }
    let mut out = Vec::new();
    let mut s = r.bytes_stream();
    while let Some(c) = s.next().await {
        let c = c.map_err(|e| ApiError::from_reqwest(&e))?;
        out.extend_from_slice(&c);
        if out.len() > max {
            return Err(ApiError::TooLarge);
        }
    }
    Ok(out)
}

fn error_detail(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let d = v.get("message").or_else(|| v.get("error_description")).or_else(|| v.get("error"))?;
    Some(d.as_str().map(str::to_owned).unwrap_or_else(|| d.to_string()).chars().take(300).collect())
}

/// Home Assistant's own no to a refresh token (its auth component knows these three), not a proxy's page or JSON.
fn signed_out(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|v| matches!(v["error"].as_str(), Some("invalid_grant" | "invalid_request" | "access_denied")))
}

#[cfg(test)]
#[test]
fn only_home_assistants_own_words_are_a_sign_out() {
    for ours in [r#"{"error": "invalid_grant"}"#, r#"{"error":"invalid_request","error_description":"Invalid client id"}"#, r#"{"error":"access_denied","error_description":"User is not active"}"#] {
        assert!(signed_out(ours.as_bytes()), "{ours}");
    }
    for other in [r#"{"error":"unauthorized"}"#, r#"{"error":{"code":"invalid_grant"}}"#, r#"{"message":"invalid_grant"}"#, r#""invalid_grant""#, "<html>403 Forbidden</html>", "403: Forbidden", ""] {
        assert!(!signed_out(other.as_bytes()), "{other}");
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------------------------------------------------------------- sessions

struct State {
    server: Server,
    /// The address in use and its clients (for what is read, and for changes).
    base: Option<(url::Url, reqwest::Client, reqwest::Client)>,
    /// Tokens of a server that isn't saved yet (sign-in), or the cached ones.
    tokens: Option<Tokens>,
}

/// Everything needed to talk to one server.
pub struct Session {
    state: Mutex<State>,
    /// Saved servers keep their refreshed tokens; a sign-in in progress doesn't.
    saved: bool,
    refreshing: tokio::sync::Mutex<()>,
}

static SESSIONS: Mutex<Option<HashMap<String, Arc<Session>>>> = Mutex::new(None);

/// The session for the saved server `id`, kept while the server's settings stay the same.
pub fn session(id: &str) -> Option<Arc<Session>> {
    let server = servers::get(id)?;
    let mut g = SESSIONS.lock().ok()?;
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(s) = map.get(id) {
        let same = {
            let st = s.state.lock().ok()?;
            st.server.urls() == server.urls() && st.server.pins == server.pins && st.server.secret == server.secret
        };
        if same {
            return Some(s.clone());
        }
    }
    let s = Arc::new(Session::new(server, None, true));
    map.insert(id.to_string(), s.clone());
    Some(s)
}

/// Forgets every session (locked, unlocked, signed out).
pub fn forget_sessions() {
    if let Ok(mut g) = SESSIONS.lock() {
        *g = None;
    }
}

impl Session {
    pub fn new(server: Server, tokens: Option<Tokens>, saved: bool) -> Session {
        Session { state: Mutex::new(State { server, base: None, tokens }), saved, refreshing: tokio::sync::Mutex::new(()) }
    }

    pub fn server(&self) -> Server {
        self.state.lock().map(|s| s.server.clone()).unwrap_or_default()
    }

    fn pin_for(server: &Server, u: &url::Url) -> Option<String> {
        server.pins.get(&pin_key(u)).cloned()
    }

    /// The address in use (found by [Session::connect]).
    pub fn current_base(&self) -> Option<url::Url> {
        self.state.lock().ok().and_then(|s| s.base.as_ref().map(|b| b.0.clone()))
    }

    /// Whether the address in use is the local one.
    pub fn on_local(&self) -> bool {
        let st = match self.state.lock() {
            Ok(s) => s,
            Err(_) => return false,
        };
        let local = st.server.internal_url.trim().trim_end_matches('/').to_string();
        st.base.as_ref().is_some_and(|b| !local.is_empty() && b.0.as_str().trim_end_matches('/') == local)
    }

    /// Forgets the address in use, so the next request looks again (after a network change).
    pub fn reset_base(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.base = None;
        }
    }

    /// The pinned certificate for `u` (WebSocket connections).
    pub fn pin(&self, u: &url::Url) -> Option<String> {
        self.state.lock().ok().and_then(|s| Self::pin_for(&s.server, u))
    }

    /// Finds the address that answers: the local one first (briefly), then the remote one.
    /// Asks one address whether it is Home Assistant, waiting at most `wait` seconds.
    async fn probe(server: &Server, raw: &str, wait: u64) -> Result<(url::Url, reqwest::Client, reqwest::Client), ApiError> {
        let mut u = url::Url::parse(raw).map_err(|_| ApiError::NoAddress)?;
        if !u.path().ends_with('/') {
            let p = format!("{}/", u.path());
            u.set_path(&p);
        }
        let pin = Self::pin_for(server, &u);
        let http = http_client(pin.clone(), false);
        // /auth/providers needs no token (so no failed-login warning in Home Assistant's log) and
        // only Home Assistant answers it like this.
        let r = http.get(u.join("auth/providers").expect("url")).timeout(Duration::from_secs(wait)).send().await.map_err(|e| ApiError::from_reqwest(&e))?;
        let code = r.status().as_u16();
        let body = bytes_at_most(r, 64 * 1024).await.unwrap_or_default();
        if code == 200 && String::from_utf8_lossy(&body).contains("\"type\"") {
            Ok((u, http, http_client(pin, true)))
        } else if code >= 500 {
            // A proxy in front of a Home Assistant that is down (or Home Assistant still starting): its status, plainly.
            Err(ApiError::Status(code, None))
        } else {
            Err(ApiError::NotHomeAssistant)
        }
    }

    fn use_base(&self, b: (url::Url, reqwest::Client, reqwest::Client)) -> url::Url {
        let u = b.0.clone();
        if let Ok(mut s) = self.state.lock() {
            s.base = Some(b);
        }
        u
    }

    /// Finds the address that answers: the local one first (briefly), then the remote one.
    pub async fn connect(&self) -> Result<url::Url, ApiError> {
        if let Some(b) = self.current_base() {
            return Ok(b);
        }
        let server = self.server();
        let urls = server.urls();
        if urls.is_empty() {
            return Err(ApiError::NoAddress);
        }
        let mut last = ApiError::NoAddress;
        let n = urls.len();
        for (i, raw) in urls.into_iter().enumerate() {
            // The local address gets a short time to answer when there's another one.
            match Self::probe(&server, &raw, if i + 1 < n { 4 } else { 15 }).await {
                Ok(b) => {
                    crate::debug(&format!("api: using {}", if i == 0 && !server.internal_url.is_empty() { "local address" } else { "remote address" }));
                    return Ok(self.use_base(b));
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The same choice, for a screen someone is waiting for: both addresses are asked at once.
    /// The local one wins when it answers within a moment; away from home the remote one is used
    /// without first waiting out the local one.
    pub async fn connect_quickly(&self) -> Result<url::Url, ApiError> {
        if let Some(b) = self.current_base() {
            return Ok(b);
        }
        let server = self.server();
        let urls = server.urls();
        match urls.len() {
            0 => return Err(ApiError::NoAddress),
            1 => return Ok(self.use_base(Self::probe(&server, &urls[0], 15).await?)),
            _ => {}
        }
        let local = Self::probe(&server, &urls[0], 6);
        let remote = Self::probe(&server, &urls[1], 15);
        tokio::pin!(local);
        tokio::pin!(remote);
        // The local address's head start.
        if let Ok(Ok(b)) = tokio::time::timeout(Duration::from_millis(1200), &mut local).await {
            return Ok(self.use_base(b));
        }
        let mut local_done = false;
        let mut remote_err = None;
        loop {
            tokio::select! {
                l = &mut local, if !local_done => match l {
                    Ok(b) => return Ok(self.use_base(b)),
                    Err(_) => local_done = true,
                },
                r = &mut remote, if remote_err.is_none() => match r {
                    Ok(b) => return Ok(self.use_base(b)),
                    Err(e) => remote_err = Some(e),
                },
                else => return Err(remote_err.unwrap_or(ApiError::Network)),
            }
            if local_done && remote_err.is_some() {
                return Err(remote_err.unwrap_or(ApiError::Network));
            }
        }
    }

    fn clients(&self) -> Option<(url::Url, reqwest::Client, reqwest::Client)> {
        self.state.lock().ok().and_then(|s| s.base.clone())
    }

    fn cached_tokens(&self) -> Result<Tokens, ApiError> {
        if let Some(t) = self.state.lock().ok().and_then(|s| s.tokens.clone()) {
            return Ok(t);
        }
        let id = self.server().id;
        let t = servers::tokens(&id).map_err(ApiError::from)?;
        if let Ok(mut s) = self.state.lock() {
            s.tokens = Some(t.clone());
        }
        Ok(t)
    }

    /// A valid access token, refreshed first when it has run out (or is about to).
    pub async fn token(&self) -> Result<String, ApiError> {
        let t = self.cached_tokens()?;
        if t.expires_at == 0 || t.expires_at - 60 > now_secs() {
            if t.access_token.is_empty() {
                return Err(ApiError::SignedOut);
            }
            return Ok(t.access_token);
        }
        self.refresh().await
    }

    /// A valid access token and the seconds it stays valid, for Home Assistant's own pages in the
    /// web view (`force`: a fresh one). A long-lived token is handed over as valid for a day at a
    /// time: the page asks again.
    pub async fn token_for_page(&self, force: bool) -> Result<(String, i64), ApiError> {
        if force {
            self.token_refused();
        }
        let access = self.token().await?;
        let exp = self.cached_tokens()?.expires_at;
        Ok((access, if exp == 0 { 86_400 } else { (exp - now_secs()).max(60) }))
    }

    /// Gets a new access token with the refresh token.
    pub async fn refresh(&self) -> Result<String, ApiError> {
        let _one = self.refreshing.lock().await;
        let t = self.cached_tokens()?;
        if t.expires_at != 0 && t.expires_at - 60 > now_secs() {
            return Ok(t.access_token);
        }
        if t.refresh_token.is_empty() {
            return Err(ApiError::Unauthorized);
        }
        let base = self.connect().await?;
        let (_, _, http) = self.clients().ok_or(ApiError::Network)?;
        let server = self.server();
        let r = http
            .post(base.join("auth/token").expect("url"))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", t.refresh_token.as_str()), ("client_id", server.client_id.as_str())])
            .send()
            .await
            .map_err(|e| ApiError::from_reqwest(&e))?;
        let code = r.status().as_u16();
        let body = bytes_at_most(r, 64 * 1024).await?;
        if matches!(code, 400 | 401 | 403) {
            // (Anything else goes on being tried, with longer and longer pauses.)
            return Err(if signed_out(&body) { ApiError::SignedOut } else { ApiError::NotHomeAssistant });
        }
        if code != 200 {
            return Err(ApiError::Status(code, error_detail(&String::from_utf8_lossy(&body))));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| ApiError::NotHomeAssistant)?;
        let access = v["access_token"].as_str().unwrap_or("").to_string();
        if access.is_empty() {
            return Err(ApiError::NotHomeAssistant);
        }
        let nt = Tokens { access_token: access.clone(), refresh_token: t.refresh_token.clone(), expires_at: now_secs() + v["expires_in"].as_i64().unwrap_or(1800) };
        if let Ok(mut s) = self.state.lock() {
            s.tokens = Some(nt.clone());
        }
        if self.saved {
            match servers::refreshed(&server.id, &server.secret, &nt) {
                Ok(Some(sealed)) => {
                    if let Ok(mut s) = self.state.lock() {
                        s.server.secret = sealed;
                    }
                }
                // You signed out while the answer was on its way: it isn't used either.
                _ if !servers::get(&server.id).is_some_and(|s| s.signed_in()) => {
                    if let Ok(mut s) = self.state.lock() {
                        s.tokens = Some(Tokens::default());
                    }
                    return Err(ApiError::SignedOut);
                }
                _ => {}
            }
        }
        crate::debug("api: access token refreshed");
        Ok(access)
    }

    /// The access token was refused although it should be valid: force a refresh next time.
    pub fn token_refused(&self) {
        if let Ok(mut s) = self.state.lock()
            && let Some(t) = s.tokens.as_mut()
                && t.expires_at != 0 {
                    t.expires_at = 1;
                }
    }

    fn url(base: &url::Url, path: &str) -> url::Url {
        base.join(path.trim_start_matches('/')).unwrap_or_else(|_| base.clone())
    }

    /// Sends a request with the token; one retry after refreshing it when it's refused.
    async fn send(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<reqwest::Response, ApiError> {
        let base = self.connect().await?;
        for attempt in 0..2 {
            let token = self.token().await?;
            let (_, http, changes) = self.clients().ok_or(ApiError::Network)?;
            let client = if method == reqwest::Method::GET { http } else { changes };
            let mut req = client.request(method.clone(), Self::url(&base, path)).bearer_auth(&token);
            if let Some(b) = &body {
                req = req.header("Content-Type", "application/json").body(b.to_string());
            }
            let r = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    let err = ApiError::from_reqwest(&e);
                    if err.unreachable() {
                        // Maybe we left home: look for the address again next time.
                        self.reset_base();
                    }
                    return Err(err);
                }
            };
            if r.status().as_u16() == 401 {
                if attempt == 0 && self.cached_tokens().is_ok_and(|t| t.expires_at != 0) {
                    self.token_refused();
                    continue;
                }
                return Err(ApiError::Unauthorized);
            }
            return Ok(r);
        }
        Err(ApiError::Unauthorized)
    }

    async fn checked(r: reqwest::Response, max: usize) -> Result<Vec<u8>, ApiError> {
        let status = r.status();
        let body = bytes_at_most(r, max).await?;
        if !status.is_success() {
            return Err(ApiError::Status(status.as_u16(), error_detail(&String::from_utf8_lossy(&body))));
        }
        Ok(body)
    }

    pub async fn get_json(&self, path: &str) -> Result<Value, ApiError> {
        let r = self.send(reqwest::Method::GET, path, None).await?;
        let b = Self::checked(r, MAX_JSON_BYTES).await?;
        serde_json::from_slice(&b).map_err(|_| ApiError::NotHomeAssistant)
    }

    pub async fn post_json(&self, path: &str, body: Value) -> Result<Value, ApiError> {
        let r = self.send(reqwest::Method::POST, path, Some(body)).await?;
        let b = Self::checked(r, MAX_JSON_BYTES).await?;
        if b.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&b).map_err(|_| ApiError::NotHomeAssistant)
    }

    /// POST without the token, to a full address (the mobile app webhook).
    pub async fn post_plain(&self, u: &str, body: Value) -> Result<(u16, Vec<u8>), ApiError> {
        let (_, _, http) = self.clients().ok_or(ApiError::Network)?;
        let r = http.post(u).header("Content-Type", "application/json").body(body.to_string()).send().await.map_err(|e| ApiError::from_reqwest(&e))?;
        let code = r.status().as_u16();
        Ok((code, bytes_at_most(r, MAX_JSON_BYTES).await?))
    }

    /// POST a form without a token (auth endpoints).
    pub async fn post_form(&self, path: &str, form: &[(&str, &str)]) -> Result<(u16, Vec<u8>), ApiError> {
        let base = self.connect().await?;
        let (_, _, http) = self.clients().ok_or(ApiError::Network)?;
        let r = http.post(Self::url(&base, path)).form(form).send().await.map_err(|e| ApiError::from_reqwest(&e))?;
        let code = r.status().as_u16();
        Ok((code, bytes_at_most(r, 1024 * 1024).await?))
    }

    /// Sets the tokens of a session that isn't saved (tests).
    #[cfg(test)]
    pub fn set_tokens(&self, t: Tokens) {
        if let Ok(mut s) = self.state.lock() {
            s.tokens = Some(t);
        }
    }
}

#[cfg(test)]
mod redirect_tests {
    use super::*;

    /// A server on this computer that sends "/old" on to "/new" with `status` and says yes there; and the requests it got.
    fn moved(status: u16) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, seen) = (l.local_addr().unwrap(), Arc::new(Mutex::new(vec![])));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut b = [0u8; 4096];
                let n = c.read(&mut b).unwrap_or(0);
                let line = String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("").replace(" HTTP/1.1", "");
                let head = if line.ends_with("/old") { format!("{status} Moved\r\nLocation: /new") } else { "200 OK".into() };
                log.lock().unwrap().push(line);
                let _ = write!(c, "HTTP/1.1 {head}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        (format!("http://{at}/"), seen)
    }

    /// A session that uses this address, with a token that doesn't run out.
    fn session(base: &str) -> Session {
        let u = url::Url::parse(base).unwrap();
        let tokens = Tokens { access_token: "t".into(), refresh_token: String::new(), expires_at: 0 };
        Session {
            state: Mutex::new(State { server: Server::default(), base: Some((u, http_client(None, false), http_client(None, true))), tokens: Some(tokens) }),
            saved: false,
            refreshing: Default::default(),
        }
    }

    #[tokio::test]
    async fn a_change_that_would_go_on_as_a_get_isnt_done() {
        use reqwest::Method;
        for status in [301, 302, 303] {
            for m in [Method::DELETE, Method::POST, Method::PUT, Method::PATCH] {
                let (base, seen) = moved(status);
                let e = session(&base).send(m.clone(), "old", None).await.unwrap_err();
                assert!(matches!(&e, ApiError::Moved(h) if h == "127.0.0.1"), "{status} {m}: {e:?}");
                // Sent once, and nothing went on.
                assert_eq!(*seen.lock().unwrap(), [format!("{m} /old")]);
            }
            let (base, seen) = moved(status);
            assert!(matches!(session(&base).post_plain(&format!("{base}old"), serde_json::json!({})).await, Err(ApiError::Moved(_))));
            assert!(matches!(session(&base).post_form("old", &[("a", "b")]).await, Err(ApiError::Moved(_))));
            assert_eq!(seen.lock().unwrap().len(), 2);
        }
        // With 307 and 308 the change itself goes on, and what is only read may always go on.
        for (status, m) in [(307, Method::DELETE), (308, Method::POST), (302, Method::GET)] {
            let (base, seen) = moved(status);
            assert!(session(&base).send(m.clone(), "old", None).await.is_ok());
            assert_eq!(*seen.lock().unwrap(), [format!("{m} /old"), format!("{m} /new")]);
        }
    }
}
