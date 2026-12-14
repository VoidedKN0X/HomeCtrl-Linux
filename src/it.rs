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

/// Dashboards (Lovelace) from a local Home Assistant with HomeCtrl's test dashboards (see
/// README: test-sections, test-masonry, admin-only, a YAML one, the map, the generated default):
/// the list, every configuration, the generated one and its filtering, live updates of a
/// dashboard, templates, to-do lists, statistics, calendars, conditions, a toggle from a card,
/// and every view built into widgets. Run with a throw-away settings folder:
///   XDG_CONFIG_HOME=$(mktemp -d) HOMECTRL_IT_URL=… HOMECTRL_IT_TOKEN=… cargo test it_dashboards
fn fetch_home(c: &std::rc::Rc<live::Conn>) -> Value {
    let c2 = c.clone();
    local(async move { crate::lovelace::fetch_config(&c2, "home").await }).expect("home")
}

#[test]
fn it_dashboards() {
    use crate::lovelace;
    use crate::ui::lovelace::{Ctx, cards, cond};
    let (Some(url), Some(token)) = (env("HOMECTRL_IT_URL"), env("HOMECTRL_IT_TOKEN")) else {
        eprintln!("skipped: HOMECTRL_IT_URL not set");
        return;
    };
    assert!(std::env::var("XDG_CONFIG_HOME").is_ok_and(|d| d.starts_with("/tmp")), "run with XDG_CONFIG_HOME in /tmp");
    let _ = crate::rt::rt();
    let s = session(&url, &token);
    let c = live::connect_unsaved("itd", s.clone());
    live::set_active_for_test(Some("itd"));
    assert!(pump_until(30, || c.loaded() && !c.registry.borrow().is_empty() && !c.user.borrow().is_null()), "loaded");
    assert!(c.is_admin());

    // The list, in the sidebar's order (the test user put "test-sections" first and hid
    // "single-view"); Home Assistant's Overview ("home", since 2025.12) opens first.
    let c2 = c.clone();
    let list = local(async move { lovelace::refresh_list(&c2).await }).expect("list");
    let keys: Vec<&str> = list.iter().map(|d| d.key.as_str()).collect();
    eprintln!("dashboards: {keys:?}");
    for k in ["home", "test-sections", "test-masonry", "yaml-test", "map", "admin-only"] {
        assert!(keys.contains(&k), "{k}");
    }
    assert_eq!(lovelace::default_key("itd"), "home");
    assert_eq!(list.iter().find(|d| d.key == "home").map(|d| d.title.as_str()), Some("Overview"));
    // The drawer: sidebar order and hidden pages from the user's settings.
    let side: Vec<String> = lovelace::sidebar("itd").into_iter().map(|p| p.url_path).collect();
    eprintln!("sidebar: {side:?}");
    if side.iter().any(|p| p == "test-sections") {
        let pos = |u: &str| side.iter().position(|p| p == u);
        if lovelace::sidebar("itd").len() > 3 && pos("test-sections").is_some() && pos("home").is_some() {
            // An order saved in Home Assistant is kept.
            let saved = local({
                let c2 = c.clone();
                async move { c2.call(serde_json::json!({"type": "frontend/get_user_data", "key": "sidebar"})).await }
            })
            .unwrap_or_default();
            if let Some(order) = saved["value"]["panelOrder"].as_array() {
                let first = order.first().and_then(|v| v.as_str()).unwrap_or("");
                assert_eq!(side.first().map(String::as_str), Some(first));
            }
            for h in saved["value"]["hiddenPanels"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
                assert!(!side.iter().any(|p| p == h), "hidden {h}");
            }
        }
    }
    // Home Assistant's Overview, generated like its frontend does.
    let home_cfg = fetch_home(&c);
    let home = crate::home_strategy::generate(&c, &home_cfg["strategy"]);
    let ht = home.to_string();
    assert!(ht.contains("\"Summaries\""), "{ht}");
    assert!(ht.contains("\"home-summary\""));
    assert!(ht.contains("areas-living_room") || c.areas.borrow().is_empty());
    assert_eq!(home["views"][0]["path"], "overview");

    // Configurations: generated default, YAML, map strategy, storage.
    let fetch = |k: &str| {
        let (c2, k) = (c.clone(), k.to_string());
        local(async move { lovelace::fetch_config(&c2, &k).await }).expect("config")
    };
    let def = fetch("");
    assert_eq!(lovelace::strategy(&def), Some("original-states"));
    let yaml = fetch("yaml-test");
    assert_eq!(yaml["views"][0]["cards"][0]["type"], "entities");
    assert_eq!(lovelace::strategy(&fetch("map")), Some("map"));
    let sections = fetch("test-sections");
    assert_eq!(sections["views"].as_array().map(|v| v.len()), Some(4));
    let masonry = fetch("test-masonry");
    // Kept for showing offline.
    assert_eq!(lovelace::config("itd", "test-sections").as_ref(), Some(&sections));
    assert!(std::path::Path::new(&std::env::var("XDG_CONFIG_HOME").unwrap()).join(crate::data::prefs::folder()).join("dashboards/itd.json").exists());

    // The generated dashboard: by area, then by device; hidden entities left out.
    let generated = lovelace::generated(&c);
    let text = generated.to_string();
    assert!(text.contains("\"heading\":\"Living Room\""), "{text}");
    assert!(!text.contains("light.entrance_color_white_lights"), "hidden entity shown");
    assert!(!text.contains("\"zone.home\""));
    let sec_count = generated["views"][0]["sections"].as_array().map(|a| a.len()).unwrap_or(0);
    eprintln!("generated: {sec_count} sections, {} bytes", text.len());
    assert!(sec_count >= 3);
    // "All entities" with the same filtering.
    assert!(!c.visible("light.entrance_color_white_lights"));
    assert!(c.visible("light.bed_light"));

    // A dashboard saved in Home Assistant: lovelace_updated arrives.
    let got: std::rc::Rc<std::cell::RefCell<Option<Option<String>>>> = Default::default();
    let g2 = got.clone();
    live::listen(move |id, ch| {
        if let (true, live::Change::Lovelace(p)) = (id == "itd", ch) {
            g2.replace(Some(p.clone()));
        }
    });
    let c2 = c.clone();
    let m2 = masonry.clone();
    local(async move { c2.call(json!({"type": "lovelace/config/save", "url_path": "test-masonry", "config": m2})).await }).expect("save");
    assert!(pump_until(10, || got.borrow().is_some()), "lovelace_updated");
    assert_eq!(*got.borrow(), Some(Some("test-masonry".to_string())));

    // A template, rendered and followed.
    let out: std::rc::Rc<std::cell::RefCell<String>> = Default::default();
    let o2 = out.clone();
    let sub = c.subscribe(json!({"type": "render_template", "template": "{{ 20 + 22 }} {{ states('light.bed_light') }}", "strict": false, "report_errors": false}), move |ev| {
        o2.replace(ev["result"].as_str().map(str::to_owned).unwrap_or_else(|| ev["result"].to_string()));
    });
    assert!(pump_until(10, || out.borrow().starts_with("42")), "template: {}", out.borrow());
    c.unsubscribe(sub.unwrap());

    // To-do items, live.
    let items: std::rc::Rc<std::cell::RefCell<Option<Value>>> = Default::default();
    let i2 = items.clone();
    let tsub = c.subscribe(json!({"type": "todo/item/subscribe", "entity_id": "todo.shopping_list"}), move |ev| {
        i2.replace(Some(ev["items"].clone()));
    });
    assert!(pump_until(10, || items.borrow().is_some()), "todo items");
    let c2 = c.clone();
    local(async move { c2.service("todo", "add_item", Some("todo.shopping_list"), json!({"item": "HomeCtrl test item"})).await }).expect("add_item");
    assert!(pump_until(10, || items.borrow().as_ref().is_some_and(|v| v.to_string().contains("HomeCtrl test item"))), "added item arrives");
    let c2 = c.clone();
    local(async move { c2.service("todo", "remove_item", Some("todo.shopping_list"), json!({"item": "HomeCtrl test item"})).await }).expect("remove_item");
    c.unsubscribe(tsub.unwrap());

    // Statistics and calendars.
    let now = api::now_secs();
    let c2 = c.clone();
    let st = local(async move { c2.call(json!({"type": "recorder/statistics_during_period", "start_time": ha::iso(now - 86400), "statistic_ids": ["sensor.outside_temperature"], "period": "hour", "types": ["mean"]})).await }).expect("statistics");
    eprintln!("statistics: {}", st.to_string().chars().take(120).collect::<String>());
    let s2 = s.clone();
    let path = format!("api/calendars/calendar.calendar_1?start={}&end={}", ha::enc(&ha::iso(now - 86400)), ha::enc(&ha::iso(now + 7 * 86400)));
    let cal = block(async move { s2.get_json(&path).await }).expect("calendar");
    assert!(cal.is_array());

    // Conditions against the live states.
    let on = c.entity("light.bed_light").unwrap().state == "on";
    assert_eq!(cond::all(&c, &json!([{"condition": "state", "entity": "light.bed_light", "state": "on"}])), on);
    assert!(cond::all(&c, &json!([{"condition": "user", "users": [c.user_id()]}])));
    assert!(!cond::all(&c, &json!([{"condition": "numeric_state", "entity": "sensor.outside_humidity", "above": 1000}])));

    // Every view of every dashboard as widgets, and a toggle from a card's action.
    if gtk::init().is_ok() {
        let _ = adw::init();
        let app = adw::Application::builder().application_id("com.vknxworks.HomeCtrl.IT").flags(gtk::gio::ApplicationFlags::NON_UNIQUE).build();
        let _ = gtk::gio::prelude::ApplicationExt::register(&app, gtk::gio::Cancellable::NONE);
        let win = crate::ui::window::Window::new(&app);
        let ctx = std::rc::Rc::new(Ctx { win, navigate: Box::new(|p| eprintln!("navigate {p}")) });
        let mut built = 0;
        for cfg in [&generated, &yaml, &sections, &masonry] {
            for v in cfg["views"].as_array().unwrap() {
                let w = cards::view(&ctx, v);
                assert!(gtk::prelude::WidgetExt::first_child(&w).is_some());
                built += 1;
            }
        }
        pump_until(2, || false);
        eprintln!("views built: {built}");
        let before = c.entity("light.bed_light").unwrap().state;
        crate::ui::lovelace::action::run(&ctx, &json!({"action": "toggle"}), Some("light.bed_light"));
        assert!(pump_until(10, || c.entity("light.bed_light").is_some_and(|e| e.state != before)), "toggled from a card");
        crate::ui::lovelace::action::run(&ctx, &json!({"action": "perform-action", "perform_action": "light.turn_on", "target": {"entity_id": "light.bed_light"}, "data": {"brightness_pct": 30}}), None);
        assert!(pump_until(10, || c.entity("light.bed_light").and_then(|e| e.attr_f64("brightness")).is_some_and(|b| (b - 77.0).abs() <= 1.0)), "perform-action");
    } else {
        eprintln!("no display: widgets not built");
    }
    live::set_active_for_test(None);
    live::forget("itd");
}
