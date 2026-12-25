// SPDX-License-Identifier: GPL-3.0-only
//! What ties the app together: locking and unlocking, and forgetting what was kept from a server
//! that was removed.

use std::cell::RefCell;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use crate::data::{prefs, servers};

thread_local! {
    static FEEDBACK: RefCell<Option<gio::DBusProxy>> = const { RefCell::new(None) };
}

/// A short buzz or tick through feedbackd (Android's haptic feedback): "button-pressed",
/// "button-released".
pub fn haptic(event: &'static str) {
    let have = FEEDBACK.with(|f| f.borrow().clone());
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(crate::app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match have {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}

/// Called once at start-up.
pub fn start(app: &adw::Application) {
    seed_for_testing(app);
    crate::notify::start(app);
}

/// Testing hooks (test instances only): HOMECTRL_SEED="<address>[,<remote address>]|<long-lived token>" adds that
/// server when none is set up yet, so screens can be checked on a device without typing;
/// HOMECTRL_SEED_BACKGROUND=1 then turns on every background feature for it (notifications,
/// the event type "homectrl_test", this phone as a notify target, battery sensors).
fn seed_for_testing(app: &adw::Application) {
    if !crate::test_mode() {
        return;
    }
    if crate::hook!("HOMECTRL_SEED_BACKGROUND").is_ok()
        && let Some(s) = servers::active().filter(|s| !s.background()) {
            let id = s.id.clone();
            // Kept running while it registers (a --background start has no window).
            let hold = app.hold();
            crate::rt::spawn_local(async move {
                let _hold = hold;
                if crate::notify::ensure_registration(&id).await.is_ok() {
                    servers::update(&id, |s| {
                        s.notify_persistent = true;
                        s.notify_events = vec!["homectrl_test".into()];
                        s.notify_target = true;
                        s.report_sensors = true;
                    });
                    background_changed();
                }
            });
        }
    let Ok(seed) = crate::hook!("HOMECTRL_SEED") else { return };
    if !servers::is_empty() {
        return;
    }
    let mut f = seed.splitn(2, '|');
    let (Some(addr), Some(token)) = (f.next(), f.next()) else { return };
    // ("<local address>,<remote address>" seeds both.)
    let (local, remote) = addr.split_once(',').unwrap_or((addr, ""));
    let mut s = servers::Server { id: uuid::Uuid::new_v4().to_string(), internal_url: local.to_string(), external_url: remote.to_string(), auth: "token".into(), sensor_interval_min: 15, ..Default::default() };
    // ("<token>,<refresh token>" is one that has run out.)
    let (access, refresh) = token.split_once(',').unwrap_or((token, ""));
    match servers::seal_tokens(&s, &servers::Tokens { access_token: access.to_string(), refresh_token: refresh.to_string(), expires_at: if refresh.is_empty() { 0 } else { 1 } }) {
        Ok(v) => s.secret = v,
        Err(e) => crate::debug(&format!("seed: tokens not kept: {e}")),
    }
    servers::save_signed_in(&s);
    servers::reload();
}

/// Locked: with sealed tokens the connections stop (they can't read them); pictures cached on
/// disk are removed.
pub fn on_locked() {
    if servers::any_sealed() {
        crate::live::restart_all();
    }
    crate::ui::shell::set_away(true);
    let _ = std::fs::remove_dir_all(prefs::cache_dir());
}

pub fn on_unlocked() {
    crate::api::forget_sessions();
    crate::live::restart_all();
    crate::notify::apply();
    crate::ui::shell::on_unlocked();
    if let Some(w) = crate::ui::window::Window::current() {
        w.use_active();
    }
}

/// After a server is removed: its connection, notifications and pictures go.
pub fn forget_server_data(id: &str) {
    crate::live::forget(id);
    crate::ui::shell::forget(id);
    crate::notify::forget_server(id);
    crate::api::forget_sessions();
    let _ = std::fs::remove_dir_all(prefs::cache_dir());
}

/// The background settings or the app lock changed: reseal the tokens and apply.
pub fn background_changed() {
    if crate::data::lock::is_open() || !crate::data::lock::enabled() {
        let _ = servers::reseal_all();
    }
    crate::notify::apply();
}
