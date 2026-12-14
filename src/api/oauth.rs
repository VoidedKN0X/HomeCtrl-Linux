// SPDX-License-Identifier: GPL-3.0-only
//! Signing in through the browser (Home Assistant's /auth/authorize, IndieAuth style). HomeCtrl
//! listens on 127.0.0.1 for the moment the browser comes back with the code; Home Assistant accepts
//! a loopback client id whose redirect address is on the same host and port, so no website of our
//! own and no internet connection are needed.

use rand::RngCore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A loopback port tried first, so the client id stays the same between sign-ins.
const PREFERRED_PORT: u16 = 47803;

pub struct Flow {
    listener: tokio::net::TcpListener,
    pub client_id: String,
    pub redirect_uri: String,
    state: String,
}

/// Opens the listener. Returns the flow and the address to open in the browser.
pub async fn start(base: &url::Url) -> std::io::Result<(Flow, String)> {
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", PREFERRED_PORT)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    let port = listener.local_addr()?.port();
    let client_id = format!("http://127.0.0.1:{port}/");
    let redirect_uri = format!("http://127.0.0.1:{port}/auth-callback");
    let mut st = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut st);
    let state = hex::encode(st);
    let mut u = base.join("auth/authorize").expect("url");
    u.query_pairs_mut().append_pair("response_type", "code").append_pair("client_id", &client_id).append_pair("redirect_uri", &redirect_uri).append_pair("state", &state);
    Ok((Flow { listener, client_id, redirect_uri, state }, u.to_string()))
}

fn page(title: &str, body: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let html = format!(
        "<!doctype html><html><head><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>HomeCtrl</title><style>body{{font-family:sans-serif;background:#0F110C;color:#EBEDE8;display:flex;min-height:90vh;align-items:center;justify-content:center;text-align:center;padding:24px}}h1{{font-size:28px}}p{{color:#B9BFB0}}b{{color:#A3E635}}</style></head><body><div><p><b>HomeCtrl</b></p><h1>{}</h1><p>{}</p></div></body></html>",
        esc(title),
        esc(body)
    );
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{html}", html.len())
}

impl Flow {
    /// Waits (up to 10 minutes) for the browser to come back. Returns the code.
    pub async fn wait(self, done_title: String, done_body: String, failed: String) -> Result<String, String> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(600);
        loop {
            let accepted = tokio::time::timeout_at(deadline, self.listener.accept()).await;
            let Ok(Ok((mut sock, peer))) = accepted else { return Err(failed) };
            if !peer.ip().is_loopback() {
                continue;
            }
            let mut buf = vec![0u8; 8192];
            let n = match tokio::time::timeout(std::time::Duration::from_secs(10), sock.read(&mut buf)).await {
                Ok(Ok(n)) => n,
                _ => continue,
            };
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{target}")) else { continue };
            if u.path() != "/auth-callback" {
                // The client id itself: a small page naming the app.
                let _ = sock.write_all(page("HomeCtrl", "Home Assistant for Linux phones").as_bytes()).await;
                continue;
            }
            let q: std::collections::HashMap<String, String> = u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            if q.get("state") != Some(&self.state) {
                let _ = sock.write_all(page(&failed, "").as_bytes()).await;
                continue;
            }
            match q.get("code") {
                Some(code) if !code.is_empty() => {
                    let _ = sock.write_all(page(&done_title, &done_body).as_bytes()).await;
                    let _ = sock.shutdown().await;
                    return Ok(code.clone());
                }
                _ => {
                    let _ = sock.write_all(page(&failed, "").as_bytes()).await;
                    return Err(failed);
                }
            }
        }
    }
}
