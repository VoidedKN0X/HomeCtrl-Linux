// SPDX-License-Identifier: GPL-3.0-only
//! One server's settings: its name and addresses, trusted certificates, what it may send to this
//! phone in the background (its notifications, events, pushes to this phone as a notify target,
//! battery sensors to it), signing in again, signing out and removing it.

use adw::prelude::*;
use serde_json::json;

use crate::data::servers;
use crate::i18n::{f, t};
use crate::live;
use crate::rt;
use crate::sensors;
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, id: &str) {
    let Some(_) = servers::get(id) else { return };
    let col = widgets::column();
    build(win, &col, id);
    let title = servers::get(id).map(|s| s.title()).unwrap_or_default();
    let (page, _) = widgets::page(&title, Some(t("Server settings")), &widgets::scroll(&col));
    win.push(&page);
}

fn rebuild(win: &Window, col: &gtk::Box, id: &str) {
    widgets::clear(col);
    build(win, col, id);
}

fn build(win: &Window, col: &gtk::Box, id: &str) {
    let Some(s) = servers::get(id) else { return };
    // Status.
    let g = widgets::Group::new(Some(t("Connection")));
    let active = servers::active().is_some_and(|a| a.id == id);
    let how = match crate::ui::shell::status() {
        _ if !s.signed_in() => t("Signed out"),
        _ if !active => t("Not connected"),
        Some((_, _, _, true)) => t("Signed out"),
        Some((_, _, true, _)) => t("Can't reach it right now"),
        Some((true, true, _, _)) => t("Connected through the local address"),
        Some((true, false, _, _)) => t("Connected through the remote address"),
        _ => t("Connecting"),
    };
    let version = format!("Home Assistant {}", s.ha_version);
    g.add(&widgets::row(how, if s.ha_version.is_empty() { None } else { Some(&version) }, Some("network-server-symbolic")));
    g.add(&widgets::row(
        if s.auth == "token" { t("Signed in with a long-lived access token") } else { t("Signed in with your Home Assistant account") },
        if s.user_name.is_empty() { None } else { Some(&s.user_name) },
        Some("avatar-default-symbolic"),
    ));
    col.append(&g.root);

    // Name and addresses.
    let g = widgets::Group::new(Some(t("Server"))).with_footer(t("The local address is tried first; the remote one when it can't be reached."));
    let name = widgets::entry_row(t("Name"), &s.name);
    let local = widgets::entry_row(t("Local address"), &s.internal_url);
    let remote = widgets::entry_row(t("Remote address"), &s.external_url);
    for e in [&name, &local, &remote] {
        e.set_show_apply_button(true);
        g.add(e);
    }
    let apply = {
        let (w, name, local, remote, id) = (win.clone(), name.clone(), local.clone(), remote.clone(), id.to_string());
        move || {
            let (l, r) = (local.text(), remote.text());
            let ln = crate::ui::signin::normalise(&l);
            let rn = crate::ui::signin::normalise(&r);
            if ln.is_none() && rn.is_none() || (!l.trim().is_empty() && ln.is_none()) || (!r.trim().is_empty() && rn.is_none()) {
                w.toast(t("That doesn't look like an address. Try http://homeassistant.local:8123"));
                return;
            }
            let n = name.text().trim().to_string();
            servers::update(&id, |s| {
                s.name = n;
                s.internal_url = ln.unwrap_or_default();
                s.external_url = rn.unwrap_or_default();
            });
            crate::api::forget_sessions();
            if let Some(c) = live::conn(&id) {
                c.reconnect();
            }
            w.toast(t("Saved"));
        }
    };
    for e in [&name, &local, &remote] {
        let a = apply.clone();
        e.connect_apply(move |_| a());
    }
    col.append(&g.root);

    // Certificates.
    if !s.pins.is_empty() {
        let g = widgets::Group::new(Some(t("Trusted certificates"))).with_footer(t("Self-signed certificates you confirmed. Forget one to be asked again."));
        for (host, sha) in &s.pins {
            let r = widgets::row(host, Some(&crate::api::tls::pretty(sha)), Some("security-high-symbolic"));
            let b = gtk::Button::builder().label(t("Forget")).css_classes(["flat"]).valign(gtk::Align::Center).build();
            let (w, c2, id2, host) = (win.clone(), col.clone(), id.to_string(), host.clone());
            b.connect_clicked(move |_| {
                servers::update(&id2, |s| {
                    s.pins.remove(&host);
                });
                crate::live::restart_all();
                rebuild(&w, &c2, &id2);
            });
            r.add_suffix(&b);
            g.add(&r);
        }
        col.append(&g.root);
    }

    // Notifications and sensors.
    let g = widgets::Group::new(Some(t("Notifications and sensors"))).with_footer(t("Anything on here keeps HomeCtrl running in the background, also after you close it, and starts it when you log in."));
    {
        let id2 = id.to_string();
        g.add(&widgets::switch_row(t("Home Assistant notifications"), Some(t("Show its notifications (persistent notifications) on this phone")), Some("preferences-system-notifications-symbolic"), s.notify_persistent, move |on| {
            servers::update(&id2, |s| s.notify_persistent = on);
            crate::app::background_changed();
        }));
    }
    let events = if s.notify_events.is_empty() { t("None").to_string() } else { s.notify_events.join(", ") };
    {
        let (w, c2, id2) = (win.clone(), col.clone(), id.to_string());
        g.add(&widgets::nav_row(t("Events"), Some(&f("Show events of these types as notifications: {types}", &[("types", &events)])), Some("homectrl-automation-symbolic"), move || edit_events(&w, &c2, &id2)));
    }
    let dn = if s.device_name.is_empty() { sensors::default_device_name() } else { s.device_name.clone() };
    let service = sensors::notify_service(&dn);
    {
        let (w, c2, id2) = (win.clone(), col.clone(), id.to_string());
        g.add(&widgets::switch_row(t("This phone as a notify target"), Some(&f("Home Assistant can send notifications to this phone with {service}", &[("service", &service)])), Some("send-to-symbolic"), s.notify_target, move |on| {
            set_registered(&w, &c2, &id2, on, |s, v| s.notify_target = v);
        }));
    }
    if s.notify_target && s.signed_in() {
        let (w, id2) = (win.clone(), id.to_string());
        g.add(&widgets::button_row(t("Send a test notification"), None, Some("mail-send-symbolic"), move || {
            let (w, id2) = (w.clone(), id2.clone());
            rt::spawn_local(async move {
                if let Err(e) = crate::notify::send_test(&id2).await {
                    w.toast(&e.message());
                }
            });
        }));
    }
    {
        let (w, c2, id2) = (win.clone(), col.clone(), id.to_string());
        g.add(&widgets::switch_row(t("Report battery sensors"), Some(t("Battery level, battery state, charging and battery temperature, as sensors of this phone in Home Assistant")), Some("battery-symbolic"), s.report_sensors, move |on| {
            set_registered(&w, &c2, &id2, on, |s, v| s.report_sensors = v);
        }));
    }
    if s.report_sensors {
        let opts: Vec<(u32, String)> = [1u32, 5, 15, 30, 60].iter().map(|m| (*m, crate::i18n::p("Every minute", "Every {n} minutes", *m as i64, &[]))).collect();
        let id2 = id.to_string();
        g.add(&widgets::choice_row(win, t("Report every"), Some("preferences-system-time-symbolic"), opts, s.sensor_interval_min.clamp(1, 60), move |v| {
            servers::update(&id2, |s| s.sensor_interval_min = v);
            crate::notify::apply();
        }));
    }
    {
        let (w, c2, id2, dn2) = (win.clone(), col.clone(), id.to_string(), dn.clone());
        g.add(&widgets::nav_row(t("Device name"), Some(&dn2), Some("homectrl-phone-symbolic"), move || {
            let (w2, c3, id3) = (w.clone(), c2.clone(), id2.clone());
            widgets::ask_text(&w, t("Device name"), Some(t("The name this phone has in Home Assistant")), &dn, t("Save"), move |name| {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                servers::update(&id3, |s| s.device_name = name.clone());
                // A registered phone tells Home Assistant its new name.
                if let (Some(reg), Some(session)) = (servers::registration(&id3), crate::api::session(&id3)) {
                    let name2 = name.clone();
                    rt::spawn_local(async move {
                        let _ = rt::run(async move {
                            crate::api::ha::webhook(&session, &reg, "update_registration", json!({"device_name": name2, "app_version": env!("CARGO_PKG_VERSION"), "app_data": {"push_websocket_channel": true}, "manufacturer": sensors::manufacturer(), "model": sensors::model(), "os_version": sensors::os_version()})).await
                        })
                        .await;
                    });
                }
                rebuild(&w2, &c3, &id3);
            });
        }));
    }
    if !s.registration.is_empty() {
        let (w, c2, id2) = (win.clone(), col.clone(), id.to_string());
        let r = widgets::button_row(t("Forget this phone's registration"), Some(t("HomeCtrl stops sending and receiving through it. Remove the device in Home Assistant too (Settings › Devices).")), Some("edit-delete-symbolic"), move || {
            let (w2, c3, id3) = (w.clone(), c2.clone(), id2.clone());
            widgets::confirm(&w, t("Forget the registration?"), None, t("Forget"), true, move || {
                if !servers::began(&id3).is_some_and(|mut b| servers::set_registration(&mut b, None).is_ok()) {
                    w2.toast(t("This couldn't be saved. Is this phone's storage full?"));
                    return;
                }
                servers::update(&id3, |s| {
                    s.notify_target = false;
                    s.report_sensors = false;
                });
                crate::app::background_changed();
                rebuild(&w2, &c3, &id3);
            });
        });
        g.add(&r);
    }
    col.append(&g.root);

    // Sign-in.
    let g = widgets::Group::new(Some(t("Sign-in")));
    {
        let (w, id2) = (win.clone(), id.to_string());
        g.add(&widgets::nav_row(t("Sign in again"), None, Some("system-switch-user-symbolic"), move || crate::ui::signin::open(&w, Some(&id2))));
    }
    if s.signed_in() {
        let (w, id2) = (win.clone(), id.to_string());
        let r = widgets::button_row(t("Sign out"), Some(t("Ends this sign-in in Home Assistant and removes it from this phone. The server and its settings stay.")), Some("system-log-out-symbolic"), move || {
            let (w2, id3) = (w.clone(), id2.clone());
            widgets::confirm(&w, t("Sign out?"), None, t("Sign out"), true, move || sign_out(&w2, &id3, false));
        });
        r.add_css_class("danger");
        g.add(&r);
    }
    {
        let (w, id2) = (win.clone(), id.to_string());
        let r = widgets::button_row(t("Remove server"), Some(t("Signs out and removes the server, its favourites and settings from this phone.")), Some("user-trash-symbolic"), move || {
            let (w2, id3) = (w.clone(), id2.clone());
            widgets::confirm(&w, t("Remove this server?"), None, t("Remove"), true, move || sign_out(&w2, &id3, true));
        });
        r.add_css_class("danger");
        g.add(&r);
    }
    col.append(&g.root);
}

