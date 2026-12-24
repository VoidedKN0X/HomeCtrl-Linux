// SPDX-License-Identifier: GPL-3.0-only
//! A HomeCtrl settings file ("homectrl-settings", v1), the same as on Android: Home, look and
//! privacy switches. Never servers, sign-ins, tokens, the PIN or keys: a server is added by signing
//! in on each phone. Every field is optional, so files from older or newer versions restore what
//! they can, and privacy settings only get stricter.

use serde::{Deserialize, Serialize};

use crate::data::prefs::Prefs;

pub const FORMAT: &str = "homectrl-settings";
pub const VERSION: i32 = 1;
pub const MAX_BYTES: i64 = 256 * 1024;

/// "Lock again", soonest first.
const LOCK_ORDER: [&str; 6] = ["IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1", "RESTART"];

/// Exactly what a file holds. A new setting is only saved once it is named here.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_dashboards: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_in_background: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logbook_hours: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_hours: Option<u32>,
    /// Restoring can only make it sooner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_timeout: Option<String>,
    /// Restoring can only turn it on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_notifications: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper_colour: Option<bool>,
    /// Only on Linux; Android skips it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum BackupError {
    NotValid,
    TooNew,
}

pub fn export(p: &Prefs, now: &str) -> String {
    let b = Backup {
        format: FORMAT.into(),
        version: VERSION,
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        created_at: Some(now.into()),
        use_dashboards: Some(p.use_dashboards),
        show_hidden: Some(p.show_hidden),
        run_in_background: Some(p.run_in_background),
        logbook_hours: Some(p.logbook_hours),
        history_hours: Some(p.history_hours),
        lock_timeout: Some(p.lock_timeout.clone()),
        private_notifications: Some(p.private_notifications),
        wallpaper_colour: Some(p.wallpaper_colour),
        theme: Some(p.theme.clone()),
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Backup, BackupError> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        return Err(BackupError::NotValid);
    }
    // Before the fields: a newer file may have changed what they look like.
    if v.get("version").and_then(|n| n.as_i64()).unwrap_or(1) > VERSION as i64 {
        return Err(BackupError::TooNew);
    }
    serde_json::from_value(v).map_err(|_| BackupError::NotValid)
}

/// `b` restored over `cur`: Home settings and the look are replaced (anything unknown stays as it
/// is); privacy only gets stricter: "Lock again" sooner, private notifications on.
pub fn apply(b: &Backup, cur: &Prefs) -> Prefs {
    let mut p = cur.clone();
    p.use_dashboards = b.use_dashboards.unwrap_or(p.use_dashboards);
    p.show_hidden = b.show_hidden.unwrap_or(p.show_hidden);
    p.run_in_background = b.run_in_background.unwrap_or(p.run_in_background);
    p.logbook_hours = b.logbook_hours.filter(|h| (1..=168).contains(h)).unwrap_or(p.logbook_hours);
    p.history_hours = b.history_hours.filter(|h| (1..=168).contains(h)).unwrap_or(p.history_hours);
    let rank = |k: &str| LOCK_ORDER.iter().position(|x| *x == k);
    if let Some(l) = b.lock_timeout.as_deref() {
        if rank(l).is_some_and(|n| n < rank(&cur.lock_timeout).unwrap_or(0)) {
            p.lock_timeout = l.into();
        }
    }
    p.private_notifications |= b.private_notifications == Some(true);
    p.wallpaper_colour = b.wallpaper_colour.unwrap_or(p.wallpaper_colour);
    if let Some(v) = b.theme.as_deref().filter(|v| ["SYSTEM", "LIGHT", "DARK", "BLACK"].contains(v)) {
        p.theme = v.into();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_a_server_or_sign_in_goes_in() {
        let mut p = Prefs { active_server: "srv-secret-1".into(), home_filter: "area-secret".into(), assist_agent: "agent-secret".into(), ..Prefs::default() };
        p.start_dashboards.insert("srv-secret-1".into(), "dash-secret".into());
        let text = export(&p, "2026-01-02T10:00:00+01:00");
        assert!(!text.contains("secret"), "{text}");
        // The whole list of what may be in a file: a new field has to be added here on purpose.
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["appVersion", "createdAt", "format", "historyHours", "lockTimeout", "logbookHours", "privateNotifications", "runInBackground", "showHidden", "theme", "useDashboards", "version", "wallpaperColour"]);
    }

    #[test]
    fn round_trip_keeps_what_belongs_to_this_phone() {
        let from = Prefs { theme: "BLACK".into(), wallpaper_colour: false, run_in_background: false, logbook_hours: 48, show_hidden: true, active_server: "a".into(), ..Prefs::default() };
        let cur = Prefs { active_server: "b".into(), ..Prefs::default() };
        let p = apply(&parse(&export(&from, "x")).unwrap(), &cur);
        assert_eq!(p, Prefs { active_server: "b".into(), ..from });
    }

    #[test]
    fn privacy_only_gets_stricter() {
        let file = |lock: &str, private: bool| Backup { lock_timeout: Some(lock.into()), private_notifications: Some(private), ..Backup::default() };
        let cur = Prefs { lock_timeout: "MINUTES_5".into(), private_notifications: true, ..Prefs::default() };
        assert_eq!(apply(&file("RESTART", false), &cur), cur);
        assert_eq!(apply(&file("nonsense", false), &cur), cur);
        assert_eq!(apply(&file("MINUTE_1", false), &cur).lock_timeout, "MINUTE_1");
        let open = Prefs { private_notifications: false, ..cur };
        assert!(apply(&file("RESTART", true), &open).private_notifications);
    }

    #[test]
    fn other_files() {
        for bad in ["", "{}", "[]", "null", "{\"format\":\"docctrl-settings\",\"version\":1}", "{\"format\":\"homectrl-settings\",\"showHidden\":\"yes\"}"] {
            assert_eq!(parse(bad), Err(BackupError::NotValid), "{bad}");
        }
        assert_eq!(parse("{\"format\":\"homectrl-settings\",\"version\":2,\"theme\":{}}"), Err(BackupError::TooNew));
        // As Android writes it, with switches this phone doesn't have.
        let b = parse("{\"format\":\"homectrl-settings\",\"version\":1,\"hideRecents\":true,\"reduceTransparency\":false,\"historyHours\":900,\"theme\":\"PINK\"}").unwrap();
        assert_eq!(apply(&b, &Prefs::default()), Prefs::default());
    }
}
