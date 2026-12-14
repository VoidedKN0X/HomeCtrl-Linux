// SPDX-License-Identifier: GPL-3.0-only
//! The Bambu Lab cards (ha-bambulab-cards by Greg Hesp and contributors, ISC), redrawn natively:
//! they find a printer's or AMS's entities by the integration's translation keys on the device
//! (`printer:`, `ams:`, `spool:` device ids; "MOCK" picks the first one), like the cards do, so
//! renamed entities still work. Card types (without "custom:ha-bambulab-"):
//! print_status-card (graphic, simple and minimal styles), print_control-card, ams-card,
//! ams-graphic-card, ams-gauge-card, spool-card, error-card, skip_objects-card and
//! filament-inventory-card.

use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use super::super::cards::{entity, entity_picture, frame, label};
use super::super::fit::Fit;
use super::super::{Ctx, follow, look};
use super::{contrast, more_info, on_tap, rgba, rounded, service};
use crate::i18n::{f, t};
use crate::live::{self, Conn};
use crate::model;
use crate::rt;
use crate::ui::widgets;

pub const KINDS: &[&str] = &["print_status-card", "print_control-card", "ams-card", "ams-graphic-card", "ams-gauge-card", "spool-card", "error-card", "skip_objects-card", "filament-inventory-card"];

const PRINTER_MODELS: &[&str] = &["A1", "A1 MINI", "A1MINI", "A2L", "H2C", "H2D", "H2DPRO", "H2S", "H3C", "P1P", "P1S", "P2S", "P3C", "X1C", "X1E", "X2D"];
const AMS_MODELS: &[&str] = &["AMS", "AMS LITE", "AMS 2 PRO", "AMS 3H", "AMS 3P", "AMS HT"];

pub fn card(ctx: &Rc<Ctx>, cfg: &Value, kind: &str) -> Option<gtk::Widget> {
    Some(match kind {
        "print_status-card" => print_status(ctx, cfg),
        "print_control-card" => print_control(ctx, cfg),
        "ams-card" => ams(ctx, cfg, Style::Vector),
        "ams-graphic-card" => ams(ctx, cfg, Style::Graphic),
        "ams-gauge-card" => ams(ctx, cfg, Style::Gauge),
        "spool-card" => spool_card(ctx, cfg),
        "error-card" => error_card(ctx, cfg),
        "skip_objects-card" => skip_card(ctx, cfg),
        "filament-inventory-card" => inventory(ctx, cfg),
        _ => return None,
    })
}

// ---------------------------------------------------------------- finding the entities

fn model_of(c: &Conn, dev: &str) -> String {
    c.device_info.borrow().get(dev).and_then(|d| d["model"].as_str().map(|m| m.to_uppercase())).unwrap_or_default()
}

/// The device a card is set up for; "MOCK" (the card picker's stub) picks the first printer or AMS.
fn device(c: &Conn, id: Option<&str>, printer: bool) -> Option<String> {
    let id = id.filter(|i| !i.is_empty())?;
    if id != "MOCK" {
        return c.device_info.borrow().contains_key(id).then(|| id.to_string());
    }
    let info = c.device_info.borrow();
    let mut all: Vec<(&String, &Value)> = info.iter().filter(|(_, d)| d["manufacturer"] == "Bambu Lab").collect();
    all.sort_by_key(|(k, _)| (*k).clone());
    let models = if printer { PRINTER_MODELS } else { AMS_MODELS };
    all.into_iter().find(|(_, d)| d["model"].as_str().is_some_and(|m| models.contains(&m.to_uppercase().as_str()))).map(|(k, _)| k.clone())
}

/// The device's entities by translation key ("print_progress", "tray_2" for the tray with slot 2,
/// "camera|camera" for a key of a domain), as getBambuDeviceEntities finds them.
fn entities(c: &Conn, dev: &str, keys: &[&str]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let reg = c.registry.borrow();
    let states = c.entities.borrow();
    let mut ids: Vec<&String> = reg.keys().collect();
    ids.sort();
    for id in ids {
        let r = &reg[id];
        if r.device_id.as_deref() != Some(dev) {
            continue;
        }
        let tk = r.translation_key.as_deref().unwrap_or("");
        for key in keys {
            match r.platform.as_deref() {
                Some("bambu_lab") => {
                    if let Some((domain, name)) = key.split_once('|') {
                        if id.starts_with(domain) && tk == name {
                            out.insert(name.to_string(), id.clone());
                        }
                    } else if tk == *key {
                        out.insert(key.to_string(), id.clone());
                    } else if let Some((base, n)) = key.rsplit_once('_').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty()) {
                        if tk == base && states.get(id).is_some_and(|e| e.attr("slot").as_i64().map(|s| s.to_string()).or(e.attr("slot").as_str().map(str::to_owned)).as_deref() == Some(n)) {
                            out.insert(key.to_string(), id.clone());
                        }
                    }
                }
                // Printers set up through Node-RED: entity ids ending in the key.
                Some("mqtt") if id.ends_with(key.trim_start_matches('^')) => {
                    out.insert(key.to_string(), id.clone());
                }
                _ => {}
            }
        }
    }
    out
}

fn available(id: Option<&String>) -> Option<live::Entity> {
    entity(id?).filter(|e| !e.unavailable())
}

/// A button entity that can be pressed (buttons are "unknown" until first pressed).
fn pressable(id: Option<&String>) -> bool {
    entity_opt(id).is_some_and(|e| e.state != "unavailable")
}

fn entity_opt(id: Option<&String>) -> Option<live::Entity> {
    entity(id?)
}

/// A state as the cards show it: Home Assistant's words, capitalised ("Standard").
fn words(e: &live::Entity) -> String {
    model::capitalise(&model::state_text(e).replace('_', " "))
}

fn num(e: &live::Entity) -> Option<f64> {
    e.state.parse::<f64>().ok()
}

/// Minutes as the cards show a duration: "1h 23m", "45m", "2d 3h 5m".
pub fn minutes_text(m: f64) -> String {
    let m = m.max(0.0).round() as i64;
    let (d, h, mm) = (m / 1440, (m / 60) % 24, m % 60);
    let mut s = String::new();
    if d > 0 {
        s += &format!("{d}d ");
    }
    if h > 0 {
        s += &format!("{h}h ");
    }
    s += &format!("{mm}m");
    s
}

/// A duration entity in minutes (whatever unit it reports).
fn as_minutes(e: &live::Entity) -> Option<f64> {
    let v = num(e)?;
    Some(match e.attr_str("unit_of_measurement").unwrap_or("min") {
        "s" => v / 60.0,
        "h" => v * 60.0,
        "d" => v * 1440.0,
        _ => v,
    })
}

/// The end time ("18:59") while printing.
fn end_time(ents: &HashMap<String, String>) -> Option<String> {
    if available(ents.get("print_status")).map(|e| e.state) != Some("running".into()) {
        return None;
    }
    let e = available(ents.get("end_time"))?;
    let dt = glib::DateTime::from_iso8601(&e.state, None).ok()?.to_local().ok()?;
    dt.format("%H:%M").ok().map(|s| s.to_string())
}

fn state_words(e: &live::Entity) -> String {
    words(e)
}

fn chip(text: &str, icon: Option<&str>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 3);
    b.add_css_class("bambu-chip");
    if let Some(i) = icon.and_then(look::mdi) {
        b.append(&gtk::Image::builder().icon_name(i).pixel_size(16).build());
    }
    if !text.is_empty() {
        b.append(&gtk::Label::new(Some(text)));
    }
    b.set_halign(gtk::Align::Center);
    b.set_valign(gtk::Align::Center);
    b
}

