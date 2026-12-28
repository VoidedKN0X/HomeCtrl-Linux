// SPDX-License-Identifier: GPL-3.0-only
//! HomeCtrl for Linux phones: a native Home Assistant client on GTK4/libadwaita, in the look of the
//! Ctrl series.

/// A test or debug hook from the environment (`HOMECTRL_TAB`, …): only in builds with the
/// `testhooks` feature (and unit tests); release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(any(test, feature = "testhooks"))]
        let v = std::env::var($name);
        #[cfg(not(any(test, feature = "testhooks")))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod api;
mod app;
mod data;
mod haptic;
#[allow(dead_code)]
mod i18n;
mod intact;
// The connection knows more than the notifications need (states, registries): kept whole.
#[allow(dead_code)]
mod live;
mod notify;
mod rt;
mod saved;
mod sensors;
// Shared with the other Ctrl apps.
#[allow(dead_code)]
mod theme;
mod ui;
mod web;
#[cfg(test)]
mod it;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started at login with --background: notifications and sensors, no window.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// The icon (and real app id); test instances use the same icon.
pub const APP_ICON: &str = "com.vknxworks.HomeCtrl";

/// HOMECTRL_TEST=1: a test instance with its own app id, settings folder and keyring items, so it
/// never talks to a running HomeCtrl or touches its data.
pub fn test_mode() -> bool {
    if !cfg!(any(test, feature = "testhooks")) {
        return false;
    }
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| crate::hook!("HOMECTRL_TEST").is_ok_and(|v| v == "1"))
}

pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.HomeCtrl.Test" } else { APP_ID }
}

pub const APP_ID: &str = "com.vknxworks.HomeCtrl";

/// Debug output with HOMECTRL_DEBUG set (never anything secret).
pub fn debug(msg: &str) {
    if crate::hook!("HOMECTRL_DEBUG").ok().is_some() {
        eprintln!("homectrl: {msg}");
    }
}

fn string_action(app: &adw::Application, name: &str, f: impl Fn(&adw::Application, String) + 'static) {
    let act = gio::SimpleAction::new(name, Some(gtk::glib::VariantTy::STRING));
    let a = app.clone();
    act.connect_activate(move |_, v| {
        if let Some(s) = v.and_then(|v| v.str().map(str::to_owned)) {
            f(&a, s);
        }
    });
    app.add_action(&act);
}


/// This program's path for desktop entries (autostart, "Open with"): the installed
/// ~/.local/bin/homectrl when it is there, otherwise the running file, never with the " (deleted)"
/// that /proc/self/exe shows while an update replaces it.
pub fn exe_path() -> String {
    let installed = gtk::glib::home_dir().join(".local/bin/homectrl");
    let cur = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let cur = cur.strip_suffix(" (deleted)").unwrap_or(&cur).to_string();
    if installed.is_file() && (cur.is_empty() || !std::path::Path::new(&cur).is_file() || cur.ends_with("/.local/bin/homectrl")) {
        return installed.to_string_lossy().to_string();
    }
    if cur.is_empty() { "homectrl".to_string() } else { cur }
}

fn main() -> gtk::glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app
    // wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?": what it started is finished before anything shows.
    data::reset::finish();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("homectrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: HomeCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() && data::lock::is_open() {
                ui::lock::lock_now();
            }
        });
        // Icons ship inside the binary, so the phone's icon theme needn't have them.
        if let Some(d) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&d).add_resource_path("/com/vknxworks/HomeCtrl/icons");
        }
        gtk::Window::set_default_icon_name(APP_ICON);
        // Test hook: HOMECTRL_TEST_FONT / CTRL_FONT_SCALE=1.25 scales every text like the phone's text size setting.
        #[cfg(feature = "testhooks")]
        ui::soak::font("HOMECTRL_TEST_FONT");
        let mut p = data::prefs::load();
        // Testing hooks: HOMECTRL_THEME=light|dark|black and HOMECTRL_WALLPAPER=0 (HomeCtrl's own lime).
        if test_mode() {
            if let Ok(th) = crate::hook!("HOMECTRL_THEME") {
                p = data::prefs::update(|p| p.theme = th.to_uppercase());
            }
            if let Ok(w) = crate::hook!("HOMECTRL_WALLPAPER") {
                p = data::prefs::update(|p| p.wallpaper_colour = w != "0");
            }
        }
        theme::init("/com/vknxworks/HomeCtrl", p.theme_key(), p.wallpaper_colour, false);
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        // A tapped notification or a desktop action: "home", "assist", "entity/<id>", …
        string_action(app, "open", |a, target| {
            activate(a, true);
            if let Some(w) = ui::window::Window::current() {
                ui::open_target(&w, &target);
            }
        });
        string_action(app, "dismiss", |_, target| notify::dismiss(&target));
        string_action(app, "push-action", |_, target| notify::push_action(&target));
        string_action(app, "open-uri", |_, uri| {
            if !notify::is_web(&uri) {
                return;
            }
            gtk::UriLauncher::new(&uri).launch(None::<&gtk::Window>, gio::Cancellable::NONE, |_| {});
        });
        app::start(app);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        let mut target = None;
        let mut i = 1;
        while i < args.len() {
            if args[i] == "--open" {
                target = args.get(i + 1).cloned();
                i += 1;
            } else if let Some(rest) = args[i].strip_prefix("homectrl://") {
                // homectrl://entity/light.kitchen and the like.
                target = Some(rest.trim_end_matches('/').to_string());
            }
            i += 1;
        }
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst) || target.is_some());
        if let (Some(t), Some(w)) = (target, ui::window::Window::current()) {
            ui::open_target(&w, &t);
        }
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool) {
    if let Some(w) = ui::window::Window::current() {
        if show {
            // Locked before it's on the screen again, not once it is.
            ui::lock::before_showing();
            w.present();
        }
        return;
    }
    if !show {
        // Started for notifications only: no window until it's asked for.
        return;
    }
    let win = ui::window::Window::new(app);
    win.start();
    win.present();
    if data::reset::take_notice() {
        ui::lock::couldnt_sign_out(&win);
    }
}
