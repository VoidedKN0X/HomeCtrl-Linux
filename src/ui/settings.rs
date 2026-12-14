// SPDX-License-Identifier: GPL-3.0-only
//! Settings: the look (theme), privacy and security (app lock with PIN and fingerprint, private
//! notifications, colour from wallpaper), opening homectrl:// links, and
//! the language.

use adw::prelude::*;
use gtk::gio;

use crate::data::{lock, prefs};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

fn theme_name(k: &str) -> &'static str {
    match k {
        "light" => t("Light"),
        "dark" => t("Dark"),
        "black" => t("Pure black"),
        _ => t("Follow system"),
    }
}

fn timeout_name(k: &str) -> &'static str {
    match k {
        "MINUTE_1" => t("After 1 minute away"),
        "MINUTES_5" => t("After 5 minutes away"),
        "MINUTES_15" => t("After 15 minutes away"),
        "HOUR_1" => t("After 1 hour away"),
        "RESTART" => t("Only when the app restarts"),
        _ => t("As soon as you leave the app"),
    }
}

const SCHEME: &str = "x-scheme-handler/homectrl";

fn desktop_id() -> String {
    format!("{}.desktop", crate::APP_ID)
}

fn is_default() -> bool {
    gio::AppInfo::default_for_type(SCHEME, false).and_then(|a| a.id()).is_some_and(|id| id == desktop_id())
}

pub fn open(win: &Window) {
    let col = widgets::column();
    build(win, &col);
    let (page, _) = widgets::page(t("Settings"), None, &widgets::scroll(&col));
    win.push(&page);
}

fn rebuild(win: &Window, col: &gtk::Box) {
    widgets::clear(col);
    build(win, col);
}