fn unavailable(text: &str) -> gtk::Widget {
    let b = frame();
    b.add_css_class("bambu-card");
    b.append(&widgets::label(text, &["dim-label"]));
    b.upcast()
}

/// A card that rebuilds its insides whenever one of its entities (or the registry) changes.
fn live_card(root: &gtk::Box, ids: Vec<String>, build: impl Fn(&gtk::Box) + 'static) {
    let (r, last) = (root.clone(), std::cell::RefCell::new(String::new()));
    follow(root, ids.clone(), move || {
        // Only when something it shows changed (states arrive for every entity).
        let sig = live::active().map(|c| ids.iter().map(|i| c.entity(i).map(|e| format!("{}{:?}", e.state, e.attrs)).unwrap_or_default()).collect::<Vec<_>>().join("|")).unwrap_or_default();
        if *last.borrow() == sig && r.first_child().is_some() {
            return;
        }
        last.replace(sig);
        widgets::clear(&r);
        build(&r);
    });
}

// ---------------------------------------------------------------- print status

const PRINTER_KEYS: &[&str] = &[
    "aux_fan", "aux_fan_speed", "bed_temp", "camera|camera", "chamber_fan", "chamber_fan_speed", "chamber_light", "chamber_temp", "target_chamber_temp", "cooling_fan", "cooling_fan_speed", "cover_image", "current_layer", "developer_lan_mode", "door_open", "end_time", "exhaust_fan", "exhaust_fan_speed", "humidity", "mqtt_encryption", "nozzle_temp", "part_fan", "part_fan_speed", "pause", "pick_image", "power", "print_progress", "print_status", "printable_objects", "printing_speed", "remaining_time", "resume", "right_aux_fan", "right_aux_fan_speed", "skipped_objects", "speed_profile", "stage", "stop", "target_bed_temp", "target_bed_temperature", "target_nozzle_temp", "target_nozzle_temperature", "total_layers", "active_tray", "hms_errors", "print_error", "printer_name", "image|p1p_camera", "subtask_name",
];

/// Where the graphic style puts each value on the printer, per model (x and y in % of the
/// picture; the cover image's height in %), from the card's tables.
fn layout(model: &str) -> Vec<(&'static str, f64, f64, f64)> {
    let a1 = vec![("power", 95.0, 9.0, 0.0), ("chamber_light", 46.0, 30.0, 0.0), ("nozzle_temp", 46.0, 42.0, 0.0), ("cover_image", 46.0, 60.0, 42.0), ("bed_temp", 46.0, 81.0, 0.0), ("print_progress", 85.0, 81.0, 0.0), ("remaining_time", 85.0, 85.0, 0.0), ("stage", 46.0, 92.5, 0.0), ("end_time", 85.0, 94.5, 0.0), ("second_light", 62.0, 30.0, 0.0), ("power_usage", 85.0, 70.0, 0.0)];
    let mini = vec![("power", 95.0, 9.0, 0.0), ("chamber_light", 88.0, 29.0, 0.0), ("nozzle_temp", 41.0, 38.0, 0.0), ("cover_image", 41.0, 59.0, 42.0), ("bed_temp", 41.0, 80.0, 0.0), ("print_progress", 74.0, 89.0, 0.0), ("remaining_time", 74.0, 93.0, 0.0), ("stage", 41.0, 93.0, 0.0), ("end_time", 74.0, 79.0, 0.0), ("second_light", 88.0, 40.0, 0.0), ("power_usage", 74.0, 69.0, 0.0)];
    let enclosed = vec![
        ("power", 95.5, 10.0, 0.0), ("print_progress", 29.0, 6.0, 0.0), ("remaining_time", 29.0, 11.0, 0.0), ("end_time", 57.0, 11.0, 0.0), ("chamber_light", 13.0, 24.0, 0.0),
        ("chamber_fan_speed", 86.0, 24.0, 0.0), ("nozzle_temp", 50.0, 31.0, 0.0), ("chamber_temp", 86.0, 33.0, 0.0), ("second_light", 13.0, 35.0, 0.0), ("humidity", 86.0, 42.0, 0.0),
        ("aux_fan_speed", 13.0, 60.0, 0.0), ("cover_image", 50.0, 60.0, 50.0), ("door_open", 86.0, 60.0, 0.0), ("power_usage", 13.0, 85.0, 0.0), ("bed_temp", 50.0, 88.0, 0.0), ("stage", 50.0, 95.0, 0.0),
    ];
    match model {
        "A1" | "A2L" => a1,
        "A1 MINI" | "A1MINI" => mini,
        _ => enclosed,
    }
}

fn open_frame(model: &str) -> bool {
    matches!(model, "A1" | "A1 MINI" | "A1MINI" | "A2L" | "P1P")
}

/// The printer, drawn in the Ctrl look: the frame, the chamber window, the toolhead and the bed.
fn draw_printer(cr: &gtk::cairo::Context, w: f64, h: f64, open: bool, dark: bool) {
    let (body, inner, line) = if dark { ((0.20, 0.21, 0.23), (0.06, 0.06, 0.07), (0.42, 0.43, 0.46)) } else { ((0.83, 0.84, 0.86), (0.93, 0.94, 0.95), (0.55, 0.56, 0.58)) };
    let s = w.min(h);
    if open {
        // An open-frame printer: base, gantry and bed.
        cr.set_source_rgb(body.0, body.1, body.2);
        rounded(cr, w * 0.08, h * 0.86, w * 0.84, h * 0.1, s * 0.03);
        let _ = cr.fill();
        rounded(cr, w * 0.1, h * 0.14, w * 0.06, h * 0.74, s * 0.02);
        let _ = cr.fill();
        rounded(cr, w * 0.1, h * 0.14, w * 0.8, h * 0.05, s * 0.02);
        let _ = cr.fill();
    } else {
        cr.set_source_rgb(body.0, body.1, body.2);
        rounded(cr, w * 0.04, h * 0.02, w * 0.92, h * 0.94, s * 0.05);
        let _ = cr.fill();
        cr.set_source_rgb(inner.0, inner.1, inner.2);
        rounded(cr, w * 0.1, h * 0.18, w * 0.8, h * 0.72, s * 0.025);
        let _ = cr.fill();
        // The screen at the top left.
        cr.set_source_rgb(0.02, 0.02, 0.03);
        rounded(cr, w * 0.16, h * 0.03, w * 0.26, h * 0.12, s * 0.02);
        let _ = cr.fill();
    }
    // Rods, toolhead and bed.
    cr.set_source_rgb(line.0, line.1, line.2);
    cr.set_line_width((s * 0.008).max(1.0));
    for x in [0.2, 0.8] {
        cr.move_to(w * x, h * 0.2);
        cr.line_to(w * x, h * 0.86);
    }
    cr.move_to(w * 0.14, h * 0.27);
    cr.line_to(w * 0.86, h * 0.27);
    let _ = cr.stroke();
    rounded(cr, w * 0.44, h * 0.235, w * 0.12, h * 0.08, s * 0.015);
    let _ = cr.fill();
    rounded(cr, w * 0.16, h * 0.83, w * 0.68, h * 0.025, s * 0.01);
    let _ = cr.fill();
}

