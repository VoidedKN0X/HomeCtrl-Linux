// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's REST API, as far as HomeCtrl itself uses it: the mobile app registration and
//! its webhook, signing in and out, the server's configuration.

use serde_json::{Value, json};

use super::{ApiError, Session};
use crate::data::servers::{Registration, Tokens};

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

/// Signs out: the refresh token is revoked on the server. False when the server couldn't be told.
pub async fn revoke(s: &Session, refresh_token: &str) -> bool {
    refresh_token.is_empty() || matches!(s.post_form("auth/revoke", &[("token", refresh_token)]).await, Ok((200, _)))
}

/// Checks the token and reads the server's settings (location name, version, units).
pub async fn config(s: &Session) -> Result<Value, ApiError> {
    s.get_json("api/config").await
}
