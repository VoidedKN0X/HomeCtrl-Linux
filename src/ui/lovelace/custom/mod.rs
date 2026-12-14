// SPDX-License-Identifier: GPL-3.0-only
//! Native versions of the custom cards HomeCtrl knows (JavaScript add-ons in Home Assistant's
//! web interface, redrawn here in the Ctrl look with their options and behaviour):
//! - the Bambu Lab cards of ha-bambulab (greghesp/ha-bambulab-cards): print status, print
//!   control, AMS, AMS graphic, AMS gauge, spool, error, skip objects and filament inventory;
//! - the Chromecast with Google TV remote (schilea/ccwgtv-remote-card) and the Android TV /
//!   universal remote card (Nerwyn/android-tv-card);
//! - the vacuum map card (PiotrMachowski/lovelace-xiaomi-vacuum-map-card), with its Dreame
//!   (Tasshack/dreame-vacuum) and other platforms' templates.
//!
//! Other custom cards keep the tidy placeholder with their entities.

pub mod bambu;
pub mod remote;
pub mod vacuum;

use std::rc::Rc;

use gtk::prelude::*;
use serde_json::{Value, json};

use super::Ctx;
use super::action;

/// A custom card drawn natively, or None (the placeholder then).
pub fn card(ctx: &Rc<Ctx>, cfg: &Value) -> Option<gtk::Widget> {
    let kind = cfg["type"].as_str()?.strip_prefix("custom:")?;
    match kind {
        k if k.starts_with("ha-bambulab-") => bambu::card(ctx, cfg, &k["ha-bambulab-".len()..]),
        "ccwgtv-remote-card" => Some(remote::ccwgtv(ctx, cfg)),
        "android-tv-card" | "universal-remote-card" => Some(remote::universal(ctx, cfg)),
        "xiaomi-vacuum-map-card" | "dreame-vacuum-card" => Some(vacuum::map_card(ctx, cfg)),
        _ => None,
    }
}

/// Whether HomeCtrl draws this custom card itself.
pub fn known(cfg: &Value) -> bool {
    cfg["type"].as_str().and_then(|t| t.strip_prefix("custom:")).is_some_and(|k| {
        matches!(k, "ccwgtv-remote-card" | "android-tv-card" | "universal-remote-card" | "xiaomi-vacuum-map-card" | "dreame-vacuum-card") || bambu::KINDS.iter().any(|b| k == format!("ha-bambulab-{b}"))
    })
}

/// Calls a service like a card's perform-action (with the haptic tick and any error as a toast).
pub fn service(ctx: &Rc<Ctx>, domain_service: &str, data: Value) {
    action::run(ctx, &json!({"action": "perform-action", "perform_action": domain_service, "data": data}), None);
}

/// Opens an entity's details (more-info).
pub fn more_info(ctx: &Rc<Ctx>, id: &str) {
    action::run(ctx, &json!({"action": "more-info"}), Some(id));
}

/// A tap on `w` runs `f`.
pub fn on_tap(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let g = gtk::GestureClick::new();
    g.connect_released(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        f();
    });
    w.add_controller(g);
    w.set_cursor_from_name(Some("pointer"));
}

/// Parses "#RRGGBB" or "#RRGGBBAA" into (r, g, b, a) 0..1.
pub fn rgba(hex: &str) -> Option<(f64, f64, f64, f64)> {
    let h = hex.trim().trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|v| v as f64 / 255.0);
    match h.len() {
        6 => Some((p(0)?, p(2)?, p(4)?, 1.0)),
        8 => Some((p(0)?, p(2)?, p(4)?, p(6)?)),
        3 => {
            let q = |i: usize| u8::from_str_radix(&h[i..i + 1].repeat(2), 16).ok().map(|v| v as f64 / 255.0);
            Some((q(0)?, q(1)?, q(2)?, 1.0))
        }
        _ => None,
    }
}

/// Rounded rectangle path.
pub fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
    cr.close_path();
}

/// The colour text uses on a background of `hex` (black on light, white on dark), as the cards do.
pub fn contrast(hex: &str) -> &'static str {
    match rgba(hex) {
        Some((r, g, b, _)) if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5 => "#000000",
        _ => "#FFFFFF",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(rgba("#FF0000"), Some((1.0, 0.0, 0.0, 1.0)));
        assert_eq!(rgba("#00000000").map(|c| c.3), Some(0.0));
        assert_eq!(contrast("#FFFFFF"), "#000000");
        assert_eq!(contrast("#1F79E5"), "#FFFFFF");
        assert!(known(&json!({"type": "custom:ha-bambulab-ams-card"})));
        assert!(known(&json!({"type": "custom:android-tv-card"})));
        assert!(!known(&json!({"type": "custom:mushroom-light-card"})));
    }
}
