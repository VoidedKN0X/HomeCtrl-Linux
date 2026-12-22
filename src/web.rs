// SPDX-License-Identifier: GPL-3.0-only
//! The rules of the web view that shows Home Assistant's own pages. Pure logic: which addresses
//! belong to the server (only those may fill the window, talk to HomeCtrl or get the sign-in), what
//! happens to every other address, and the messages HomeCtrl and Home Assistant's pages exchange
//! (its "external auth" and "external bus").

use serde_json::{Value, json};

use crate::data::servers::Server;

/// The sign-in's client id and return address, as in every HomeCtrl so far (a loopback address
/// nothing listens on: the web view never loads it, HomeCtrl takes the code from it).
pub const CLIENT_ID: &str = "http://127.0.0.1:47803/";
pub const CALLBACK: &str = "http://127.0.0.1:47803/auth-callback";

/// "scheme://host:port" with the port always written; None for anything that isn't http(s).
pub fn origin(u: &str) -> Option<String> {
    let p = url::Url::parse(u.trim()).ok()?;
    if !matches!(p.scheme(), "http" | "https") {
        return None;
    }
    // A user-info part ("https://server@evil.example") never names the server.
    if !p.username().is_empty() || p.password().is_some() {
        return None;
    }
    let host = p.host_str()?.to_lowercase();
    let port = p.port_or_known_default()?;
    Some(format!("{}://{}:{}", p.scheme(), host, port))
}