fn print_status(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("Printer not available")) };
    let Some(dev) = device(&c, cfg["printer"].as_str(), true) else { return unavailable(t("Printer not available")) };
    let mut ents = entities(&c, &dev, PRINTER_KEYS);
    // The card's own entities instead of the printer's.
    for (key, opt) in [("chamber_temp", "custom_temperature"), ("humidity", "custom_humidity"), ("chamber_light", "custom_light"), ("power", "custom_power"), ("camera", "custom_camera"), ("second_light", "custom_light_2"), ("power_usage", "custom_power_usage")] {
        if let Some(id) = cfg[opt].as_str().filter(|i| !i.is_empty() && entity(i).is_some()) {
            ents.insert(key.to_string(), id.to_string());
        }
    }
    let model = model_of(&c, &dev);
    let ids: Vec<String> = ents.values().cloned().collect();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let style = cfg["style"].as_str().unwrap_or("graphic").to_string();
    let (ctx, cfg) = (ctx.clone(), cfg.clone());
    let ents = Rc::new(ents);
    live_card(&root, ids, move |r| {
        let w = match style.as_str() {
            "simple" => status_simple(&ctx, &cfg, &dev, &ents),
            "minimal" => status_minimal(&ctx, &cfg, &ents),
            _ => status_graphic(&ctx, &cfg, &model, &ents),
        };
        r.append(&w);
    });
    root.upcast()
}

fn temp_text(e: &live::Entity) -> String {
    num(e).map(|v| format!("{}°", v.round())).unwrap_or_default()
}

