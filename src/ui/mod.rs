// SPDX-License-Identifier: GPL-3.0-only
pub mod assist;
pub mod camera;
pub mod chart;
pub mod controls;
pub mod dashboard;
pub mod detail;
pub mod entities;
pub mod favourites;
pub mod home;
pub mod lock;
pub mod logbook;
pub mod lovelace;
pub mod notifications;
pub mod panels;
pub mod server;
pub mod settings;
#[cfg(feature = "testhooks")]
pub mod shot;
pub mod signin;
pub mod tile;
#[cfg(feature = "testhooks")]
pub mod frametest;
/// Test builds: frametest.rs reports the bar's blur; this app has none (as on Android).
#[cfg(feature = "testhooks")]
pub mod blurbar {
    pub fn enabled() -> bool {
        false
    }
    pub fn radius() -> f32 {
        0.0
    }
}
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
pub mod util;
pub mod widgets;
pub mod window;
pub mod you;

use window::Window;

/// Opens what a notification, a desktop action, a homectrl:// link or HOMECTRL_PAGE points at: a tab
/// ("home", "entities", "assist", "logbook"), "entity/<id>", "camera/<id>", "logbook/<id>",
/// "quick/<id>", "notifications[/<server>]", "you", "settings", "server[/<id>]", "favourites", "signin", "add-server",
/// "search", "app-lock", "assist/<question>", "dashboards", "dashboard/<url_path>[/<view>]".
pub fn open_target(win: &Window, target: &str) {
    if crate::data::lock::enabled() && !crate::data::lock::is_open() {
        lock::open_after_unlock(target);
        return;
    }
    let (head, rest) = match target.split_once('/') {
        Some((h, r)) => (h, Some(r)),
        None => (target, None),
    };
    let signed_in = crate::data::servers::active().is_some_and(|s| s.signed_in());
    match (head, rest) {
        ("add-server", _) => signin::open(win, None),
        ("signin", _) => signin::open(win, crate::data::servers::active().map(|s| s.id).as_deref()),
        _ if !signed_in => {}
        ("home" | "entities" | "assist" | "logbook" | "history" | "energy" | "media" | "todo" | "calendar" | "search", None) => win.select_tab(head),
        ("entity", Some(id)) => {
            let (w, id) = (win.clone(), id.to_string());
            when_loaded(move || detail::open(&w, &id));
        }
        ("camera", Some(id)) => camera::open(win, id),
        // What a tap on the entity's icon does (desktop actions, links, testing).
        ("quick", Some(id)) => {
            let (w, id) = (win.clone(), id.to_string());
            when_loaded(move || {
                if let Some(e) = crate::live::active().and_then(|c| c.entity(&id)) {
                    tile::quick(&w, &e);
                }
            });
        }
        ("logbook", Some(id)) => logbook::open_for(win, id),
        ("assist", Some(q)) => {
            win.select_tab("assist");
            // homectrl://assist/turn+on+the+light (spaces as + or %20).
            let q = url::form_urlencoded::parse(format!("q={q}").as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or_default();
            when_loaded(move || assist::ask(&q));
        }
        ("notifications", s) => notifications::open(win, s),
        ("you", _) => you::open(win),
        ("settings", _) => settings::open(win),
        ("server", s) => {
            if let Some(id) = s.map(str::to_owned).or_else(|| crate::data::servers::active().map(|s| s.id)) {
                server::open(win, &id);
            }
        }
        ("favourites", _) => {
            let w = win.clone();
            when_loaded(move || favourites::open(&w));
        }
        ("search", _) => entities::focus_search(win),
        // The list of dashboards.
        ("dashboards", None) => {
            win.select_tab("home");
            when_loaded(lovelace::pick);
        }
        // A dashboard (and view) on Home: "dashboard/<url_path>[/<view>]", "dashboard/lovelace/1".
        ("dashboard", Some(path)) => {
            win.select_tab("home");
            let p = path.to_string();
            // "dashboard/#entities": HomeCtrl's own layout.
            // Once the dashboards are known too (a path names one of them).
            when_loaded(move || {
                let tries = std::cell::Cell::new(0);
                gtk::glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
                    tries.set(tries.get() + 1);
                    let sid = crate::data::servers::active().map(|s| s.id).unwrap_or_default();
                    if crate::lovelace::dashboards(&sid).len() > 1 || tries.get() > 50 {
                        if p.starts_with('#') { lovelace::show(&p) } else { lovelace::navigate(&format!("/{p}")) }
                        return gtk::glib::ControlFlow::Break;
                    }
                    gtk::glib::ControlFlow::Continue
                });
            });
        }
        ("app-lock", _) => lock::pin_request(win, lock::Request::Enable, || {}),
        _ => {}
    }
}

/// Runs `f` once the active server's states are there (a target opened at start-up).
fn when_loaded(f: impl FnOnce() + 'static) {
    if crate::live::active().is_some_and(|c| c.loaded()) {
        f();
        return;
    }
    let f = std::cell::RefCell::new(Some(f));
    let tries = std::cell::Cell::new(0);
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
        tries.set(tries.get() + 1);
        if crate::live::active().is_some_and(|c| c.loaded()) || tries.get() > 80 {
            if let Some(f) = { let v = f.borrow_mut().take(); v } {
                f();
            }
            return gtk::glib::ControlFlow::Break;
        }
        gtk::glib::ControlFlow::Continue
    });
}