/// The origins that are this server: its local and its remote address.
pub fn origins(s: &Server) -> Vec<String> {
    let mut v: Vec<String> = s.urls().iter().filter_map(|u| origin(u)).collect();
    v.dedup();
    v
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Main {
    /// The server itself: shown.
    Server,
    /// The sign-in coming back with its code: taken, never loaded.
    Callback,
    /// Another website, or another app's kind of link (mailto:, tel:): handed to the phone.
    Outside,
    /// Never followed: files, scripts, anything else.
    Blocked,
}

/// What a navigation of the whole page to `u` does.
pub fn main(u: &str, server: &[String]) -> Main {
    let t = u.trim();
    if t == CALLBACK || t.starts_with(&format!("{CALLBACK}?")) {
        return Main::Callback;
    }
    if let Some(o) = origin(t) {
        return if server.contains(&o) { Main::Server } else { Main::Outside };
    }
    match t.split(':').next().unwrap_or("").to_lowercase().as_str() {
        "mailto" | "tel" | "sms" | "geo" => Main::Outside,
        "about" if t == "about:blank" => Main::Server,
        _ => Main::Blocked,
    }
}

/// WebKit's features that fetch pages ahead of time; HomeCtrl turns them off.
pub const AHEAD_OF_TIME_FEATURES: [&str; 3] = ["SpeculationRulesPrefetch", "LinkPrefetch", "LinkPrerender"];

/// The same page: the part after "#" never reaches the server.
pub fn same_document(a: &str, b: &str) -> bool {
    let cut = |u: &str| u.split('#').next().unwrap_or("").to_string();
    !a.is_empty() && cut(a) == cut(b)
}

/// Whether an answer with HTTP `status` to a request for `request` means the page itself failed,
/// so HomeCtrl's own page takes its place. Only when the web view is loading exactly that page
/// (`loading`): an error answer to anything else (a picture, a script, a frame, or a page the web
/// view asks for ahead of time because the server, or a service in front of it such as
/// Cloudflare's Speed Brain, told it to) never takes the page on screen away.
/// A server error (5xx) always counts; "not allowed" and "not found" (4xx) only while HomeCtrl
/// is still starting the page (`ready` false), so a missing file behind a link inside Home
/// Assistant shows Home Assistant's own answer.
pub fn page_failed(status: u32, request: &str, loading: &str, ready: bool) -> bool {
    same_document(request, loading) && (status >= 500 || (!ready && status >= 400))
}

/// The address the sign-in page opens at.
pub fn authorize_url(base: &str, state: &str) -> String {
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    format!("{}/auth/authorize?response_type=code&client_id={}&redirect_uri={}&state={}", base.trim_end_matches('/'), enc(CLIENT_ID), enc(CALLBACK), enc(state))
}

/// The code of a sign-in that came back to `u`, when its state is ours.
pub fn callback_code(u: &str, state: &str) -> Option<String> {
    if main(u, &[]) != Main::Callback || state.is_empty() {
        return None;
    }
    let p = url::Url::parse(u.trim()).ok()?;
    let get = |k: &str| p.query_pairs().find(|(a, _)| a == k).map(|(_, v)| v.to_string());
    if get("state").as_deref() != Some(state) {
        return None;
    }
    get("code").filter(|c| !c.is_empty())
}

pub const SET_TOKEN: &str = "externalAuthSetToken";
pub const REVOKE_TOKEN: &str = "externalAuthRevokeToken";

#[derive(Debug, PartialEq)]
pub enum Msg {
    /// The page wants an access token (`force`: a fresh one).
    GetAuth { force: bool },
    /// The person signed out in Home Assistant's profile page.
    Revoke,
    /// A message on Home Assistant's "external bus".
    Bus { id: Option<i64>, kind: String, payload: Value },
}

/// Reads what the page posted. Anything unexpected (also a callback name that isn't the usual
/// one) is dropped.
pub fn parse(text: &str) -> Option<Msg> {
    let v: Value = serde_json::from_str(text).ok()?;
    let kind = v.get("type")?.as_str()?;
    let p = v.get("payload");
    match kind {
        "getExternalAuth" => (p?.get("callback")?.as_str()? == SET_TOKEN).then(|| Msg::GetAuth { force: p.and_then(|p| p.get("force")).and_then(Value::as_bool).unwrap_or(false) }),
        "revokeExternalAuth" => (p?.get("callback")?.as_str()? == REVOKE_TOKEN).then_some(Msg::Revoke),
        "externalBus" => {
            let p = p?;
            Some(Msg::Bus { id: p.get("id").and_then(Value::as_i64), kind: p.get("type")?.as_str()?.to_string(), payload: p.get("payload").cloned().unwrap_or(Value::Null) })
        }
        _ => None,
    }
}

/// What HomeCtrl can do, as Home Assistant's pages ask at start.
pub fn config(version: &str) -> Value {
    json!({
        "hasSettingsScreen": true, "hasSidebar": false, "canWriteTag": false, "hasExoPlayer": false,
        "canCommissionMatter": false, "canImportThreadCredentials": false, "hasAssist": false,
        "hasBarCodeScanner": 0, "canSetupImprov": false, "hasEntityAddTo": false, "hasSplashscreen": true,
        "appVersion": version,
    })
}

/// `window.externalBus(…)` with the answer to message `id`.
pub fn result_js(id: i64, result: &Value) -> String {
    format!("window.externalBus&&window.externalBus({});", json!({"id": id, "type": "result", "success": true, "result": result}))
}

/// `window.externalBus(…)` with a command for the page.
pub fn command_js(id: i64, command: &str, payload: Option<Value>) -> String {
    let mut m = json!({"id": id, "type": "command", "command": command});
    if let Some(p) = payload {
        m["payload"] = p;
    }
    format!("window.externalBus&&window.externalBus({m});")
}

/// Hands the page its access token.
pub fn token_js(token: &str, expires_in: i64) -> String {
    format!("window.{SET_TOKEN}&&window.{SET_TOKEN}(true,{});", json!({"access_token": token, "expires_in": expires_in}))
}

pub fn token_failed_js() -> String {
    format!("window.{SET_TOKEN}&&window.{SET_TOKEN}(false);")
}

pub fn revoked_js(ok: bool) -> String {
    format!("window.{REVOKE_TOKEN}&&window.{REVOKE_TOKEN}({ok});")
}

/// The script put into the server's own pages (top frame only) before anything else runs: the
/// object Home Assistant's pages look for. Its messages carry `secret`, which only this page
/// knows, so a frame from another site that a dashboard embeds can't pass for the page.
pub fn bridge_js(secret: &str) -> String {
    format!("(function(){{var s='{secret}';var h=window.webkit&&window.webkit.messageHandlers&&window.webkit.messageHandlers.homectrl;if(!h||window.externalAppV2)return;Object.defineProperty(window,'externalAppV2',{{value:Object.freeze({{postMessage:function(m){{h.postMessage(s+String(m))}}}}),writable:false,configurable:false}});}})();")
}

/// The page's message without the secret, when it carries the right one.
pub fn unwrap<'a>(message: &'a str, secret: &str) -> Option<&'a str> {
    if secret.len() < 16 {
        return None;
    }
    message.strip_prefix(secret)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// A page of Home Assistant ("/config", "/lovelace/0").
    Path(String),
    /// An entity's details dialog.
    MoreInfo(String),
    /// Home Assistant's notifications drawer.
    Notifications,
    /// A screen of HomeCtrl itself: "you", "settings", "add-server", "server/<id>", "app-lock".
    Native(String),
}