fn status_graphic(ctx: &Rc<Ctx>, cfg: &Value, model: &str, ents: &Rc<HashMap<String, String>>) -> gtk::Widget {
    let card = frame();
    card.add_css_class("bambu-card");
    card.add_css_class("bambu-status");
    let ov = gtk::Overlay::new();
    let da = gtk::DrawingArea::new();
    let open = open_frame(model);
    da.set_draw_func(move |a, cr, w, h| {
        draw_printer(cr, w as f64, h as f64, open, adw::StyleManager::default().is_dark());
        let _ = a;
    });
    ov.set_child(Some(&da));
    let place = |w: &gtk::Widget, x: f64, y: f64, hpct: f64| {
        w.set_widget_name(&format!("{x},{y},{hpct}"));
        ov.add_overlay(w);
    };
    for (key, x, y, hp) in layout(model) {
        let e = available(ents.get(key));
        let Some(e) = e else { continue };
        let w: Option<gtk::Widget> = match key {
            "print_progress" => num(&e).map(|v| chip(&format!("{}%", v.round()), None).upcast()),
            "remaining_time" => as_minutes(&e).map(|m| chip(&minutes_text(m), None).upcast()),
            "end_time" => {
                if cfg["show_end_time"].as_bool() == Some(false) {
                    None
                } else {
                    end_time(ents).map(|t| chip(&t, None).upcast())
                }
            }
            "chamber_fan_speed" | "aux_fan_speed" => {
                let ch = chip(&format!("{}%", e.state), Some("mdi:fan"));
                if e.state != "0" {
                    ch.add_css_class("cool");
                }
                let target = ents.get(key.trim_end_matches("_speed")).cloned().unwrap_or(e.id.clone());
                let ctx2 = ctx.clone();
                on_tap(&ch, move || more_info(&ctx2, &target));
                Some(ch.upcast())
            }
            "nozzle_temp" | "bed_temp" | "chamber_temp" => {
                let ch = chip(&temp_text(&e), None);
                let target_key = match key {
                    "nozzle_temp" => Some("target_nozzle_temp"),
                    "bed_temp" => Some("target_bed_temp"),
                    _ => None,
                };
                if target_key.and_then(|k| available(ents.get(k))).is_some_and(|t| num(&t).unwrap_or(0.0) != 0.0) {
                    ch.add_css_class("hot");
                }
                let click = match key {
                    "nozzle_temp" => ents.get("target_nozzle_temperature"),
                    "bed_temp" => ents.get("target_bed_temperature"),
                    _ => None,
                }
                .filter(|i| available(Some(i)).is_some())
                .cloned()
                .unwrap_or(e.id.clone());
                let ctx2 = ctx.clone();
                on_tap(&ch, move || more_info(&ctx2, &click));
                Some(ch.upcast())
            }
            "chamber_light" | "second_light" => {
                let ch = chip("", Some(if key == "chamber_light" { "mdi:lightbulb-outline" } else { "mdi:lamp" }));
                if e.state == "on" {
                    ch.add_css_class("lit");
                }
                let (ctx2, id) = (ctx.clone(), e.id.clone());
                on_tap(&ch, move || super::super::action::toggle(&ctx2, &id));
                Some(ch.upcast())
            }
            "humidity" => {
                let ch = chip(&model::state_text(&e), Some("mdi:water-percent"));
                let (ctx2, id) = (ctx.clone(), e.id.clone());
                on_tap(&ch, move || more_info(&ctx2, &id));
                Some(ch.upcast())
            }
            "power" => {
                let ch = chip("", Some("mdi:power"));
                ch.add_css_class(if e.state == "on" { "power-on" } else { "power-off" });
                let (ctx2, id) = (ctx.clone(), e.id.clone());
                on_tap(&ch, move || more_info(&ctx2, &id));
                Some(ch.upcast())
            }
            "power_usage" => {
                let ch = chip(&model::state_text(&e), Some("mdi:flash"));
                let (ctx2, id) = (ctx.clone(), e.id.clone());
                on_tap(&ch, move || more_info(&ctx2, &id));
                Some(ch.upcast())
            }
            "door_open" => {
                let ch = chip("", Some(if e.state == "on" || e.state == "open" { "mdi:door-open" } else { "mdi:door-closed" }));
                let (ctx2, id) = (ctx.clone(), e.id.clone());
                on_tap(&ch, move || more_info(&ctx2, &id));
                Some(ch.upcast())
            }
            "cover_image" => {
                let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
                entity_picture(&pic, &e.id);
                Some(pic.upcast())
            }
            "stage" => Some(chip(&state_words(&e), None).upcast()),
            _ => None,
        };
        if let Some(w) = w {
            place(&w, x, y, hp);
        }
    }
    ov.connect_get_child_position(|ov, w| {
        let parts: Vec<f64> = w.widget_name().split(',').filter_map(|p| p.parse().ok()).collect();
        let [x, y, hp] = parts[..] else { return None };
        let (ow, oh) = (ov.width() as f64, ov.height() as f64);
        let (cw, ch) = if hp > 0.0 {
            let h = oh * hp / 100.0;
            (h, h)
        } else {
            let (_, nw, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
            let (_, nh, _, _) = w.measure(gtk::Orientation::Vertical, nw);
            (nw as f64, nh as f64)
        };
        let left = (ow * x / 100.0 - cw / 2.0).clamp(0.0, (ow - cw).max(0.0));
        let top = (oh * y / 100.0 - ch / 2.0).clamp(0.0, (oh - ch).max(0.0));
        Some(gtk::gdk::Rectangle::new(left as i32, top as i32, cw as i32, ch as i32))
    });
    card.append(&Fit::aspect(&ov, if open_frame(model) { 1.0 } else { 1.12 }));
    card.upcast()
}

fn progress_bar(frac: f64) -> gtk::ProgressBar {
    let p = gtk::ProgressBar::new();
    p.set_fraction(frac.clamp(0.0, 1.0));
    p.add_css_class("bambu-progress");
    p
}

/// "42% · 118/281" and "-1h 23m (18:59)", as the simple style's progress line.
fn progress_texts(cfg: &Value, ents: &HashMap<String, String>) -> (f64, String, String) {
    let pct = available(ents.get("print_progress")).and_then(|e| num(&e)).unwrap_or(0.0);
    let mut left = format!("{}%", pct.round());
    if let (Some(a), Some(b)) = (available(ents.get("current_layer")), available(ents.get("total_layers"))) {
        left = format!("{left} · {}/{}", a.state, b.state);
    }
    let mut right = available(ents.get("remaining_time")).and_then(|e| as_minutes(&e)).map(|m| format!("-{}", minutes_text(m))).unwrap_or_default();
    if cfg["show_end_time"].as_bool() != Some(false) {
        if let Some(e) = end_time(ents) {
            right = format!("{right} ({e})");
        }
    }
    (pct / 100.0, left, right)
}

fn status_simple(ctx: &Rc<Ctx>, cfg: &Value, dev: &str, ents: &Rc<HashMap<String, String>>) -> gtk::Widget {
    let card = frame();
    card.add_css_class("bambu-card");
    card.add_css_class("bambu-simple");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let left = gtk::Box::new(gtk::Orientation::Vertical, 6);
    left.set_hexpand(true);
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
    pic.add_css_class("bambu-cover");
    // The camera when asked for (or when there's no cover image), else the model's cover.
    let cam = ents.get("camera").or(ents.get("p1p_camera")).filter(|i| available(Some(i)).is_some()).cloned();
    match (ents.get("cover_image").filter(|i| available(Some(i)).is_some()), &cam) {
        (Some(cover), _) => entity_picture(&pic, cover),
        (None, Some(camid)) => crate::ui::camera::keep_fresh(&pic, camid, 5),
        _ => {}
    }
    left.append(&Fit::aspect(&pic, 0.8));
    let (frac, l, r) = progress_texts(cfg, ents);
    left.append(&progress_bar(frac));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let ll = label(&l, &["meta"]);
    ll.set_hexpand(true);
    line.append(&ll);
    line.append(&label(&r, &["meta"]));
    left.append(&line);
    top.append(&left);
    // The temperatures and fan on the right, as on the printer's screen.
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.add_css_class("bambu-side");
    col.set_size_request(86, -1);
    let row = |icon: &str, target: Option<String>, value: String, click: Option<String>| {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        if let Some(i) = look::mdi(icon) {
            head.append(&gtk::Image::builder().icon_name(i).pixel_size(14).build());
        }
        if let Some(t) = target {
            head.append(&label(&t, &["meta"]));
        }
        b.append(&head);
        b.append(&label(&value, &["bambu-side-value"]));
        if let Some(id) = click {
            let ctx = ctx.clone();
            on_tap(&b, move || more_info(&ctx, &id));
        }
        col.append(&b);
    };
    let temp = |k: &str| available(ents.get(k)).and_then(|e| num(&e)).map(|v| format!("{}°C", v.round()));
    row("mdi:printer-3d-nozzle", temp("target_nozzle_temp"), temp("nozzle_temp").unwrap_or("—".into()), ents.get("target_nozzle_temperature").or(ents.get("nozzle_temp")).cloned());
    row("mdi:radiator", temp("target_bed_temp"), temp("bed_temp").unwrap_or("—".into()), ents.get("target_bed_temperature").or(ents.get("bed_temp")).cloned());
    let speed = available(ents.get("printing_speed")).map(|e| words(&e)).or(available(ents.get("speed_profile")).map(|e| words(&e))).unwrap_or_default();
    row("mdi:speedometer", None, speed, ents.get("printing_speed").cloned());
    let fan = available(ents.get("cooling_fan_speed")).map(|e| format!("{}%", e.state)).unwrap_or("—".into());
    row("mdi:fan", None, fan, ents.get("cooling_fan").cloned());
    top.append(&col);
    card.append(&top);
    if cfg["hide_controls"].as_bool() != Some(true) {
        card.append(&control_buttons(ctx, dev, ents, true));
    }
    card.upcast()
}

fn status_minimal(ctx: &Rc<Ctx>, cfg: &Value, ents: &Rc<HashMap<String, String>>) -> gtk::Widget {
    let card = frame();
    card.add_css_class("bambu-card");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let cover = (cfg["show_cover"].as_bool() != Some(false)).then(|| {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
        if let Some(id) = ents.get("cover_image").filter(|i| available(Some(i)).is_some()) {
            entity_picture(&pic, id);
        }
        pic.set_size_request(56, 56);
        pic.add_css_class("bambu-cover");
        pic
    });
    let camera = (cfg["show_camera_feed"].as_bool() == Some(true)).then(|| ents.get("camera").or(ents.get("p1p_camera")).cloned()).flatten().map(|id| {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
        crate::ui::camera::keep_fresh(&pic, &id, 5);
        pic.set_size_request(96, 56);
        pic.add_css_class("bambu-cover");
        pic
    });
    let mid = gtk::Box::new(gtk::Orientation::Vertical, 4);
    mid.set_hexpand(true);
    mid.set_valign(gtk::Align::Center);
    if cfg["show_printer_name"].as_bool() != Some(false) {
        let name = available(ents.get("printer_name")).map(|e| e.state).unwrap_or_default();
        if !name.is_empty() {
            mid.append(&label(&name, &["tile-name"]));
        }
    }
    let (frac, _, _) = progress_texts(cfg, ents);
    mid.append(&progress_bar(frac));
    let mut parts = vec![];
    if cfg["show_percentage"].as_bool() == Some(true) {
        parts.push(format!("{}%", (frac * 100.0).round()));
    }
    if let Some(e) = available(ents.get("stage")) {
        parts.push(state_words(&e));
    }
    if let Some(m) = available(ents.get("remaining_time")).and_then(|e| as_minutes(&e)).filter(|m| *m > 0.0) {
        parts.push(f("{time} left", &[("time", &minutes_text(m))]));
    }
    if cfg["show_end_time"].as_bool() == Some(true) {
        if let Some(e) = end_time(ents) {
            parts.push(e);
        }
    }
    mid.append(&label(&parts.join(" · "), &["meta"]));
    let cover_right = cfg["cover_position"] == "right";
    let camera_left = cfg["camera_position"] == "left";
    if let (Some(p), false) = (&cover, cover_right) {
        row.append(p);
    }
    if let (Some(p), true) = (&camera, camera_left) {
        row.append(p);
    }
    row.append(&mid);
    if let (Some(p), true) = (&cover, cover_right) {
        row.append(p);
    }
    if let (Some(p), false) = (&camera, camera_left) {
        row.append(p);
    }
    card.append(&row);
    if let Some(id) = ents.get("print_progress").cloned() {
        let ctx = ctx.clone();
        on_tap(&card, move || more_info(&ctx, &id));
    }
    card.upcast()
}

// ---------------------------------------------------------------- print control

fn skip_possible(ents: &HashMap<String, String>) -> bool {
    let n = available(ents.get("printable_objects")).map(|e| e.attr("objects").as_object().map(|o| o.len()).unwrap_or(0)).unwrap_or(0);
    let pick = ents.get("pick_image").and_then(|i| entity(i)).is_some();
    let encrypted = available(ents.get("mqtt_encryption")).is_some_and(|e| e.state == "on");
    let lan = available(ents.get("developer_lan_mode")).is_some_and(|e| e.state == "on");
    pick && (2..=64).contains(&n) && (!encrypted || lan)
}

fn press(ctx: &Rc<Ctx>, id: &str) {
    service(ctx, "button.press", json!({"entity_id": id}));
}

/// Pause, resume and stop (and skip objects), as the print control card has them; `light` adds
/// the chamber light first (the simple status style).
fn control_buttons(ctx: &Rc<Ctx>, dev: &str, ents: &Rc<HashMap<String, String>>, light: bool) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("bambu-buttons");
    row.set_homogeneous(true);
    let button = |icon: &str, tip: &str, enabled: bool| {
        let b = gtk::Button::builder().css_classes(["bambu-button"]).tooltip_text(tip).sensitive(enabled).build();
        if let Some(i) = look::mdi(icon) {
            b.set_icon_name(i);
        }
        b.update_property(&[gtk::accessible::Property::Label(tip)]);
        b
    };
    if light {
        if let Some(e) = available(ents.get("chamber_light")) {
            let b = button("mdi:lightbulb", t("Chamber light"), true);
            if e.state == "on" {
                b.add_css_class("lit");
            }
            let ctx = ctx.clone();
            b.connect_clicked(move |_| super::super::action::toggle(&ctx, &e.id));
            row.append(&b);
        }
    }
    if skip_possible(ents) {
        let b = button("mdi:debug-step-over", t("Skip objects"), true);
        let (ctx, dev, ents) = (ctx.clone(), dev.to_string(), ents.clone());
        b.connect_clicked(move |_| skip_dialog(&ctx, &dev, &ents));
        row.append(&b);
    }
    let pause = ents.get("pause").cloned();
    let b = button("mdi:pause", t("Pause"), pressable(pause.as_ref()));
    b.add_css_class("accent");
    {
        let ctx = ctx.clone();
        b.connect_clicked(move |_| {
            let Some(id) = pause.clone() else { return };
            let ctx2 = ctx.clone();
            widgets::confirm(&ctx.win, t("Pause the print?"), Some(t("The printer stops where it is until you resume.")), t("Pause"), false, move || press(&ctx2, &id));
        });
    }
    row.append(&b);
    let resume = ents.get("resume").cloned();
    let b = button("mdi:play", t("Resume"), pressable(resume.as_ref()));
    b.add_css_class("accent");
    {
        let ctx = ctx.clone();
        b.connect_clicked(move |_| {
            if let Some(id) = &resume {
                press(&ctx, id);
            }
        });
    }
    row.append(&b);
    let stop = ents.get("stop").cloned();
    let b = button("mdi:stop", t("Stop"), pressable(stop.as_ref()));
    b.add_css_class(if light { "danger" } else { "accent" });
    {
        let ctx = ctx.clone();
        b.connect_clicked(move |_| {
            let Some(id) = stop.clone() else { return };
            let ctx2 = ctx.clone();
            widgets::confirm(&ctx.win, t("Stop the print?"), Some(t("The print can't be resumed once it's stopped.")), t("Stop"), true, move || press(&ctx2, &id));
        });
    }
    row.append(&b);
    row
}

