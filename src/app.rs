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
    seed_for_testing();
    crate::notify::start(app);
}

/// Testing hook (test instances only): HOMECTRL_SEED="<address>|<long-lived token>" adds that
/// server when none is set up yet, so screens can be checked on a device without typing.
fn seed_for_testing() {
    if !crate::test_mode() {
        return;
    }
    let Ok(seed) = std::env::var("HOMECTRL_SEED") else { return };
    if !servers::is_empty() {
        return;
    }
    let mut f = seed.splitn(2, '|');
    let (Some(addr), Some(token)) = (f.next(), f.next()) else { return };
    let s = servers::Server { id: uuid::Uuid::new_v4().to_string(), internal_url: addr.to_string(), auth: "token".into(), sensor_interval_min: 15, ..Default::default() };
    servers::save(&s);
    let _ = servers::set_tokens(&s.id, &servers::Tokens { access_token: token.to_string(), refresh_token: String::new(), expires_at: 0 });
    servers::reload();
}

/// Locked: with sealed tokens the connections stop (they can't read them); pictures cached on
/// disk are removed.
pub fn on_locked() {
    if servers::any_sealed() {
        crate::live::restart_all();
    }
    if let Some(w) = crate::ui::window::Window::current() {
        w.use_active();
    }
    let _ = std::fs::remove_dir_all(prefs::cache_dir());
}

pub fn on_unlocked() {
    crate::api::forget_sessions();
    crate::live::restart_all();
    crate::notify::apply();
    if let Some(w) = crate::ui::window::Window::current() {
        w.use_active();
    }
}

/// After a server is removed: its connection, notifications and pictures go.
pub fn forget_server_data(id: &str) {
    crate::live::forget(id);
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
