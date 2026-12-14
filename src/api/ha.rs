// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's REST API: history, logbook, camera pictures and streams, Assist, the mobile app
//! registration and its webhook, signing in and out.

use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};

use super::{ApiError, Session};
use crate::data::servers::{Registration, Tokens};

/// Unix seconds → "2026-01-02T03:04:05+00:00".
pub fn iso(unix: i64) -> String {
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    // Civil from days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// An ISO 8601 time from Home Assistant → Unix seconds (with fractions).
pub fn parse_time(s: &str) -> Option<f64> {
    let d = gtk::glib::DateTime::from_iso8601(s, Some(&gtk::glib::TimeZone::utc())).ok()?;
    Some(d.to_unix() as f64 + d.microsecond() as f64 / 1e6)
}

/// One state of an entity's history: (time, state).
pub type Point = (f64, String);

/// The history of `entity_id` between `start` and `end` (Unix seconds).
pub async fn history(s: &Session, entity_id: &str, start: i64, end: i64) -> Result<Vec<Point>, ApiError> {
    let path = format!(
        "api/history/period/{}?filter_entity_id={}&end_time={}&minimal_response&no_attributes",
        enc(&iso(start)),
        enc(entity_id),
        enc(&iso(end))
    );
    let v = s.get_json(&path).await?;
    let mut out = vec![];
    if let Some(list) = v.as_array().and_then(|a| a.first()).and_then(|l| l.as_array()) {
        for e in list {
            let t = e["last_changed"].as_str().or_else(|| e["last_updated"].as_str()).and_then(parse_time);
            if let (Some(t), Some(st)) = (t, e["state"].as_str()) {
                out.push((t, st.to_string()));
            }
        }
    }
    Ok(out)
}

/// Logbook entries between `start` and `end`, newest first; only `entity_id`'s when given.
pub async fn logbook(s: &Session, start: i64, end: i64, entity_id: Option<&str>) -> Result<Vec<Value>, ApiError> {
    let mut path = format!("api/logbook/{}?end_time={}", enc(&iso(start)), enc(&iso(end)));
    if let Some(e) = entity_id {
        path.push_str(&format!("&entity={}", enc(e)));
    }
    let v = s.get_json(&path).await?;
    let mut list = v.as_array().cloned().unwrap_or_default();
    list.reverse();
    Ok(list)
}

pub fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// A still picture from a camera.
pub async fn camera_image(s: &Session, entity_id: &str) -> Result<Vec<u8>, ApiError> {
    s.get_bytes(&format!("api/camera_proxy/{entity_id}")).await
}

/// A picture on the server (entity_picture, media artwork), by its path.
pub async fn picture(s: &Session, path: &str) -> Result<Vec<u8>, ApiError> {
    if path.starts_with("http://") || path.starts_with("https://") {
        // Pictures on other servers are never fetched with the token.
        return Err(ApiError::RedirectRefused(url::Url::parse(path).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default()));
    }
    s.get_bytes(path).await
}

/// A picture on another site (a dashboard's image): fetched without the sign-in.
pub async fn public_picture(u: &str) -> Result<Vec<u8>, ApiError> {
    let r = super::http_client(None, Some(20)).get(u).send().await.map_err(|e| ApiError::from_reqwest(&e))?;
    if !r.status().is_success() {
        return Err(ApiError::Status(r.status().as_u16(), None));
    }
    super::bytes_at_most(r, super::MAX_IMAGE_BYTES).await
}

/// The camera's MJPEG stream through Home Assistant, as JPEG frames.
pub async fn camera_stream(s: &Session, entity_id: &str) -> Result<impl Stream<Item = Vec<u8>> + Send + 'static, ApiError> {
    let r = s.stream(&format!("api/camera_proxy_stream/{entity_id}")).await?;
    let bytes = r.bytes_stream();
    Ok(futures_util::stream::unfold((bytes, Vec::<u8>::new()), |(mut bytes, mut buf)| async move {
        loop {
            // A JPEG runs from FF D8 to FF D9; the multipart headers around it are skipped.
            if let Some(start) = find(&buf, &[0xFF, 0xD8]) {
                if let Some(end) = find(&buf[start + 2..], &[0xFF, 0xD9]) {
                    let end = start + 2 + end + 2;
                    let frame = buf[start..end].to_vec();
                    buf.drain(..end);
                    return Some((frame, (bytes, buf)));
                }
                if start > 0 {
                    buf.drain(..start);
                }
            } else if buf.len() > 2 {
                let keep = buf.len() - 1;
                buf.drain(..keep);
            }
            if buf.len() > super::MAX_IMAGE_BYTES {
                return None;
            }
            match bytes.next().await {
                Some(Ok(c)) => buf.extend_from_slice(&c),
                _ => return None,
            }
        }
    }))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Assist: one sentence to Home Assistant's conversation agent. Returns (answer, conversation id).
pub async fn converse(s: &Session, text: &str, conversation_id: Option<String>, agent_id: Option<String>, language: &str) -> Result<(String, Option<String>), ApiError> {
    let mut body = json!({ "text": text, "language": language });
    if let Some(c) = conversation_id {
        body["conversation_id"] = json!(c);
    }
    if let Some(a) = agent_id.filter(|a| !a.is_empty()) {
        body["agent_id"] = json!(a);
    }
    let v = s.post_json("api/conversation/process", body).await?;
    let speech = v["response"]["speech"]["plain"]["speech"].as_str().unwrap_or("").to_string();
    let conv = v["conversation_id"].as_str().map(str::to_owned);
    Ok((speech, conv))
}

/// Registers this phone as a mobile app device (notify target and sensors).
pub async fn register(s: &Session, device_id: &str, device_name: &str) -> Result<Registration, ApiError> {
    let body = json!({
        "device_id": device_id,
        "app_id": crate::app_id(),
        "app_name": "HomeCtrl",
        "app_version": env!("CARGO_PKG_VERSION"),
        "device_name": device_name,
        "manufacturer": crate::sensors::manufacturer(),
        "model": crate::sensors::model(),
        "os_name": "Linux",
        "os_version": crate::sensors::os_version(),
        "supports_encryption": false,
        "app_data": { "push_websocket_channel": true },
    });
    let v = s.post_json("api/mobile_app/registrations", body).await?;
    let webhook = v["webhook_id"].as_str().unwrap_or("").to_string();
    if webhook.is_empty() {
        return Err(ApiError::NotHomeAssistant);
    }
    Ok(Registration {
        webhook_id: webhook,
        secret: v["secret"].as_str().unwrap_or("").to_string(),
        cloudhook_url: v["cloudhook_url"].as_str().unwrap_or("").to_string(),
        remote_ui_url: v["remote_ui_url"].as_str().unwrap_or("").to_string(),
        device_id: device_id.to_string(),
        sensors: vec![],
    })
}

/// Sends one mobile app webhook message ({"type": …, "data": …}). The cloudhook first when there is
/// one, else the server's own webhook address. 410 means the device was removed in Home Assistant.
pub async fn webhook(s: &Session, reg: &Registration, kind: &str, data: Value) -> Result<Value, ApiError> {
    let body = json!({ "type": kind, "data": data });
    let base = s.connect().await?;
    let local = base.join(&format!("api/webhook/{}", reg.webhook_id)).map(|u| u.to_string()).unwrap_or_default();
    let mut targets = vec![local];
    if !reg.cloudhook_url.is_empty() {
        targets.push(reg.cloudhook_url.clone());
    }
    let mut last = ApiError::Network;
    for u in targets {
        match s.post_plain(&u, body.clone()).await {
            Ok((410, _)) => return Err(ApiError::Status(410, None)),
            Ok((c, b)) if (200..300).contains(&c) => return Ok(serde_json::from_slice(&b).unwrap_or(Value::Null)),
            Ok((c, _)) => last = ApiError::Status(c, None),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Exchanges the code from the browser sign-in for tokens.
pub async fn exchange_code(s: &Session, code: &str, client_id: &str) -> Result<Tokens, ApiError> {
    let (c, b) = s.post_form("auth/token", &[("grant_type", "authorization_code"), ("code", code), ("client_id", client_id)]).await?;
    if c != 200 {
        return Err(ApiError::Status(c, serde_json::from_slice::<Value>(&b).ok().and_then(|v| v["error_description"].as_str().or(v["error"].as_str()).map(str::to_owned))));
    }
    let v: Value = serde_json::from_slice(&b).map_err(|_| ApiError::NotHomeAssistant)?;
    let t = Tokens {
        access_token: v["access_token"].as_str().unwrap_or("").to_string(),
        refresh_token: v["refresh_token"].as_str().unwrap_or("").to_string(),
        expires_at: super::now_secs() + v["expires_in"].as_i64().unwrap_or(1800),
    };
    if t.access_token.is_empty() {
        return Err(ApiError::NotHomeAssistant);
    }
    Ok(t)
}

/// Signs out: the refresh token is revoked on the server (best effort).
pub async fn revoke(s: &Session, refresh_token: &str) {
    if refresh_token.is_empty() {
        return;
    }
    let _ = s.post_form("auth/revoke", &[("token", refresh_token)]).await;
}

/// Checks the token and reads the server's settings (location name, version, units).
pub async fn config(s: &Session) -> Result<Value, ApiError> {
    s.get_json("api/config").await
}