fn print_control(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("Printer not available")) };
    let Some(dev) = device(&c, cfg["printer"].as_str(), true) else { return unavailable(t("Printer not available")) };
    let ents = Rc::new(entities(&c, &dev, PRINTER_KEYS));
    let root = frame();
    root.add_css_class("bambu-card");
    let ids: Vec<String> = ents.values().cloned().collect();
    let ctx = ctx.clone();
    live_card(&root, ids, move |r| {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let speed = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        speed.add_css_class("bambu-speed");
        if let Some(i) = look::mdi("mdi:speedometer") {
            speed.append(&gtk::Image::builder().icon_name(i).pixel_size(22).build());
        }
        let text = available(ents.get("printing_speed")).or(available(ents.get("speed_profile"))).map(|e| words(&e)).unwrap_or_default();
        speed.append(&label(&text, &["tile-name"]));
        if let Some(id) = ents.get("printing_speed").cloned() {
            let ctx = ctx.clone();
            on_tap(&speed, move || more_info(&ctx, &id));
        }
        row.append(&speed);
        let buttons = control_buttons(&ctx, &dev, &ents, false);
        buttons.set_hexpand(true);
        row.append(&buttons);
        r.append(&row);
    });
    root.upcast()
}

// ---------------------------------------------------------------- skip objects

fn skip_dialog(ctx: &Rc<Ctx>, dev: &str, ents: &HashMap<String, String>) {
    let objects = available(ents.get("printable_objects")).map(|e| e.attr("objects").clone()).unwrap_or(Value::Null);
    let skipped: Vec<String> = available(ents.get("skipped_objects")).and_then(|e| e.attr("objects").as_array().cloned()).unwrap_or_default().iter().map(|v| v.to_string().trim_matches('"').to_string()).collect();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let mut checks: Vec<(String, gtk::CheckButton)> = vec![];
    let mut items: Vec<(String, String)> = objects.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or(k).to_string())).collect();
    items.sort();
    for (id, name) in items {
        let done = skipped.contains(&id);
        let cb = gtk::CheckButton::builder().label(if done { format!("{name} ({})", t("skipped")) } else { name }).active(done).sensitive(!done).build();
        list.append(&cb);
        if !done {
            checks.push((id, cb));
        }
    }
    let d = adw::AlertDialog::new(Some(t("Skip objects")), Some(t("Choose the objects to leave out of the rest of this print.")));
    d.set_extra_child(Some(&widgets::scroll(&list)));
    d.add_response("cancel", t("Cancel"));
    d.add_response("skip", t("Skip"));
    d.set_response_appearance("skip", adw::ResponseAppearance::Destructive);
    let (ctx2, dev) = (ctx.clone(), dev.to_string());
    d.connect_response(None, move |_, r| {
        let ctx = &ctx2;
        if r != "skip" {
            return;
        }
        let ids: Vec<String> = checks.iter().filter(|(_, c)| c.is_active()).map(|(i, _)| i.clone()).collect();
        if !ids.is_empty() {
            service(ctx, "bambu_lab.skip_objects", json!({"device_id": dev, "objects": ids.join(",")}));
        }
    });
    d.present(Some(ctx.win.widget()));
}

fn skip_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("Printer not available")) };
    let Some(dev) = device(&c, cfg["printer"].as_str(), true) else { return unavailable(t("Printer not available")) };
    let ents = Rc::new(entities(&c, &dev, PRINTER_KEYS));
    let root = frame();
    root.add_css_class("bambu-card");
    root.add_css_class("ha-button-card");
    let ids: Vec<String> = ents.values().cloned().collect();
    let (ctx, cfg) = (ctx.clone(), cfg.clone());
    live_card(&root, ids, move |r| {
        let ok = skip_possible(&ents);
        let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
        b.set_valign(gtk::Align::Center);
        b.set_vexpand(true);
        if let Some(i) = look::mdi(cfg["icon"].as_str().unwrap_or("mdi:debug-step-over")) {
            b.append(&gtk::Image::builder().icon_name(i).pixel_size(28).build());
        }
        if cfg["show_name"].as_bool() != Some(false) {
            let n = gtk::Label::builder().label(cfg["name"].as_str().unwrap_or(t("Skip objects"))).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build();
            b.append(&n);
        }
        r.set_sensitive(ok);
        if ok {
            let (ctx, dev, ents) = (ctx.clone(), dev.clone(), ents.clone());
            on_tap(&b, move || skip_dialog(&ctx, &dev, &ents));
        }
        r.append(&b);
    });
    root.upcast()
}

// ---------------------------------------------------------------- AMS and spools

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Vector,
    Graphic,
    Gauge,
}

struct Tray {
    id: String,
    colour: String,
    name: String,
    kind: String,
    remain: Option<f64>,
    active: bool,
    empty: bool,
}

