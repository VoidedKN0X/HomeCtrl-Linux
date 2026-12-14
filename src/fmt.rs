// SPDX-License-Identifier: GPL-3.0-only
//! Times in the phone's time zone and language.

use gtk::glib;

use crate::i18n::{f, p, t};

fn local(ts: f64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ts as i64).ok()
}

pub fn now() -> f64 {
    glib::real_time() as f64 / 1e6
}

/// "14:05".
pub fn clock(ts: f64) -> String {
    local(ts).and_then(|d| d.format("%H:%M").ok()).map(|s| s.to_string()).unwrap_or_default()
}

/// "14 Dec" style short date, in the phone's language.
pub fn day(ts: f64) -> String {
    let Some(d) = local(ts) else { return String::new() };
    let today = glib::DateTime::now_local().ok();
    let same = |a: &glib::DateTime, b: &glib::DateTime| a.year() == b.year() && a.day_of_year() == b.day_of_year();
    if let Some(n) = &today {
        if same(&d, n) {
            return t("Today").into();
        }
        if let Ok(y) = n.add_days(-1) {
            if same(&d, &y) {
                return t("Yesterday").into();
            }
        }
    }
    format!("{} {}", d.day_of_month(), month(d.month()))
}

fn month(m: i32) -> &'static str {
    match m {
        1 => t("Jan"),
        2 => t("Feb"),
        3 => t("Mar"),
        4 => t("Apr"),
        5 => t("May"),
        6 => t("Jun"),
        7 => t("Jul"),
        8 => t("Aug"),
        9 => t("Sep"),
        10 => t("Oct"),
        11 => t("Nov"),
        _ => t("Dec"),
    }
}

/// "Just now", "5 min ago", "3 h ago", "Yesterday 18:02", "12 Dec 09:30"; future times likewise.
pub fn relative(ts: f64) -> String {
    let d = now() - ts;
    if d.abs() < 60.0 {
        return t("Just now").into();
    }
    if d > 0.0 && d < 3600.0 {
        return f("{n} min ago", &[("n", &((d / 60.0) as i64))]);
    }
    if d > 0.0 && d < 6.0 * 3600.0 {
        return f("{n} h ago", &[("n", &((d / 3600.0) as i64))]);
    }
    if d < 0.0 && -d < 3600.0 {
        return f("in {n} min", &[("n", &((-d / 60.0).ceil() as i64))]);
    }
    format!("{} {}", day(ts), clock(ts))
}

/// "2 h 05 min", "45 s".
pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0) as i64;
    if s < 60 {
        return p("{n} second", "{n} seconds", s, &[]);
    }
    if s < 3600 {
        return format!("{} min", s / 60);
    }
    format!("{} h {:02} min", s / 3600, s % 3600 / 60)
}