fn entity_id(s: &str) -> bool {
    let mut parts = s.split('.');
    let ok = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn safe_path(p: &str) -> bool {
    !p.starts_with("//") && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./~%@:,;=+!*'()&?#-".contains(&b))
}

/// Where a homectrl:// link, a desktop action or a notification opens ("entity/light.kitchen",
/// "dashboard/lovelace/1", "notifications", "settings", …). The links of HomeCtrl 1.0 keep
/// working: their pages are Home Assistant's own now.
pub fn target(link: &str) -> Option<Target> {
    let t = link.trim_matches('/');
    let (head, rest) = t.split_once('/').unwrap_or((t, ""));
    let path = |p: String| safe_path(&p).then_some(Target::Path(p));
    match head {
        "entity" | "quick" | "camera" => entity_id(rest).then(|| Target::MoreInfo(rest.to_string())),
        "logbook" => {
            if rest.is_empty() {
                Some(Target::Path("/logbook".into()))
            } else {
                entity_id(rest).then(|| Target::Path(format!("/logbook?entity_id={rest}")))
            }
        }
        "notifications" => Some(Target::Notifications),
        "dashboard" => path(format!("/{}", if rest.is_empty() || rest.starts_with('#') { "lovelace" } else { rest })),
        "navigate" => path(format!("/{rest}")),
        "history" | "energy" | "todo" | "calendar" | "map" | "config" => Some(Target::Path(format!("/{head}"))),
        "media" => Some(Target::Path("/media-browser".into())),
        "you" | "settings" | "app-lock" => Some(Target::Native(head.to_string())),
        "server" => Some(Target::Native(if rest.is_empty() { "you".into() } else { format!("server/{rest}") })),
        "add-server" | "signin" => Some(Target::Native("add-server".into())),
        "home" | "" => Some(Target::Path("/".into())),
        _ => None,
    }
}

/// Opens an entity's details in Home Assistant's page (the event every card uses).
pub fn more_info_js(id: &str) -> Option<String> {
    entity_id(id).then(|| format!("(function(){{var h=document.querySelector('home-assistant');if(h)h.dispatchEvent(new CustomEvent('hass-more-info',{{detail:{{entityId:'{id}'}},bubbles:true,composed:true}}));}})();"))
}

/// "rgb(3, 169, 244)" / "rgba(…)" as (r, g, b); None for anything else.
pub fn css_colour(v: &str) -> Option<(u8, u8, u8)> {
    let inner = v.trim().strip_prefix("rgba(").or_else(|| v.trim().strip_prefix("rgb("))?;
    let mut n = inner.split(|c: char| c == ',' || c == ' ' || c == ')' || c == '/').filter(|s| !s.is_empty()).map(|s| s.parse::<f32>().ok());
    let mut next = || n.next().flatten().map(|x| x.clamp(0.0, 255.0) as u8);
    Some((next()?, next()?, next()?))
}

/// Rules for WebKit's content filter: nothing on a page is fetched over plain http from the
/// internet (only from this phone, your own network or names without a dot), as HomeCtrl's own
/// connections. The server's own addresses always load.
pub fn content_rules(server: &[String]) -> String {
    // (WebKit's filter patterns have no "a or b", so every rule is written for http and for ws.)
    let mut rules = vec![];
    for scheme in ["http", "ws"] {
        rules.push(json!({"trigger": {"url-filter": format!("^{scheme}://")}, "action": {"type": "block"}}));
    }
    let mut allow = |rest: String| {
        for scheme in ["http", "ws"] {
            rules.push(json!({"trigger": {"url-filter": format!("^{scheme}://{rest}")}, "action": {"type": "ignore-previous-rules"}}));
        }
    };
    for p in ["localhost[:/]", "127\\.", "10\\.", "192\\.168\\.", "169\\.254\\.", "\\[::1\\]", "\\[f[cd]", "\\[fe[89ab]"] {
        allow(p.to_string());
    }
    for n in 16..=31 {
        allow(format!("172\\.{n}\\."));
    }
    for n in 64..=127 {
        allow(format!("100\\.{n}\\."));
    }
    // Names of your own network: no dot at all, or a local ending.
    allow("[^./:]+[:/]".into());
    for s in ["lan", "local", "home\\.arpa", "internal", "localhost", "ts\\.net"] {
        allow(format!("[^/]*\\.{s}[:/]"));
    }
    for o in server {
        if let Some(rest) = o.strip_prefix("http://") {
            let esc: String = rest.chars().flat_map(|c| if c.is_ascii_alphanumeric() { vec![c] } else { vec!['\\', c] }).collect();
            let no_port = esc.strip_suffix("\\:80").unwrap_or(&esc).to_string();
            allow(format!("{no_port}[:/]"));
        }
    }
    Value::Array(rules).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Vec<String> {
        origins(&Server { internal_url: "http://homeassistant.local:8123".into(), external_url: "https://ha.example.com".into(), ..Default::default() })
    }

    #[test]
    fn origins_of_a_server() {
        assert_eq!(server(), vec!["http://homeassistant.local:8123".to_string(), "https://ha.example.com:443".to_string()]);
        assert_eq!(origin("HTTPS://HA.Example.com/lovelace/0?x=1#y").as_deref(), Some("https://ha.example.com:443"));
        assert_eq!(origin("file:///etc/passwd"), None);
        assert_eq!(origin("https://ha.example.com@evil.example/"), None);
        assert_eq!(origin("javascript:alert(1)"), None);
    }

    #[test]
    fn only_the_server_fills_the_page() {
        let o = server();
        assert_eq!(main("https://ha.example.com/config/dashboard", &o), Main::Server);
        assert_eq!(main("http://homeassistant.local:8123/?external_auth=1", &o), Main::Server);
        // Another port, another scheme or a look-alike name is another website.
        assert_eq!(main("https://ha.example.com:8443/", &o), Main::Outside);
        assert_eq!(main("http://ha.example.com/", &o), Main::Outside);
        assert_eq!(main("https://ha.example.com.evil.example/", &o), Main::Outside);
        assert_eq!(main("https://ha.example.com@evil.example/", &o), Main::Blocked);
        assert_eq!(main("mailto:someone@example.com", &o), Main::Outside);
        for bad in ["file:///home/user/x.html", "javascript:alert(1)", "data:text/html,<b>x</b>", "homectrl://settings", "about:srcdoc", "resource:///x"] {
            assert_eq!(main(bad, &o), Main::Blocked, "{bad}");
        }
        assert_eq!(main("http://127.0.0.1:47803/auth-callback?code=abc&state=s1", &o), Main::Callback);
    }

    #[test]
    fn sign_in_comes_back_with_its_code() {
        assert_eq!(authorize_url("https://ha.example.com/", "s1"), "https://ha.example.com/auth/authorize?response_type=code&client_id=http%3A%2F%2F127.0.0.1%3A47803%2F&redirect_uri=http%3A%2F%2F127.0.0.1%3A47803%2Fauth-callback&state=s1");
        assert_eq!(callback_code("http://127.0.0.1:47803/auth-callback?code=abc&state=s1", "s1").as_deref(), Some("abc"));
        assert_eq!(callback_code("http://127.0.0.1:47803/auth-callback?state=s1&code=a%20b", "s1").as_deref(), Some("a b"));
        assert_eq!(callback_code("http://127.0.0.1:47803/auth-callback?code=abc&state=other", "s1"), None);
        assert_eq!(callback_code("http://127.0.0.1:47803/auth-callback?state=s1", "s1"), None);
        assert_eq!(callback_code("http://127.0.0.1:47804/auth-callback?code=abc&state=s1", "s1"), None);
        assert_eq!(callback_code("http://127.0.0.1:47803/auth-callback?code=abc&state=", ""), None);
    }

    #[test]
    fn messages_from_the_page() {
        assert_eq!(parse(r#"{"type":"getExternalAuth","payload":{"callback":"externalAuthSetToken"}}"#), Some(Msg::GetAuth { force: false }));
        assert_eq!(parse(r#"{"type":"getExternalAuth","payload":{"callback":"externalAuthSetToken","force":true}}"#), Some(Msg::GetAuth { force: true }));
        // Another callback name could run something else in the page: refused.
        assert_eq!(parse(r#"{"type":"getExternalAuth","payload":{"callback":"alert"}}"#), None);
        assert_eq!(parse(r#"{"type":"revokeExternalAuth","payload":{"callback":"x"}}"#), None);
        assert_eq!(parse(r#"{"type":"revokeExternalAuth","payload":{"callback":"externalAuthRevokeToken"}}"#), Some(Msg::Revoke));
        assert_eq!(parse(r#"{"type":"externalBus","payload":{"id":3,"type":"config/get"}}"#), Some(Msg::Bus { id: Some(3), kind: "config/get".into(), payload: Value::Null }));
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"type":"somethingElse"}"#), None);
        // Only the page that got the secret is listened to.
        let secret = "0123456789abcdef0123456789abcdef";
        assert_eq!(unwrap(&format!("{secret}{{}}"), secret), Some("{}"));
        assert_eq!(unwrap("{\"type\":\"revokeExternalAuth\"}", secret), None);
        assert_eq!(unwrap("x", ""), None);
        assert!(bridge_js(secret).contains(secret));
    }

    #[test]
    fn messages_to_the_page() {
        assert_eq!(token_js("a\"b", 1800), r#"window.externalAuthSetToken&&window.externalAuthSetToken(true,{"access_token":"a\"b","expires_in":1800});"#);
        assert!(result_js(3, &config("1.1.0")).contains(r#""hasSettingsScreen":true"#));
        assert_eq!(command_js(7, "notifications/show", None), r#"window.externalBus&&window.externalBus({"command":"notifications/show","id":7,"type":"command"});"#);
    }

    #[test]
    fn where_links_open() {
        assert_eq!(target("entity/light.kitchen"), Some(Target::MoreInfo("light.kitchen".into())));
        // Nothing that isn't an entity id reaches the page's script.
        assert_eq!(target("entity/light.x'});alert(1);//"), None);
        assert_eq!(more_info_js("light.x'"), None);
        assert_eq!(target("dashboard/lovelace/1"), Some(Target::Path("/lovelace/1".into())));
        assert_eq!(target("dashboard"), Some(Target::Path("/lovelace".into())));
        assert_eq!(target("dashboard/#entities"), Some(Target::Path("/lovelace".into())));
        assert_eq!(target("dashboard//evil.example/x"), None);
        assert_eq!(target("dashboard/a\"b"), None);
        assert_eq!(target("energy"), Some(Target::Path("/energy".into())));
        assert_eq!(target("media"), Some(Target::Path("/media-browser".into())));
        assert_eq!(target("notifications/abc"), Some(Target::Notifications));
        assert_eq!(target("settings"), Some(Target::Native("settings".into())));
        assert_eq!(target("server/abc"), Some(Target::Native("server/abc".into())));
        assert_eq!(target("nonsense"), None);
    }

    #[test]
    fn colours_and_filter() {
        assert_eq!(css_colour("rgb(3, 169, 244)"), Some((3, 169, 244)));
        assert_eq!(css_colour("rgba(17, 17, 17, 0.5)"), Some((17, 17, 17)));
        assert_eq!(css_colour("rgb(10 20 30)"), Some((10, 20, 30)));
        assert_eq!(css_colour("color(srgb 0.1 0.2 0.3)"), None);
        let rules = content_rules(&["http://ha.example.com:8123".to_string(), "https://x.example:443".to_string()]);
        let v: Value = serde_json::from_str(&rules).unwrap();
        assert_eq!(v[0]["action"]["type"], "block");
        assert_eq!(v[1]["trigger"]["url-filter"], "^ws://");
        assert!(!rules.contains('|'), "WebKit's filter patterns have no alternation");
        assert!(rules.contains(r"ha\\.example\\.com\\:8123"));
        assert!(!rules.contains("x\\\\.example"));
    }

    #[test]
    fn only_the_page_itself_failing_shows_homectrls_page() {
        let start = "https://ha.example.com/?external_auth=1";
        // What Cloudflare's "Speed Brain" makes a web view do: touching a link to /energy fetches it
        // ahead of time, and Cloudflare answers 503 to that. The page on screen is untouched.
        assert!(!page_failed(503, "https://ha.example.com/energy", "https://ha.example.com/lovelace/0", true));
        assert!(!page_failed(503, "https://ha.example.com/energy", start, false));
        assert!(!page_failed(503, "https://ha.example.com/energy", "", true));
        // The page itself: a proxy in front of a Home Assistant that is down.
        assert!(page_failed(503, start, start, false));
        assert!(page_failed(502, start, start, true));
        assert!(page_failed(502, start, "https://ha.example.com/?external_auth=1#x", true));
        // "Not allowed" or "not found" for the start page; later it is Home Assistant's own answer.
        assert!(page_failed(403, start, start, false));
        assert!(page_failed(404, start, start, false));
        assert!(!page_failed(404, "https://ha.example.com/local/x.pdf", "https://ha.example.com/local/x.pdf", true));
        assert!(!page_failed(200, start, start, false));
        assert!(!same_document("https://ha.example.com/a?x=1", "https://ha.example.com/a"));
    }

    #[test]
    fn only_the_servers_own_addresses_fill_the_page() {
        let o = server();
        for to in ["/energy", "/lovelace/1", "/config/devices/dashboard", "/history?entity_id=light.kitchen", "/profile/general", "/todo"] {
            assert_eq!(main(&format!("https://ha.example.com{to}"), &o), Main::Server, "{to}");
        }
        assert_eq!(main("http://homeassistant.local:8123/energy", &o), Main::Server);
        assert_eq!(main("http://ha.example.com:8123/energy", &o), Main::Outside);
    }
}