fn tray(id: &str, custom_remaining: Option<&str>) -> Option<Tray> {
    let e = entity(id)?;
    let colour = e.attr_str("color").unwrap_or("#00000000").to_string();
    let empty = e.attr("empty").as_bool().unwrap_or(false) || e.attr_str("type") == Some("Empty") || e.state == "Empty";
    let mut remain = (e.attr("remain_enabled").as_bool() == Some(true)).then(|| e.attr_f64("remain")).flatten().filter(|r| *r >= 0.0);
    if let Some(r) = custom_remaining.and_then(entity).and_then(|x| num(&x)) {
        remain = Some(r);
    }
    Some(Tray {
        id: id.to_string(),
        colour,
        name: e.attr_str("name").unwrap_or(&e.state).to_string(),
        kind: e.attr_str("type").unwrap_or("").to_string(),
        remain,
        active: e.attr("active").as_bool().unwrap_or(false) || e.attr("in_extruder").as_bool().unwrap_or(false),
        empty,
    })
}

/// A spool as the vector AMS draws it: the filament's colour in strands, hatched when empty.
fn draw_spool(cr: &gtk::cairo::Context, w: f64, h: f64, t: &Tray, dark: bool) {
    let frame = if dark { (0.30, 0.31, 0.33) } else { (0.62, 0.63, 0.65) };
    cr.set_source_rgb(frame.0, frame.1, frame.2);
    rounded(cr, 0.0, 0.0, w, h, 8.0);
    let _ = cr.fill();
    let (x, y, iw, ih) = (w * 0.14, h * 0.06, w * 0.72, h * 0.88);
    // The hub caps.
    cr.set_source_rgb(frame.0 * 0.7, frame.1 * 0.7, frame.2 * 0.7);
    rounded(cr, x - w * 0.06, y, w * 0.06, ih, 2.0);
    rounded(cr, x + iw, y, w * 0.06, ih, 2.0);
    let _ = cr.fill();
    if t.empty {
        let g = if dark { 0.22 } else { 0.8 };
        cr.set_source_rgb(g, g, g);
        rounded(cr, x, y, iw, ih, 3.0);
        let _ = cr.fill();
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.5);
        cr.set_line_width(2.0);
        let mut k = -ih;
        while k < iw {
            cr.move_to(x + k.max(0.0), y + (k.max(0.0) - k));
            cr.line_to((x + k + ih).min(x + iw), y + ((k + ih).min(iw) - k));
            k += 10.0;
        }
        let _ = cr.stroke();
        return;
    }
    let (r, g, b, a) = rgba(&t.colour).unwrap_or((0.5, 0.5, 0.5, 1.0));
    let a = if a < 0.05 { 1.0 } else { a };
    cr.set_source_rgba(r, g, b, a);
    rounded(cr, x, y, iw, ih, 3.0);
    let _ = cr.fill();
    // Strands of filament.
    let dark_strand = 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5;
    cr.set_source_rgba(if dark_strand { 0.0 } else { 1.0 }, if dark_strand { 0.0 } else { 1.0 }, if dark_strand { 0.0 } else { 1.0 }, 0.18);
    cr.set_line_width(1.5);
    let mut sx = x + 3.0;
    while sx < x + iw - 2.0 {
        cr.move_to(sx, y + 2.0);
        cr.line_to(sx, y + ih - 2.0);
        sx += 5.0;
    }
    let _ = cr.stroke();
}

/// A spool with its remaining share, the label under it, and a tap for its details.
fn spool_widget(ctx: &Rc<Ctx>, tr_: Tray, show_label: bool, label_mode: &str, show_remaining: bool, fill_label: bool) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("bambu-spool");
    if tr_.active {
        holder.add_css_class("active");
    }
    let ov = gtk::Overlay::new();
    let da = gtk::DrawingArea::new();
    let text = if label_mode == "type" { tr_.kind.clone() } else { tr_.name.clone() };
    let tip = if tr_.empty { t("Empty").to_string() } else { text.clone() };
    let remain = tr_.remain;
    let empty_tray = tr_.empty;
    let id = tr_.id.clone();
    let tr = std::cell::RefCell::new(tr_);
    da.set_draw_func(move |_, cr, w, h| draw_spool(cr, w as f64, h as f64, &tr.borrow(), adw::StyleManager::default().is_dark()));
    ov.set_child(Some(&da));
    if let Some(r) = remain.filter(|_| show_remaining && !empty_tray) {
        let c = chip(&format!("{}%", r.round()), None);
        ov.add_overlay(&c);
    }
    holder.append(&Fit::aspect(&ov, 1.55));
    col.append(&holder);
    if show_label {
        let l = gtk::Label::builder().label(&tip).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["bambu-tray-label"]).build();
        l.set_vexpand(fill_label);
        col.append(&l);
    }
    col.set_tooltip_text(Some(&tip));
    let ctx = ctx.clone();
    on_tap(&col, move || more_info(&ctx, &id));
    col.upcast()
}

/// A round gauge per spool (the AMS gauge card): the remaining share around, the type under it.
fn gauge_widget(ctx: &Rc<Ctx>, tr_: Tray, show_label: bool, label_mode: &str, show_empty: bool) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("bambu-gauge");
    if tr_.active {
        holder.add_css_class("active");
    }
    let da = gtk::DrawingArea::new();
    let text = if label_mode == "name" { tr_.name.clone() } else { tr_.kind.clone() };
    let (colour, remain, empty, id) = (tr_.colour.clone(), tr_.remain, tr_.empty, tr_.id.clone());
    da.set_draw_func(move |a, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        let r = w.min(h) / 2.0 - 4.0;
        let (cx, cy) = (w / 2.0, h / 2.0);
        let fg = a.color();
        if empty {
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.4);
            cr.set_line_width(2.0);
            cr.set_dash(&[4.0, 4.0], 0.0);
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
            cr.move_to(cx + r * 0.2, cy - r * 0.25);
            cr.line_to(cx - r * 0.2, cy + r * 0.25);
            let _ = cr.stroke();
            return;
        }
        let (rr, gg, bb, _) = rgba(&colour).unwrap_or((0.5, 0.5, 0.5, 1.0));
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.15);
        cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        let share = remain.map(|x| x / 100.0).unwrap_or(1.0).clamp(0.0, 1.0);
        cr.set_source_rgb(rr, gg, bb);
        cr.move_to(cx, cy);
        cr.arc(cx, cy, r, -std::f64::consts::FRAC_PI_2, -std::f64::consts::FRAC_PI_2 + share * std::f64::consts::TAU);
        cr.close_path();
        let _ = cr.fill();
        cr.set_source_rgb(0.08, 0.08, 0.09);
        cr.arc(cx, cy, r * 0.42, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    });
    let ov = gtk::Overlay::new();
    ov.set_child(Some(&da));
    let pct = chip(&remain.map(|r| format!("{}%", r.round())).unwrap_or_else(|| if empty { String::new() } else { "?".into() }), None);
    pct.set_valign(gtk::Align::End);
    pct.set_margin_bottom(6);
    if !empty {
        ov.add_overlay(&pct);
    }
    holder.append(&Fit::aspect(&ov, 1.0));
    col.append(&holder);
    if show_label && (!empty || show_empty) {
        col.append(&gtk::Label::builder().label(if empty { t("Empty") } else { &text }).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["bambu-tray-label", "plain"]).build());
    }
    let ctx = ctx.clone();
    on_tap(&col, move || more_info(&ctx, &id));
    col.upcast()
}