fn build(win: &Window, col: &gtk::Box) {
    let p = prefs::load();
    // Appearance.
    let g = widgets::Group::new(Some(t("Appearance")));
    let key = p.theme_key().to_string();
    g.add(&widgets::choice_row(win, t("Theme"), Some("weather-clear-night-symbolic"), crate::theme::CHOICES.iter().map(|(k, _)| (k.to_string(), theme_name(k).to_string())).collect(), key, |k| {
        let p = prefs::update(|p| {
            p.theme = match k.as_str() {
                "light" => "LIGHT",
                "dark" => "DARK",
                "black" => "BLACK",
                _ => "SYSTEM",
            }
            .into()
        });
        crate::theme::apply(p.theme_key());
    }));
    col.append(&g.root);

    // Home: the dashboards made in Home Assistant, or HomeCtrl's own layout.
    let g = widgets::Group::new(Some(t("Home")));
    {
        let (w, c2) = (win.clone(), col.clone());
        g.add(&widgets::switch_row(t("Use my Home Assistant dashboards"), Some(t("Home shows the dashboards you made in Home Assistant, as the companion app does. Off: HomeCtrl's own layout by area.")), Some("view-grid-symbolic"), p.use_dashboards, move |on| {
            prefs::update(|p| p.use_dashboards = on);
            crate::ui::lovelace::rebuild();
            let (w, c2) = (w.clone(), c2.clone());
            gtk::glib::idle_add_local_once(move || rebuild(&w, &c2));
        }));
    }
    if p.use_dashboards
        && let Some(s) = crate::data::servers::active() {
            let mut opts: Vec<(String, String)> = crate::lovelace::dashboards(&s.id).into_iter().map(|d| (d.key, d.title)).collect();
            opts.push((crate::lovelace::OWN.to_string(), t("All entities").to_string()));
            let cur = p.start_dashboards.get(&s.id).cloned().filter(|k| opts.iter().any(|(o, _)| o == k)).unwrap_or_else(|| opts[0].0.clone());
            let id = s.id.clone();
            g.add(&widgets::choice_row(win, t("Start dashboard"), Some("homectrl-home-symbolic"), opts, cur, move |k| {
                let id = id.clone();
                prefs::update(|p| {
                    p.start_dashboards.insert(id, k);
                });
                crate::ui::lovelace::rebuild();
            }));
        }
    g.add(&widgets::switch_row(t("Show hidden and diagnostic entities"), Some(t("Also show entities hidden in Home Assistant, and configuration and diagnostic entities, on HomeCtrl's own layout and on generated dashboards.")), Some("view-reveal-symbolic"), p.show_hidden, |on| {
        prefs::update(|p| p.show_hidden = on);
        crate::ui::lovelace::rebuild();
    }));
    col.append(&g.root);

    // Privacy and security.
    let g = widgets::Group::new(Some(t("Privacy and security"))).with_footer(t("HomeCtrl has no analytics or tracking. It only connects to the Home Assistant servers you add."));
    {
        let (w, c2) = (win.clone(), col.clone());
        g.add(&widgets::switch_row(
            t("App lock"),
            Some(t("Ask for an app PIN (and optionally your fingerprint) when opening HomeCtrl. While locked, your sign-in stays encrypted with the PIN, unless a server has notifications or sensors running in the background.")),
            Some("system-lock-screen-symbolic"),
            lock::enabled(),
            move |on| {
                let (w2, c3) = (w.clone(), c2.clone());
                let done = move || {
                    crate::app::background_changed();
                    rebuild(&w2, &c3);
                };
                if on && !lock::enabled() {
                    crate::ui::lock::pin_request(&w, crate::ui::lock::Request::Enable, done);
                } else if !on && lock::enabled() {
                    crate::ui::lock::pin_request(&w, crate::ui::lock::Request::Disable, done);
                }
                // Shows the real state again if the PIN screen is left without finishing.
                let (w3, c4) = (w.clone(), c2.clone());
                gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                    let nav = w3.nav().clone();
                    let id = nav.connect_popped(move |_, p| {
                        if p.tag().as_deref() == Some("pin") {
                            rebuild(&w3, &c4);
                        }
                    });
                    let _ = id;
                });
            },
        ));
    }
    if lock::enabled() {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {n} digits, separate from your phone's PIN", &[("n", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || {
            crate::ui::lock::pin_request(&w, crate::ui::lock::Request::Change, || {})
        }));
        let fp_on = lock::biometric_enabled();
        let fp = widgets::switch_row(t("Unlock with fingerprint"), Some(t("Checked by fprintd on this phone. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), fp_on, {
            let (w, c2) = (win.clone(), col.clone());
            move |on| {
                let (w, c2) = (w.clone(), c2.clone());
                rt::spawn_local(async move {
                    if !on {
                        lock::disable_biometric();
                        return;
                    }
                    let fingers = crate::ui::lock::fingers().await.unwrap_or_default();
                    let ok = !fingers.is_empty() && crate::ui::lock::verify_fingerprint().await && lock::enable_biometric(&fingers);
                    if !ok {
                        w.toast(t("Couldn't set up fingerprint unlock"));
                        rebuild(&w, &c2);
                    }
                });
            }
        });
        if !fp_on {
            let fp2 = fp.clone();
            fp.set_sensitive(false);
            rt::spawn_local(async move {
                let have = crate::ui::lock::fingerprint_available().await;
                fp2.set_sensitive(have);
                if !have {
                    fp2.set_subtitle(t("Set up a fingerprint on this phone first"));
                }
            });
        }
        g.add(&fp);
        let opts = ["IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1", "RESTART"].iter().map(|k| (k.to_string(), timeout_name(k).to_string())).collect();
        g.add(&widgets::choice_row(win, t("Lock again"), Some("alarm-symbolic"), opts, p.lock_timeout.clone(), |v| {
            prefs::update(|p| p.lock_timeout = v);
        }));
        g.add(&widgets::switch_row(t("Private notifications"), Some(t("While the app lock is on, notifications only say that something came in, without titles or messages.")), Some("preferences-system-notifications-symbolic"), p.private_notifications, |on| {
            prefs::update(|p| p.private_notifications = on);
        }));
    }
    // The look's switch sits at the end of this group. (No "Reduce transparency": nothing in
    // HomeCtrl is see-through or blurred; it follows Home Assistant's solid layout.)
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), p.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, false);
    }));
    col.append(&g.root);

    // Run in the background: notifications and sensors after the window closes, and at login.
    let g = widgets::Group::new(Some(t("Background")));
    g.add(&widgets::switch_row(t("Run in the background"), Some(t("Keeps HomeCtrl running after you close it and starts it when you log in, for the notifications and sensors you turned on for a server. When off, they only work while HomeCtrl is open.")), Some("system-run-symbolic"), p.run_in_background, |on| {
        prefs::update(|p| p.run_in_background = on);
        crate::notify::apply();
    }));
    col.append(&g.root);

    // Default apps: homectrl:// links (desktop actions, other apps).
    let g = widgets::Group::new(Some(t("Default apps")));
    let r = widgets::row(t("Open homectrl:// links"), Some(if is_default() { t("HomeCtrl opens them") } else { t("Tap to let HomeCtrl open them") }), Some("send-to-symbolic"));
    if is_default() {
        r.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
    } else {
        r.set_activatable(true);
        let (w, c2) = (win.clone(), col.clone());
        r.connect_activated(move |_| {
            let ok = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|i| i == desktop_id())).is_some_and(|a| a.set_as_default_for_type(SCHEME).is_ok());
            if !ok {
                w.toast(t("Couldn't change the default app"));
            }
            rebuild(&w, &c2);
        });
    }
    g.add(&r);
    col.append(&g.root);

    // Language.
    let g = widgets::Group::new(Some(t("Language"))).with_footer(t("HomeCtrl follows the phone's language: English, Dutch, French or German. Change it in the phone's settings."));
    let lang = match crate::i18n::language() {
        "nl" => "Nederlands",
        "fr" => "Français",
        "de" => "Deutsch",
        _ => "English",
    };
    g.add(&widgets::row(t("Language"), Some(lang), Some("preferences-desktop-locale-symbolic")));
    col.append(&g.root);
}
