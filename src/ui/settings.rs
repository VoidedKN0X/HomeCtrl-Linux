// SPDX-License-Identifier: GPL-3.0-only
//! Settings: the look (theme), privacy and security (app lock with PIN and fingerprint, private
//! notifications, colour from wallpaper), saving and restoring these settings, opening homectrl://
//! links, and the language.

use adw::prelude::*;
use gtk::gio;

use crate::data::backup::{self, BackupError};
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

    // Run in the background: notifications and sensors after the window closes, and at login.
    let g = widgets::Group::new(Some(t("Background")));
    g.add(&widgets::switch_row(t("Run in the background"), Some(t("Keeps HomeCtrl running after you close it and starts it when you log in, for the notifications and sensors you turned on for a server. When off, they only work while HomeCtrl is open.")), Some("system-run-symbolic"), p.run_in_background, |on| {
        prefs::update(|p| p.run_in_background = on);
        crate::notify::apply();
    }));
    col.append(&g.root);

    backup_group(win, col);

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
                if on == lock::biometric_enabled() {
                    return;
                }
                if !on {
                    lock::disable_biometric();
                    return;
                }
                let (w2, c2) = (w.clone(), c2.clone());
                crate::ui::lock::pin_request(&w, crate::ui::lock::Request::Fingerprint, move || {
                    let (w, c2, at) = (w2.clone(), c2.clone(), lock::locks());
                    w.toast(t("Touch the fingerprint sensor"));
                    rt::spawn_local(async move {
                        let ok = crate::ui::lock::verify_fingerprint_since(at).await && lock::enable_biometric(&crate::ui::lock::fingers().await.unwrap_or_default());
                        if !ok && lock::locks() == at {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        rebuild(&w, &c2);
                    });
                });
            }
        });
        // Left without the PIN: the switch shows the real state again.
        fp.connect_map(|r| r.set_active(lock::biometric_enabled()));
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

/// Save the settings to a file you pick, and restore them from one (the same file as on Android).
fn backup_group(win: &Window, col: &gtk::Box) {
    let g = widgets::Group::new(Some(t("Back up and restore"))).with_footer(t("Only HomeCtrl's settings go in the file: no servers, no sign-in, no PIN and no keys."));
    let w = win.clone();
    g.add(&widgets::button_row(t("Save settings to a file"), Some(t("Home, appearance and privacy options")), Some("homectrl-download-symbolic"), move || {
        crate::ui::lock::expect_return();
        let now = gtk::glib::DateTime::now_local().ok();
        let day = now.as_ref().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default();
        let d = gtk::FileDialog::builder().initial_name(format!("homectrl-settings-{day}.json")).modal(true).build();
        let w2 = w.clone();
        d.save(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let now = gtk::glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default();
            let text = backup::export(&prefs::load(), &now);
            // Replaces the file as a whole: a full disk never leaves half a file behind.
            let ok = file.replace_contents(text.as_bytes(), None, false, gio::FileCreateFlags::NONE, gio::Cancellable::NONE).is_ok();
            w2.toast(if ok { t("Settings saved") } else { t("Couldn't save the file") });
        });
    }));
    let (w, c2) = (win.clone(), col.clone());
    g.add(&widgets::button_row(t("Restore settings from a file"), Some(t("Shows what will be replaced first")), Some("homectrl-upload-symbolic"), move || {
        crate::ui::lock::expect_return();
        let d = gtk::FileDialog::builder().modal(true).build();
        let (w2, c3) = (w.clone(), c2.clone());
        d.open(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let size = file.query_info("standard::size", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).map(|i| i.size()).unwrap_or(i64::MAX);
            let bytes = if size > backup::MAX_BYTES { None } else { file.load_contents(gio::Cancellable::NONE).ok().map(|(b, _)| b.to_vec()) };
            match bytes.ok_or(BackupError::NotValid).and_then(|b| backup::parse(&String::from_utf8_lossy(&b))) {
                Ok(b) => restore_question(&w2, &c3, b),
                Err(BackupError::TooNew) => w2.toast(t("This file is from a newer HomeCtrl. Update the app first.")),
                Err(BackupError::NotValid) => w2.toast(t("This isn't a HomeCtrl settings file")),
            }
        });
    }));
    col.append(&g.root);
}

fn restore_question(win: &Window, col: &gtk::Box, b: backup::Backup) {
    let when: String = b.created_at.clone().unwrap_or_else(|| "?".into()).chars().take(10).collect();
    let body = f("Saved on {date}.\n\nThis replaces your Home settings and appearance.\n\nPrivacy settings can only get stricter: the file can make Lock again sooner or turn private notifications on, never the other way round. Your servers, the app lock and your PIN don't change.", &[("date", &when)]);
    let (w, c2) = (win.clone(), col.clone());
    widgets::confirm(win, t("Restore these settings?"), Some(&body), t("Restore"), false, move || {
        let p = prefs::update(|p| *p = backup::apply(&b, p));
        crate::theme::apply(p.theme_key());
        crate::theme::set_options(p.wallpaper_colour, false);
        crate::notify::apply();
        rebuild(&w, &c2);
        w.toast(t("Settings restored"));
    });
}