/// The info bar: the title on the left, temperature and humidity on the right.
fn info_bar(ctx: &Rc<Ctx>, title: Option<&str>, temp: Option<&String>, hum: Option<&String>, hum_index: Option<&String>, percent: bool) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    bar.add_css_class("bambu-info");
    let tl = label(title.unwrap_or(""), &["tile-name"]);
    tl.set_hexpand(true);
    bar.append(&tl);
    let item = |icon: &str, class: &str, text: String, id: String| {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        if let Some(i) = look::mdi(icon) {
            let img = gtk::Image::builder().icon_name(i).pixel_size(16).build();
            img.add_css_class(class);
            b.append(&img);
        }
        b.append(&label(&text, &["bambu-info-value"]));
        let ctx = ctx.clone();
        on_tap(&b, move || more_info(&ctx, &id));
        bar.append(&b);
    };
    if let Some(e) = available(temp) {
        item("mdi:thermometer", "hc-red", num(&e).map(|v| format!("{}°C", v.round())).unwrap_or(e.state.clone()), e.id.clone());
    }
    let h = if percent { available(hum).or(available(hum_index)) } else { available(hum_index).or(available(hum)) };
    if let Some(e) = h {
        let idx = e.attr_str("unit_of_measurement") != Some("%");
        let text = if idx { e.state.clone() } else { format!("{}%", num(&e).map(|v| v.round().to_string()).unwrap_or(e.state.clone())) };
        item("mdi:water", "hc-blue", text, e.id.clone());
    }
    bar
}

const AMS_KEYS: &[&str] = &["ams_temp", "humidity", "humidity_index", "tray_1", "tray_2", "tray_3", "tray_4", "tray_5", "tray_6", "tray_7", "tray_8", "tray_9", "remaining_drying_time", "zone_temperature", "zone_humidity", "external_spool"];

fn ams(ctx: &Rc<Ctx>, cfg: &Value, style: Style) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("AMS not available")) };
    let Some(dev) = device(&c, cfg["ams"].as_str(), false) else { return unavailable(t("AMS not available")) };
    let mut ents = entities(&c, &dev, AMS_KEYS);
    if let Some(id) = cfg["custom_temperature"].as_str().filter(|i| !i.is_empty()) {
        ents.insert("ams_temp".into(), id.into());
    }
    if let Some(id) = cfg["custom_humidity"].as_str().filter(|i| !i.is_empty()) {
        ents.insert("humidity".into(), id.into());
        ents.insert("humidity_index".into(), id.into());
    }
    if model_of(&c, &dev) == "AMS LITE" {
        for k in ["humidity", "humidity_index", "ams_temp"] {
            ents.remove(k);
        }
    }
    let trays: Vec<(usize, String)> = (1..=9).filter_map(|n| ents.get(&format!("tray_{n}")).map(|id| (n, id.clone()))).collect();
    let mut ids: Vec<String> = ents.values().cloned().collect();
    let customs: HashMap<usize, String> = (1..=9).filter_map(|n| cfg[format!("custom_remaining_{n}")].as_str().filter(|s| !s.is_empty()).map(|s| (n, s.to_string()))).collect();
    ids.extend(customs.values().cloned());
    let root = frame();
    root.add_css_class("bambu-card");
    root.add_css_class("bambu-ams");
    let (ctx, cfg) = (ctx.clone(), cfg.clone());
    live_card(&root, ids, move |r| {
        if cfg["show_info_bar"].as_bool() != Some(false) {
            let title = cfg["subtitle"].as_str().filter(|s| !s.is_empty());
            r.append(&info_bar(&ctx, title, ents.get("ams_temp"), ents.get("humidity"), ents.get("humidity_index"), cfg["show_humidity_percentage"].as_bool() != Some(false)));
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_homogeneous(true);
        if style == Style::Graphic {
            row.add_css_class("bambu-ams-body");
        }
        let n = trays.len();
        for (num_, id) in &trays {
            let Some(t) = tray(id, customs.get(num_).map(String::as_str)) else { continue };
            let w = match style {
                Style::Gauge => gauge_widget(&ctx, t, cfg["show_labels"].as_bool() != Some(false), cfg["label_mode"].as_str().unwrap_or("type"), cfg["show_empty_label"].as_bool() == Some(true)),
                Style::Graphic => {
                    let show = cfg["show_labels"].as_bool() != Some(false) && (!t.empty || cfg["show_empty_label"].as_bool() == Some(true));
                    spool_widget(&ctx, t, show, cfg["label_mode"].as_str().unwrap_or("type"), true, true)
                }
                Style::Vector => {
                    let mode = if cfg["filament_label"] == "type" { "type" } else { "name" };
                    spool_widget(&ctx, t, cfg["show_type"].as_bool() == Some(true) || !cfg["show_type"].is_boolean(), mode, cfg["show_remaining"].as_bool() != Some(false), true)
                }
            };
            row.append(&w);
        }
        // The AMS HT's single spool takes a quarter, as on Home Assistant.
        if n == 1 {
            for _ in 0..3 {
                row.append(&gtk::Box::new(gtk::Orientation::Vertical, 0));
            }
        }
        r.append(&row);
        if n == 0 {
            r.append(&widgets::label(t("No trays found on this AMS."), &["dim-label"]));
        }
    });
    root.upcast()
}

fn spool_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("Spool not available")) };
    let Some(dev) = device(&c, cfg["spool"].as_str(), false) else { return unavailable(t("Spool not available")) };
    let ents = entities(&c, &dev, AMS_KEYS);
    let n = cfg["tray"].as_i64().or(cfg["tray"].as_str().and_then(|s| s.parse().ok())).unwrap_or(1);
    let Some(id) = ents.get("external_spool").or(ents.get(&format!("tray_{n}"))).cloned() else { return unavailable(t("Spool not available")) };
    let root = frame();
    root.add_css_class("bambu-card");
    root.add_css_class("bambu-spool-card");
    let mut ids = vec![id.clone()];
    ids.extend(ents.values().cloned());
    let (ctx, cfg) = (ctx.clone(), cfg.clone());
    live_card(&root, ids, move |r| {
        if cfg["show_info_bar"].as_bool() == Some(true) {
            let title = cfg["subtitle"].as_str().filter(|s| !s.is_empty());
            r.append(&info_bar(&ctx, title, ents.get("ams_temp"), ents.get("humidity"), ents.get("humidity_index"), true));
        }
        let Some(t) = tray(&id, None) else { return };
        let mode = cfg["label_mode"].as_str().or(cfg["filament_label"].as_str()).unwrap_or("name");
        let w = spool_widget(&ctx, t, cfg["show_type"].as_bool() != Some(false), if mode == "type" { "type" } else { "name" }, true, false);
        w.set_halign(gtk::Align::Center);
        w.set_size_request(92, -1);
        r.append(&w);
    });
    root.upcast()
}

// ---------------------------------------------------------------- errors and inventory

struct PrinterError {
    severity: String,
    message: String,
    code: Option<String>,
    url: Option<String>,
}

