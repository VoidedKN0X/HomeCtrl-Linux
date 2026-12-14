// SPDX-License-Identifier: GPL-3.0-only
//! Integration tests against a real Home Assistant (run one locally, never someone's real home):
//!   HOMECTRL_IT_URL=http://127.0.0.1:28123 HOMECTRL_IT_TOKEN=<long-lived token> \
//!   HOMECTRL_IT_USER=<user> HOMECTRL_IT_PASSWORD=<password> cargo test -- --nocapture it_
//! Skipped when HOMECTRL_IT_URL isn't set. Uses no keyring and no saved settings.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::api::{self, Session, ha};
use crate::data::servers::{Server, Tokens};
use crate::live;

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn session(url: &str, token: &str) -> Arc<Session> {
    let s = Server { id: "it".into(), internal_url: url.into(), auth: "token".into(), ..Default::default() };
    Arc::new(Session::new(s, Some(Tokens { access_token: token.into(), refresh_token: String::new(), expires_at: 0 }), false))
}

/// Runs the GTK main context until `f` is true (or `secs` pass).
fn pump_until(secs: u64, f: impl Fn() -> bool) -> bool {
    let ctx = gtk::glib::MainContext::default();
    let end = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < end {
        while ctx.iteration(false) {}
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn block<T: Send + 'static>(fut: impl std::future::Future<Output = T> + Send + 'static) -> T {
    crate::rt::rt().block_on(fut)
}

/// Runs a future that must stay on the main thread (live connection calls).
fn local<T: 'static>(fut: impl std::future::Future<Output = T> + 'static) -> T {
    let ctx = gtk::glib::MainContext::default();
    let (tx, rx) = std::sync::mpsc::channel();
    ctx.spawn_local(async move {
        let _ = tx.send(fut.await);
    });
    loop {
        while ctx.iteration(false) {}
        if let Ok(v) = rx.try_recv() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn it_home_assistant() {
    let (Some(url), Some(token)) = (env("HOMECTRL_IT_URL"), env("HOMECTRL_IT_TOKEN")) else {
        eprintln!("skipped: HOMECTRL_IT_URL not set");
        return;
    };
    let _ = crate::rt::rt();
    let s = session(&url, &token);

    // REST: finding the server, its settings.
    let s2 = s.clone();
    let base = block(async move { s2.connect().await }).expect("reach");
    assert!(base.as_str().starts_with(&url));
    let s2 = s.clone();
    let cfg = block(async move { ha::config(&s2).await }).expect("config");
    eprintln!("config: {} {}", cfg["location_name"], cfg["version"]);

    // Wrong token: refused.
    let bad = session(&url, "not-a-token");
    let r = block(async move { ha::config(&bad).await });
    assert!(matches!(r, Err(api::ApiError::Unauthorized)), "{r:?}");

    // The live connection: states, registries, notifications.
    let c = live::connect_unsaved("it", s.clone());
    assert!(pump_until(30, || c.loaded() && !c.registry.borrow().is_empty()), "states and registry loaded");
    let n = c.entities.borrow().len();
    eprintln!("entities: {n}, areas: {}, devices: {}, registry: {}", c.areas.borrow().len(), c.devices.borrow().len(), c.registry.borrow().len());
    assert!(n > 20);
    let light = "light.bed_light";
    assert!(c.entity(light).is_some());
    assert!(!c.name(light).is_empty());

    // A service call and the change coming back through subscribe_entities.
    let c2 = c.clone();
    local(async move { c2.service("light", "turn_on", Some(light), json!({"brightness_pct": 40})).await }).expect("turn_on");
    assert!(pump_until(10, || c.entity(light).and_then(|e| e.attr_f64("brightness")).is_some_and(|b| (b - 102.0).abs() <= 1.0)), "brightness 40 %");
    let c2 = c.clone();
    local(async move { c2.service("light", "turn_off", Some(light), json!({})).await }).expect("turn_off");
    assert!(pump_until(10, || c.entity(light).is_some_and(|e| e.state == "off")), "off");
    assert_eq!(crate::model::state_text(&c.entity(light).unwrap()), "Off");

    // Persistent notifications.
    let c2 = c.clone();
    local(async move { c2.service("persistent_notification", "create", None, json!({"title": "IT", "message": "Hello", "notification_id": "homectrl_it"})).await }).expect("create");
    assert!(pump_until(10, || c.notifications.borrow().contains_key("homectrl_it")), "notification arrives");
    let c2 = c.clone();
    local(async move { c2.service("persistent_notification", "dismiss", None, json!({"notification_id": "homectrl_it"})).await }).expect("dismiss");
    assert!(pump_until(10, || !c.notifications.borrow().contains_key("homectrl_it")), "notification goes");

    // Weather forecast (a service with a response).
    let wid = c.entities.borrow().keys().find(|k| k.starts_with("weather.")).cloned().expect("a weather entity");
    let c2 = c.clone();
    let w2 = wid.clone();
    let fc = local(async move { c2.service_response("weather", "get_forecasts", &w2, json!({"type": "daily"})).await }).expect("forecast");
    assert!(fc[&wid]["forecast"].as_array().is_some_and(|a| !a.is_empty()), "{fc}");

    // History and logbook.
    let now = api::now_secs();
    let s2 = s.clone();
    let h = block(async move { ha::history(&s2, light, now - 3600, now + 60).await }).expect("history");
    eprintln!("history points: {}", h.len());
    assert!(!h.is_empty());
    let s2 = s.clone();
    let lb = block(async move { ha::logbook(&s2, now - 3600, now + 60, None).await }).expect("logbook");
    eprintln!("logbook entries: {}", lb.len());
    assert!(!lb.is_empty());

    // Cameras: a picture and the MJPEG stream.
    if let Some(cam) = c.entities.borrow().keys().find(|k| k.starts_with("camera.")).cloned() {
        let (s2, cam2) = (s.clone(), cam.clone());
        let img = block(async move { ha::camera_image(&s2, &cam2).await }).expect("camera image");
        assert!(img.len() > 100);
        let (s2, cam2) = (s.clone(), cam.clone());
        let frame = block(async move {
            use futures_util::StreamExt;
            let st = ha::camera_stream(&s2, &cam2).await?;
            futures_util::pin_mut!(st);
            Ok::<_, api::ApiError>(tokio::time::timeout(Duration::from_secs(15), st.next()).await.ok().flatten())
        })
        .expect("stream");
        let frame = frame.expect("a frame");
        assert_eq!(&frame[..2], &[0xFF, 0xD8]);
        eprintln!("camera {cam}: picture {} bytes, stream frame {} bytes", img.len(), frame.len());
    }

    // Assist.
    let s2 = s.clone();
    let (speech, conv) = block(async move { ha::converse(&s2, "turn on the bed light", None, None, "en").await }).expect("converse");
    eprintln!("assist: {speech:?} ({conv:?})");
    assert!(pump_until(10, || c.entity(light).is_some_and(|e| e.state == "on")), "Assist turned it on");

    // The mobile app: registration, sensors through the webhook, a push through the socket.
    let s2 = s.clone();
    let reg = block(async move { ha::register(&s2, "homectrl-it-device", "HomeCtrl IT").await }).expect("register");
    let b = crate::sensors::Battery { present: true, percent: 73.0, state: 2, temperature: 0.0 };
    for (k, d) in crate::sensors::definitions(&b) {
        let mut data = d.clone();
        data["unique_id"] = json!(format!("it_{k}"));
        let (s2, r2) = (s.clone(), reg.clone());
        block(async move { ha::webhook(&s2, &r2, "register_sensor", data).await }).expect("register_sensor");
    }
    let states = crate::sensors::states(&b, |k| format!("it_{k}"));
    let (s2, r2) = (s.clone(), reg.clone());
    let res = block(async move { ha::webhook(&s2, &r2, "update_sensor_states", states).await }).expect("update");
    eprintln!("sensor update: {res}");
    assert!(pump_until(10, || c.entities.borrow().values().any(|e| e.id.starts_with("sensor.") && e.id.contains("battery_level") && e.state == "73")), "battery sensor shows 73");
    let got: std::rc::Rc<std::cell::RefCell<Option<Value>>> = Default::default();
    let g2 = got.clone();
    c.subscribe(json!({"type": "mobile_app/push_notification_channel", "webhook_id": reg.webhook_id, "support_confirm": true}), move |ev| {
        g2.replace(Some(ev.clone()));
    });
    pump_until(2, || false);
    let service = crate::sensors::notify_service("HomeCtrl IT");
    let c2 = c.clone();
    let name = service.trim_start_matches("notify.").to_string();
    local(async move { c2.service("notify", &name, None, json!({"title": "IT", "message": "Pushed", "data": {"tag": "t1", "actions": [{"action": "OK", "title": "Okay"}]}})).await }).expect("notify");
    assert!(pump_until(10, || got.borrow().is_some()), "push arrives");
    let ev = got.borrow().clone().unwrap();
    eprintln!("push: {ev}");
    assert_eq!(ev["message"], "Pushed");
    let (s2, r2) = (s.clone(), reg.clone());
    block(async move { ha::webhook(&s2, &r2, "fire_event", json!({"event_type": "mobile_app_notification_action", "event_data": {"action": "OK"}})).await }).expect("fire_event");

    // Signing in through the "browser": the login flow Home Assistant's page runs, then the redirect.
    if let (Some(user), Some(pass)) = (env("HOMECTRL_IT_USER"), env("HOMECTRL_IT_PASSWORD")) {
        let b2 = base.clone();
        let (flow, auth_url) = block(async move { api::oauth::start(&b2).await }).expect("listener");
        let au = url::Url::parse(&auth_url).unwrap();
        let q: std::collections::HashMap<String, String> = au.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        let (cid, redirect, state) = (q["client_id"].clone(), q["redirect_uri"].clone(), q["state"].clone());
        let waiter = crate::rt::rt().spawn(flow.wait("ok".into(), "ok".into(), "failed".into()));
        let (b2, cid2) = (base.clone(), cid.clone());
        let code = block(async move {
            let http = reqwest::Client::new();
            let f: Value = http.post(b2.join("auth/login_flow").unwrap()).json(&json!({"client_id": cid2, "handler": ["homeassistant", null], "redirect_uri": redirect})).send().await.unwrap().json().await.unwrap();
            let id = f["flow_id"].as_str().unwrap().to_string();
            let r: Value = http.post(b2.join(&format!("auth/login_flow/{id}")).unwrap()).json(&json!({"username": user, "password": pass, "client_id": cid2})).send().await.unwrap().json().await.unwrap();
            let code = r["result"].as_str().expect("login result").to_string();
            // The browser follows the redirect to our listener.
            let back = format!("{redirect}?code={code}&state={state}");
            let page = http.get(&back).send().await.unwrap().text().await.unwrap();
            assert!(page.contains("ok"));
            code
        });
        let got = block(async move { waiter.await.unwrap() }).expect("code from the redirect");
        assert_eq!(got, code);
        let mut srv = s.server();
        srv.auth = "oauth".into();
        srv.client_id = cid.clone();
        let fresh = Arc::new(Session::new(srv, None, false));
        let (f2, cid2) = (fresh.clone(), cid.clone());
        let tk = block(async move {
            f2.connect().await?;
            ha::exchange_code(&f2, &code, &cid2).await
        })
        .expect("tokens");
        assert!(!tk.refresh_token.is_empty());
        // Expired: refreshed on the next request.
        fresh.set_tokens(Tokens { expires_at: 1, ..tk.clone() });
        let f2 = fresh.clone();
        let cfg2 = block(async move { ha::config(&f2).await }).expect("config after refresh");
        assert_eq!(cfg2["location_name"], cfg["location_name"]);
        let (f2, rt2) = (fresh.clone(), tk.refresh_token.clone());
        block(async move { ha::revoke(&f2, &rt2).await });
        // Revoked: refreshing fails with SignedOut.
        fresh.set_tokens(Tokens { expires_at: 1, ..tk });
        let f2 = fresh.clone();
        let r = block(async move { f2.refresh().await });
        assert!(matches!(r, Err(api::ApiError::SignedOut)), "{r:?}");
        eprintln!("oauth: ok");
    }
    live::forget("it");
}

/// A server with a self-signed certificate: refused until its fingerprint is pinned, then the
/// REST and WebSocket connections work; another certificate on the same address is refused.
///   HOMECTRL_IT_TLS_URL=https://127.0.0.1:<port> HOMECTRL_IT_TOKEN=<token> cargo test it_tls
#[test]
fn it_tls_pinning() {
    let (Some(url), Some(token)) = (env("HOMECTRL_IT_TLS_URL"), env("HOMECTRL_IT_TOKEN")) else {
        eprintln!("skipped: HOMECTRL_IT_TLS_URL not set");
        return;
    };
    let _ = crate::rt::rt();
    let s = session(&url, &token);
    let r = block({
        let s = s.clone();
        async move { s.connect().await }
    });
    assert!(matches!(r, Err(api::ApiError::UntrustedCertificate)), "{r:?}");
    let u2 = url.clone();
    let info = std::thread::spawn(move || api::tls::fetch_cert(&u2)).join().unwrap().expect("certificate");
    eprintln!("certificate: {} {}", info.subject, api::tls::pretty(&info.sha256));
    let mut srv = s.server();
    srv.pins.insert(api::pin_key(&url::Url::parse(&url).unwrap()), info.sha256.clone());
    let pinned = Arc::new(Session::new(srv.clone(), Some(Tokens { access_token: token.clone(), refresh_token: String::new(), expires_at: 0 }), false));
    let p2 = pinned.clone();
    let cfg = block(async move { ha::config(&p2).await }).expect("config over the pinned certificate");
    assert!(cfg["version"].is_string());
    let c = live::connect_unsaved("tls", pinned.clone());
    assert!(pump_until(20, || c.loaded()), "WebSocket over the pinned certificate");
    live::forget("tls");
    // Another fingerprint: refused as changed.
    srv.pins.insert(api::pin_key(&url::Url::parse(&url).unwrap()), "00".repeat(32));
    let wrong = Arc::new(Session::new(srv, Some(Tokens { access_token: token, refresh_token: String::new(), expires_at: 0 }), false));
    let r = block(async move { wrong.connect().await });
    assert!(matches!(r, Err(api::ApiError::PinMismatch)), "{r:?}");
}