/// Turns on a feature that needs this phone registered with Home Assistant (registering first).
fn set_registered(win: &Window, col: &gtk::Box, id: &str, on: bool, set: fn(&mut servers::Server, bool)) {
    let (w, c2, id) = (win.clone(), col.clone(), id.to_string());
    if !on {
        servers::update(&id, |s| set(s, false));
        crate::app::background_changed();
        rebuild(&w, &c2, &id);
        return;
    }
    rt::spawn_local(async move {
        match crate::notify::ensure_registration(&id).await {
            Ok(_) => {
                servers::update(&id, |s| set(s, true));
                crate::app::background_changed();
            }
            Err(e) => w.toast(&f("Couldn't register this phone with Home Assistant: {reason}", &[("reason", &e.message())])),
        }
        rebuild(&w, &c2, &id);
    });
}

fn edit_events(win: &Window, col: &gtk::Box, id: &str) {
    let cur = servers::get(id).map(|s| s.notify_events.join(", ")).unwrap_or_default();
    let (w, c2, id2) = (win.clone(), col.clone(), id.to_string());
    widgets::ask_text(win, t("Events"), Some(t("Event types to show as notifications, separated by commas, for example homectrl_notify or call_service. Leave empty for none.")), &cur, t("Save"), move |text| {
        let list: Vec<String> = text.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')).collect();
        servers::update(&id2, |s| s.notify_events = list);
        crate::app::background_changed();
        rebuild(&w, &c2, &id2);
    });
}

/// Signs out of server `id`, and with `remove` removes it: here first, then the refresh token is revoked there.
pub fn sign_out(win: &Window, id: &str, remove: bool) {
    let (w, id) = (win.clone(), id.to_string());
    rt::spawn_local(async move {
        let (tokens, session) = (servers::tokens(&id).ok(), crate::api::session(&id));
        if !(if remove { servers::remove(&id) } else { servers::sign_out(&id) }) {
            w.toast(t("Still signed in: this couldn't be saved. Is this phone's storage full?"));
            return;
        }
        crate::app::forget_server_data(&id);
        crate::app::background_changed();
        // (What it showed is gone: now the page that says you're signed out, or another server.)
        crate::ui::shell::use_active();
        w.nav().pop_to_tag("home");
        w.toast(if remove { t("Server removed") } else { t("Signed out") });
        if let (Some(tk), Some(session)) = (tokens, session)
            && !tk.refresh_token.is_empty() {
                let _ = rt::run(async move {
                    let _ = session.connect().await;
                    crate::api::ha::revoke(&session, &tk.refresh_token).await
                })
                .await;
            }
    });
}