fn errors_of(ents: &HashMap<String, String>) -> Vec<PrinterError> {
    let mut out = vec![];
    if let Some(e) = available(ents.get("print_error")).filter(|e| e.state == "on") {
        if let Some(m) = e.attr_str("error").filter(|s| !s.trim().is_empty()) {
            out.push(PrinterError { severity: "fatal".into(), message: m.to_string(), code: e.attr_str("code").map(str::to_owned), url: None });
        }
    }
    if let Some(e) = available(ents.get("hms_errors")).filter(|e| e.state == "on") {
        let n = e.attr("Count").as_i64().or(e.attr_str("Count").and_then(|s| s.parse().ok())).unwrap_or(0);
        let mut hms = vec![];
        for i in 1..=n {
            let Some(m) = e.attr_str(&format!("{i}-Error")).filter(|s| !s.trim().is_empty()) else { continue };
            hms.push(PrinterError {
                severity: e.attr_str(&format!("{i}-Severity")).unwrap_or("unknown").to_lowercase(),
                message: m.to_string(),
                code: e.attr_str(&format!("{i}-Code")).map(str::to_owned),
                url: e.attr_str(&format!("{i}-Wiki")).filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(str::to_owned),
            });
        }
        let rank = |s: &str| match s {
            "fatal" => 0,
            "serious" => 1,
            "common" => 2,
            "info" => 3,
            _ => 4,
        };
        hms.sort_by_key(|x| rank(&x.severity));
        out.extend(hms);
    }
    out
}

fn error_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(c) = live::active() else { return unavailable(t("Printer not available")) };
    let mut printers: Vec<String> = cfg["printers"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    if printers.is_empty() {
        printers.extend(cfg["printer"].as_str().map(str::to_owned));
    }
    let devs: Vec<(String, HashMap<String, String>)> = printers.iter().filter_map(|p| device(&c, Some(p), true)).map(|d| {
        let e = entities(&c, &d, &["hms_errors", "print_error", "printer_name"]);
        (d, e)
    }).collect();
    let root = frame();
    root.add_css_class("bambu-card");
    let ids: Vec<String> = devs.iter().flat_map(|(_, e)| e.values().cloned()).collect();
    let (ctx, cfg) = (ctx.clone(), cfg.clone());
    let r2 = root.clone();
    live_card(&root, ids, move |r| {
        let c = live::active();
        let all: Vec<(String, Vec<PrinterError>)> = devs.iter().map(|(d, e)| {
            let name = available(e.get("printer_name")).map(|x| x.state).or_else(|| c.as_ref().and_then(|c| c.devices.borrow().get(d).map(|x| x.0.clone()))).unwrap_or_default();
            (name, errors_of(e))
        }).collect();
        let total: usize = all.iter().map(|(_, e)| e.len()).sum();
        r2.set_visible(total > 0 || cfg["show_when_clear"].as_bool() != Some(false));
        if let Some(title) = cfg["title"].as_str().filter(|s| !s.is_empty()) {
            r.append(&label(title, &["card-title", "ha-card-header-small"]));
        }
        if total == 0 {
            let ok = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            ok.add_css_class("bambu-ok");
            if let Some(i) = look::mdi("mdi:check-circle-outline") {
                ok.append(&gtk::Image::builder().icon_name(i).pixel_size(22).build());
            }
            ok.append(&label(t("No errors detected"), &[]));
            r.append(&ok);
            return;
        }
        let several = all.len() > 1;
        for (name, errs) in all {
            if errs.is_empty() {
                continue;
            }
            if several {
                r.append(&label(&name, &["tile-name"]));
            }
            for e in errs {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                row.add_css_class("bambu-error");
                row.add_css_class(match e.severity.as_str() {
                    "fatal" | "print_error" => "error",
                    "serious" | "unknown" => "warning",
                    _ => "info",
                });
                if let Some(i) = look::mdi(if e.severity == "fatal" { "mdi:alert-octagon" } else { "mdi:alert" }) {
                    row.append(&gtk::Image::builder().icon_name(i).pixel_size(20).valign(gtk::Align::Start).build());
                }
                let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
                text.set_hexpand(true);
                text.append(&widgets::label(&e.message, &[]));
                if cfg["show_codes"].as_bool() != Some(false) {
                    if let Some(code) = &e.code {
                        text.append(&widgets::label(code, &["meta"]));
                    }
                }
                row.append(&text);
                if let Some(u) = e.url.clone() {
                    let ctx = ctx.clone();
                    on_tap(&row, move || super::super::action::open_url(&ctx, &u));
                }
                r.append(&row);
            }
        }
    });
    root.upcast()
}

fn inventory(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let root = frame();
    root.add_css_class("bambu-card");
    root.append(&label(cfg["title"].as_str().unwrap_or(t("Filament inventory")), &["card-title", "ha-card-header-small"]));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    list.append(&widgets::loading());
    root.append(&list);
    let Some(c) = live::active() else { return root.upcast() };
    // The inventory device, or the first one with an inventory.
    let dev = cfg["inventory"].as_str().map(str::to_owned).or_else(|| {
        c.registry.borrow().values().find(|r| r.platform.as_deref() == Some("bambu_lab") && r.translation_key.as_deref() == Some("filament_inventory")).and_then(|r| r.device_id.clone())
    });
    let _ = ctx;
    rt::spawn_local(async move {
        let mut data = json!({});
        if let Some(d) = &dev {
            data["device_id"] = json!(d);
        }
        let r = c.call(json!({"type": "call_service", "domain": "bambu_lab", "service": "get_filament_inventory", "service_data": data, "return_response": true})).await;
        widgets::clear(&list);
        let hits = match &r {
            Ok(v) => v["response"]["hits"].as_array().cloned(),
            Err(_) => None,
        };
        let Some(hits) = hits else {
            list.append(&widgets::label(&r.err().map(|e| e.message()).unwrap_or_else(|| t("Couldn't load the filament inventory.").to_string()), &["dim-label"]));
            return;
        };
        if hits.is_empty() {
            list.append(&widgets::label(t("No spools in the inventory."), &["dim-label"]));
        }
        for h in hits.iter().filter(|h| h.is_object()) {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.add_css_class("ha-row");
            let colour = h["color"].as_str().unwrap_or("#888888").to_string();
            let sw = gtk::DrawingArea::builder().content_width(22).content_height(22).valign(gtk::Align::Center).build();
            sw.set_draw_func(move |_, cr, w, hh| {
                let (r, g, b, _) = rgba(&colour).unwrap_or((0.5, 0.5, 0.5, 1.0));
                cr.set_source_rgb(r, g, b);
                cr.arc(w as f64 / 2.0, hh as f64 / 2.0, w.min(hh) as f64 / 2.0 - 1.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            });
            row.append(&sw);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
            text.set_hexpand(true);
            let name = h["displayName"].as_str().or(h["filamentName"].as_str()).unwrap_or("?");
            text.append(&label(name, &["ha-row-name"]));
            let sub: Vec<&str> = [h["filamentVendor"].as_str(), h["filamentType"].as_str(), h["deviceName"].as_str()].into_iter().flatten().collect();
            text.append(&label(&sub.join(" · "), &["meta"]));
            row.append(&text);
            let w = h["netWeight"].as_f64().or(h["netWeight"].as_str().and_then(|s| s.parse().ok()));
            if let Some(w) = w {
                row.append(&label(&format!("{} g", w.round()), &[]));
            }
            list.append(&row);
        }
    });
    let _ = contrast;
    root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(minutes_text(83.0), "1h 23m");
        assert_eq!(minutes_text(45.0), "45m");
        assert_eq!(minutes_text(60.0 * 26.0 + 5.0), "1d 2h 5m");
        assert_eq!(minutes_text(-3.0), "0m");
    }

    #[test]
    fn layouts() {
        assert!(layout("X1C").iter().any(|(k, x, y, _)| *k == "nozzle_temp" && *x == 50.0 && *y == 31.0));
        assert!(layout("A1 MINI").iter().any(|(k, ..)| *k == "cover_image"));
        assert!(open_frame("A1") && !open_frame("X1C"));
    }
}
