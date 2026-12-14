// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings: a JSON file in ~/.config/homectrl (homectrl-test with HOMECTRL_TEST=1).
//! Nothing secret: tokens live sealed in servers.json, the lock's keys in lock.rs.

use std::cell::RefCell;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// "SYSTEM", "LIGHT", "DARK" or "BLACK".
    pub theme: String,
    /// The phone's accent colour as the seed of every tone, instead of HomeCtrl's lime.
    pub wallpaper_colour: bool,
    /// App lock: "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,
    /// With the app lock on, notifications leave out names and messages.
    pub private_notifications: bool,
    /// The server the window shows.
    pub active_server: String,
    /// Home tab: area filter ("" all, "fav" favourites, or an area id).
    pub home_filter: String,
    /// Assist: the conversation agent ("" = Home Assistant's default).
    pub assist_agent: String,
    /// Logbook: how many hours back.
    pub logbook_hours: u32,
    /// History graphs: hours shown.
    pub history_hours: u32,
    /// Home shows the dashboards made in Home Assistant (Lovelace) instead of HomeCtrl's own layout.
    pub use_dashboards: bool,
    /// The dashboard Home starts with, per server id: its url_path, "" for the default dashboard,
    /// "#entities" for HomeCtrl's own layout.
    pub start_dashboards: std::collections::HashMap<String, String>,
    /// Hidden entities and configuration/diagnostic entities are shown too.
    pub show_hidden: bool,
    /// "Run in the background": notifications and sensors keep going after the window closes, and
    /// HomeCtrl starts at login without a window. Off: they only run while HomeCtrl is open.
    pub run_in_background: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "SYSTEM".into(),
            wallpaper_colour: true,
            lock_timeout: "IMMEDIATELY".into(),
            private_notifications: true,
            active_server: String::new(),
            home_filter: String::new(),
            assist_agent: String::new(),
            logbook_hours: 24,
            history_hours: 24,
            use_dashboards: true,
            start_dashboards: Default::default(),
            show_hidden: false,
            run_in_background: true,
        }
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }
    /// The theme name theme.rs understands.
    pub fn theme_key(&self) -> &'static str {
        match self.theme.as_str() {
            "LIGHT" => "light",
            "DARK" => "dark",
            "BLACK" => "black",
            _ => "system",
        }
    }
    fn clamp(mut self) -> Self {
        self.logbook_hours = self.logbook_hours.clamp(1, 24 * 7);
        self.history_hours = self.history_hours.clamp(1, 24 * 7);
        self
    }
}

/// "homectrl", or "homectrl-test" for a test instance.
pub fn folder() -> &'static str {
    if crate::test_mode() { "homectrl-test" } else { "homectrl" }
}

pub fn dir() -> PathBuf {
    gtk::glib::user_config_dir().join(folder())
}

/// Pictures fetched for showing (camera snapshots, artwork); removed when the app locks.
pub fn cache_dir() -> PathBuf {
    gtk::glib::user_cache_dir().join(folder())
}

fn path() -> PathBuf {
    dir().join("settings.json")
}

thread_local! {
    static CACHE: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

/// The settings (cached per thread; any thread may call it).
pub fn load() -> Prefs {
    if let Some(p) = CACHE.try_with(|c| c.borrow().clone()).ok().flatten() {
        return p;
    }
    let p = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice::<Prefs>(&b).ok()).unwrap_or_default().clamp();
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
    p
}

/// Writes `bytes` to `path` through a temporary file, readable only by the user.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("tmp");
    let ok = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| std::io::Write::write_all(&mut f, bytes)).is_ok();
    if ok {
        let _ = std::fs::rename(&tmp, path);
    }
}

pub fn save(p: &Prefs) {
    if let Ok(j) = serde_json::to_vec_pretty(p) {
        write_private(&path(), &j);
    }
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let mut p = load();
    f(&mut p);
    let p = p.clamp();
    save(&p);
    p
}
