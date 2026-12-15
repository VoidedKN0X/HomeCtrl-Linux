// SPDX-License-Identifier: GPL-3.0-only
//! An entity's details, as a sheet: its state, every control its kind has (brightness, colour
//! temperature and colour; position; target temperature and mode; volume, source and playback;
//! locks with a confirmation; alarm codes; helpers), its history graph, every attribute, and its
//! logbook. The star adds it to the Home tab's favourites.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::data::{prefs, servers};
use crate::i18n::{f, t};
use crate::live::{self, Entity};
use crate::model;
use crate::rt;
use crate::ui::tile::act;
use crate::ui::widgets;
use crate::ui::window::Window;

/// Updates from the server are held back this long after you moved a control, so the slider
/// doesn't jump back while Home Assistant catches up.
const HOLD_MS: i64 = 1500;

struct Ctx {
    win: Window,
    id: String,
    /// Runs with the new state whenever the entity changes.
    updaters: RefCell<Vec<Box<dyn Fn(&Entity)>>>,
    touched: Cell<i64>,
    updating: Cell<bool>,
    /// The big control on top already turns it on and off / sets the level.
    big: Cell<bool>,
    /// The row of round buttons under the big control (power, colour, colour temperature).
    modes: RefCell<Option<gtk::Box>>,
}

impl Ctx {
    fn on_update(&self, f: impl Fn(&Entity) + 'static) {
        self.updaters.borrow_mut().push(Box::new(f));
    }
    fn entity(&self) -> Option<Entity> {
        live::active().and_then(|c| c.entity(&self.id))
    }
    fn call(&self, domain: &str, service: &str, data: Value) {
        if let Some(e) = self.entity() {
            act(&self.win, &e, domain, service, data);
        }
    }
    fn touch(&self) {
        self.touched.set(glib::monotonic_time() / 1000);
    }
    fn held(&self) -> bool {
        glib::monotonic_time() / 1000 - self.touched.get() < HOLD_MS
    }
}

fn now_ms() -> i64 {
    glib::monotonic_time() / 1000
}

/// A slider that calls `send` a moment after you stop moving it.
fn slider(ctx: &Rc<Ctx>, min: f64, max: f64, step: f64, classes: &[&str], send: impl Fn(f64) + 'static) -> gtk::Scale {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max.max(min + step), step);
    s.set_draw_value(false);
    s.set_hexpand(true);
    for c in classes {
        s.add_css_class(c);
    }
    let pending = Rc::new(Cell::new(0i64));
    let send = Rc::new(send);
    let ctx2 = ctx.clone();
    s.connect_value_changed(move |s| {
        if ctx2.updating.get() {
            return;
        }
        ctx2.touch();
        let stamp = now_ms();
        pending.set(stamp);
        let (pending, send, v) = (pending.clone(), send.clone(), s.value());
        glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            if pending.get() == stamp {
                send(v);
            }
        });
    });
    s
}

fn control_card(title: &str, value: Option<&gtk::Label>, child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.add_css_class("control-card");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = widgets::section(title);
    l.set_hexpand(true);
    head.append(&l);
    if let Some(v) = value {
        v.add_css_class("meta");
        head.append(v);
    }
    b.append(&head);
    b.append(child);
    b
}

fn buttons_row(items: &[(&str, &str, Rc<dyn Fn()>)]) -> gtk::Box {
    let row = gtk::Box::builder().spacing(12).halign(gtk::Align::Fill).homogeneous(true).build();
    for (icon, tip, on) in items {
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        col.append(&gtk::Image::builder().icon_name(*icon).pixel_size(24).build());
        col.append(&gtk::Label::builder().label(*tip).max_width_chars(10).ellipsize(gtk::pango::EllipsizeMode::End).build());
        let b = gtk::Button::builder().child(&col).tooltip_text(*tip).css_classes(["ha-control-button"]).hexpand(true).build();
        let on = on.clone();
        b.connect_clicked(move |_| on());
        row.append(&b);
    }
    row
}

fn svc(ctx: &Rc<Ctx>, domain: &'static str, service: &'static str) -> Rc<dyn Fn()> {
    let ctx = ctx.clone();
    Rc::new(move || ctx.call(domain, service, json!({})))
}

/// A row with a switch that turns the entity on and off.
fn power_row(ctx: &Rc<Ctx>, title: &str) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(title).build();
    let c2 = ctx.clone();
    r.connect_active_notify(move |r| {
        if c2.updating.get() {
            return;
        }
        crate::app::haptic(if r.is_active() { "button-pressed" } else { "button-released" });
        let domain = c2.id.split('.').next().unwrap_or("homeassistant").to_string();
        c2.call(&domain, if r.is_active() { "turn_on" } else { "turn_off" }, json!({}));
    });
    let r2 = r.clone();
    ctx.on_update(move |e| {
        r2.set_active(model::is_on(e));
        r2.set_sensitive(!e.unavailable());
    });
    r
}

fn list_of(rows: &[&dyn AsRef<gtk::Widget>]) -> gtk::ListBox {
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    for r in rows {
        l.append(r.as_ref());
    }
    l
}

/// A choice from `options` (modes, sources, presets) as a row.
fn option_row(ctx: &Rc<Ctx>, title: &str, attr_list: &'static str, attr_cur: &'static str, domain: &'static str, service: &'static str, key: &'static str, label: fn(&str) -> String) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).activatable(true).build();
    let value = gtk::Label::builder().css_classes(["meta"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).build();
    r.add_suffix(&value);
    r.add_suffix(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["dim-label"]).build());
    let v2 = value.clone();
    let r2 = r.clone();
    ctx.on_update(move |e| {
        let cur = e.attr_str(attr_cur).map(str::to_owned).unwrap_or_else(|| if attr_cur == "state" { e.state.clone() } else { String::new() });
        v2.set_label(&label(&cur));
        r2.set_visible(e.attr(attr_list).as_array().is_some_and(|a| !a.is_empty()));
    });
    let (c2, title) = (ctx.clone(), title.to_string());
    r.connect_activated(move |_| {
        let Some(e) = c2.entity() else { return };
        let opts: Vec<(String, String)> = e.attr(attr_list).as_array().into_iter().flatten().filter_map(|v| v.as_str()).map(|s| (s.to_string(), label(s))).collect();
        let cur = e.attr_str(attr_cur).map(str::to_owned).unwrap_or_else(|| e.state.clone());
        let c3 = c2.clone();
        widgets::choose(&c2.win, &title, None, opts, Some(cur), move |v| {
            c3.call(domain, service, json!({ key: v }));
        });
    });
    r
}

/// Home Assistant's mode button under a thermostat: an icon, the setting's name and its value; a
/// tap lists the choices.
#[allow(clippy::too_many_arguments)]
fn option_chip(ctx: &Rc<Ctx>, icon: &str, title: &str, attr_list: &'static str, attr_cur: &'static str, domain: &'static str, service: &'static str, key: &'static str, label: fn(&str) -> String) -> gtk::Button {
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    inner.append(&gtk::Image::builder().icon_name(icon).pixel_size(24).valign(gtk::Align::Center).build());
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
    texts.set_halign(gtk::Align::Start);
    texts.append(&gtk::Label::builder().label(title).xalign(0.0).css_classes(["ha-chip-title"]).build());
    let value = gtk::Label::builder().xalign(0.0).css_classes(["ha-chip-value"]).build();
    texts.append(&value);
    inner.append(&texts);
    let b = gtk::Button::builder().child(&inner).css_classes(["ha-mode-chip"]).build();
    let (v2, b2) = (value.clone(), b.clone());
    ctx.on_update(move |e| {
        let cur = e.attr_str(attr_cur).map(str::to_owned).unwrap_or_else(|| if attr_cur == "state" { e.state.clone() } else { String::new() });
        v2.set_label(&label(&cur));
        b2.set_visible(e.attr(attr_list).as_array().is_some_and(|a| !a.is_empty()));
    });
    let (c2, title) = (ctx.clone(), title.to_string());
    b.connect_clicked(move |_| {
        let Some(e) = c2.entity() else { return };
        let opts: Vec<(String, String)> = e.attr(attr_list).as_array().into_iter().flatten().filter_map(|v| v.as_str()).map(|s| (s.to_string(), label(s))).collect();
        let cur = e.attr_str(attr_cur).map(str::to_owned).unwrap_or_else(|| e.state.clone());
        let c3 = c2.clone();
        widgets::choose(&c2.win, &title, None, opts, Some(cur), move |v| {
            c3.call(domain, service, json!({ key: v }));
        });
    });
    b
}

fn plain(s: &str) -> String {
    model::capitalise(s)
}

// ---------------------------------------------------------------- per kind

fn light(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    if !ctx.big.get() {
        body.append(&list_of(&[&power_row(ctx, t("Light"))]));
    }
    let modes: Vec<String> = e.attr("supported_color_modes").as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    let dims = modes.iter().any(|m| m != "onoff");
    if dims && !ctx.big.get() {
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        let s = slider(ctx, 1.0, 100.0, 1.0, &["big"], move |v| c2.call("light", "turn_on", json!({"brightness_pct": v.round()})));
        body.append(&control_card(t("Brightness"), Some(&val), &s));
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let b = e.attr_f64("brightness").map(|b| (b / 255.0 * 100.0).round()).unwrap_or(0.0);
            val.set_label(&if e.state == "on" { format!("{b:.0} %") } else { t("Off").to_string() });
            if !c3.held() {
                s2.set_value(b.max(1.0));
            }
        });
    }
    if modes.iter().any(|m| m == "color_temp") {
        let lo = e.attr_f64("min_color_temp_kelvin").unwrap_or(2000.0);
        let hi = e.attr_f64("max_color_temp_kelvin").unwrap_or(6500.0);
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        // Warm on the left, as in Home Assistant.
        let s = slider(ctx, lo, hi, 50.0, &["colortemp"], move |v| c2.call("light", "turn_on", json!({"color_temp_kelvin": (lo + hi - v).round() as i64})));
        let card = control_card(t("Colour temperature"), Some(&val), &s);
        body.append(&card);
        if ctx.big.get() {
            mode_toggle(ctx, "mdi-thermometer-symbolic", t("Colour temperature"), &card);
        }
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let k = e.attr_f64("color_temp_kelvin");
            val.set_label(&k.map(|k| format!("{k:.0} K")).unwrap_or_default());
            if let Some(k) = k.filter(|_| !c3.held()) {
                s2.set_value(lo + hi - k);
            }
        });
    }
    if modes.iter().any(|m| matches!(m.as_str(), "hs" | "rgb" | "rgbw" | "rgbww" | "xy")) {
        let col = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let c2 = ctx.clone();
        let s = slider(ctx, 0.0, 359.0, 1.0, &["hue"], move |v| c2.call("light", "turn_on", json!({"hs_color": [v.round(), 100]})));
        col.append(&s);
        let swatches = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
        for (name, hs, css) in [
            (t("Warm white"), None, "#FFD9A8"),
            (t("Red"), Some(0.0), "#FF3B30"),
            (t("Orange"), Some(30.0), "#FF9500"),
            (t("Yellow"), Some(55.0), "#FFD60A"),
            (t("Green"), Some(120.0), "#34C759"),
            (t("Blue"), Some(220.0), "#0A84FF"),
            (t("Purple"), Some(280.0), "#BF5AF2"),
        ] {
            let b = gtk::Button::builder().tooltip_text(name).css_classes(["color-swatch"]).build();
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&format!("button {{ background: {css}; }}"));
            #[allow(deprecated)]
            b.style_context().add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
            let c2 = ctx.clone();
            b.connect_clicked(move |_| match hs {
                Some(h) => c2.call("light", "turn_on", json!({"hs_color": [h, 100]})),
                None => c2.call("light", "turn_on", json!({"color_temp_kelvin": 2700})),
            });
            swatches.append(&b);
        }
        col.append(&swatches);
        let card = control_card(t("Colour"), None, &col);
        body.append(&card);
        if ctx.big.get() {
            mode_toggle(ctx, "mdi-palette-symbolic", t("Colour"), &card);
        }
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            if let Some(h) = e.attr("hs_color").as_array().and_then(|a| a.first()).and_then(|v| v.as_f64()).filter(|_| !c3.held()) {
                s2.set_value(h);
            }
        });
    }
    if ctx.big.get() {
        let temps = modes.iter().any(|m| m == "color_temp");
        let colours = modes.iter().any(|m| matches!(m.as_str(), "hs" | "rgb" | "rgbw" | "rgbww" | "xy"));
        if temps || colours {
            // Under the mode row, before the colour controls (as Home Assistant's favourites).
            let sw = swatches(ctx, temps, colours);
            sw.set_margin_top(4);
            if let Some(bar) = ctx.modes.borrow().as_ref() {
                body.insert_child_after(&sw, Some(bar));
            } else {
                body.append(&sw);
            }
        }
    }
    if e.attr("effect_list").as_array().is_some_and(|a| !a.is_empty()) {
        body.append(&list_of(&[&option_row(ctx, t("Effect"), "effect_list", "effect", "light", "turn_on", "effect", plain)]));
    }
}

fn fan(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let sf = e.supported();
    let mut rows: Vec<gtk::Widget> = if ctx.big.get() { vec![] } else { vec![power_row(ctx, t("Fan")).upcast()] };
    if sf & 2 != 0 {
        let r = adw::SwitchRow::builder().title(t("Oscillate")).build();
        let c2 = ctx.clone();
        r.connect_active_notify(move |r| {
            if !c2.updating.get() {
                c2.call("fan", "oscillate", json!({"oscillating": r.is_active()}));
            }
        });
        let r2 = r.clone();
        ctx.on_update(move |e| r2.set_active(e.attr("oscillating").as_bool() == Some(true)));
        rows.push(r.upcast());
    }
    if sf & 4 != 0 {
        let r = adw::SwitchRow::builder().title(t("Reverse direction")).build();
        let c2 = ctx.clone();
        r.connect_active_notify(move |r| {
            if !c2.updating.get() {
                c2.call("fan", "set_direction", json!({"direction": if r.is_active() { "reverse" } else { "forward" }}));
            }
        });
        let r2 = r.clone();
        ctx.on_update(move |e| r2.set_active(e.attr_str("direction") == Some("reverse")));
        rows.push(r.upcast());
    }
    if sf & 8 != 0 {
        rows.push(option_row(ctx, t("Preset"), "preset_modes", "preset_mode", "fan", "set_preset_mode", "preset_mode", plain).upcast());
    }
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    for r in &rows {
        l.append(r);
    }
    if !rows.is_empty() {
        body.append(&l);
    }
    if sf & 1 != 0 && !ctx.big.get() {
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        let step = e.attr_f64("percentage_step").unwrap_or(1.0).max(1.0);
        let s = slider(ctx, 0.0, 100.0, step, &["big"], move |v| c2.call("fan", "set_percentage", json!({"percentage": v.round()})));
        body.append(&control_card(t("Speed"), Some(&val), &s));
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let p = e.attr_f64("percentage").unwrap_or(0.0);
            val.set_label(&format!("{p:.0} %"));
            if !c3.held() {
                s2.set_value(p);
            }
        });
    }
}

fn cover(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity, valve: bool) {
    let sf = e.supported();
    let (d, open_s, close_s, stop_s, pos_s, key): (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str) =
        if valve { ("valve", "open_valve", "close_valve", "stop_valve", "set_valve_position", "position") } else { ("cover", "open_cover", "close_cover", "stop_cover", "set_cover_position", "position") };
    let mut items: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![];
    if sf & 1 != 0 || sf == 0 {
        items.push(("mdi-arrow-up-symbolic", t("Open"), svc(ctx, d, open_s)));
    }
    if sf & 8 != 0 {
        items.push(("mdi-stop-symbolic", t("Stop"), svc(ctx, d, stop_s)));
    }
    if sf & 2 != 0 || sf == 0 {
        items.push(("mdi-arrow-down-symbolic", t("Close"), svc(ctx, d, close_s)));
    }
    body.append(&buttons_row(&items));
    if sf & 4 != 0 && !ctx.big.get() {
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        let s = slider(ctx, 0.0, 100.0, 1.0, &["big"], move |v| c2.call(d, pos_s, json!({ key: v.round() })));
        body.append(&control_card(t("Position"), Some(&val), &s));
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let p = e.attr_f64("current_position").or(e.attr_f64("position")).unwrap_or(0.0);
            val.set_label(&format!("{p:.0} %"));
            if !c3.held() {
                s2.set_value(p);
            }
        });
    }
    if !valve && sf & 128 != 0 {
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        let s = slider(ctx, 0.0, 100.0, 1.0, &[], move |v| c2.call("cover", "set_cover_tilt_position", json!({"tilt_position": v.round()})));
        body.append(&control_card(t("Tilt"), Some(&val), &s));
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let p = e.attr_f64("current_tilt_position").unwrap_or(0.0);
            val.set_label(&format!("{p:.0} %"));
            if !c3.held() {
                s2.set_value(p);
            }
        });
    }
}

/// A target temperature with − and + (climate, water heaters).
fn target_temp(ctx: &Rc<Ctx>, title: &str, attr: &'static str, domain: &'static str, pair: Option<(&'static str, &'static str)>) -> gtk::Box {
    let row = gtk::Box::builder().spacing(16).halign(gtk::Align::Center).build();
    let minus = gtk::Button::builder().icon_name("list-remove-symbolic").tooltip_text(t("Lower")).css_classes(["circle-control"]).valign(gtk::Align::Center).build();
    let plus = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(t("Higher")).css_classes(["circle-control"]).valign(gtk::Align::Center).build();
    let value = gtk::Label::builder().css_classes(["target-temp"]).width_chars(5).build();
    row.append(&minus);
    row.append(&value);
    row.append(&plus);
    let target = Rc::new(Cell::new(f64::NAN));
    let pending = Rc::new(Cell::new(0i64));
    let unit = live::active().map(|c| c.temperature_unit()).unwrap_or_else(|| "°C".into());
    let show = {
        let (value, unit) = (value.clone(), unit.clone());
        move |v: f64| value.set_label(&if v.is_nan() { "–".to_string() } else { format!("{}{}", model::trim_num(v), unit.trim_start_matches(' ')) })
    };
    for (b, dir) in [(&minus, -1.0), (&plus, 1.0)] {
        let (ctx, target, pending, show, unit) = (ctx.clone(), target.clone(), pending.clone(), show.clone(), unit.clone());
        b.connect_clicked(move |_| {
            let Some(e) = ctx.entity() else { return };
            let step = e.attr_f64("target_temp_step").unwrap_or(if unit.contains('F') { 1.0 } else { 0.5 });
            let lo = e.attr_f64("min_temp").unwrap_or(7.0);
            let hi = e.attr_f64("max_temp").unwrap_or(35.0);
            let cur = if target.get().is_nan() { e.attr_f64(attr).unwrap_or((lo + hi) / 2.0) } else { target.get() };
            let v = ((cur + dir * step) / step).round() * step;
            let v = v.clamp(lo, hi);
            target.set(v);
            show(v);
            ctx.touch();
            let stamp = now_ms();
            pending.set(stamp);
            let (ctx, pending) = (ctx.clone(), pending.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
                if pending.get() != stamp {
                    return;
                }
                let data = match pair {
                    Some((low_k, high_k)) => {
                        let e = ctx.entity();
                        let other = |k: &str| e.as_ref().and_then(|e| e.attr_f64(k));
                        if attr == "target_temp_low" { json!({ low_k: v, high_k: other(high_k) }) } else { json!({ low_k: other(low_k), high_k: v }) }
                    }
                    None => json!({ "temperature": v }),
                };
                ctx.call(domain, "set_temperature", data);
            });
        });
    }
    {
        let (ctx2, target) = (ctx.clone(), target.clone());
        ctx.on_update(move |e| {
            if !ctx2.held() {
                let v = e.attr_f64(attr).unwrap_or(f64::NAN);
                target.set(v);
                show(v);
            }
        });
    }
    control_card(title, None, &row)
}

fn climate(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let sf = e.supported();
    let big = ctx.big.get();
    let now = gtk::Label::builder().css_classes(["sheet-sub"]).xalign(0.0).visible(!big).build();
    if !big {
        body.append(&now);
    }
    {
        let now = now.clone();
        ctx.on_update(move |e| {
            let mut parts = vec![];
            if let Some(c) = e.attr_f64("current_temperature") {
                parts.push(f("Now {temp}", &[("temp", &format!("{} °", model::trim_num(c)))]));
            }
            if let Some(h) = e.attr_f64("current_humidity") {
                parts.push(format!("{} {} %", t("Humidity"), model::trim_num(h)));
            }
            if let Some(a) = e.attr_str("hvac_action") {
                parts.push(model::capitalise(a));
            }
            now.set_label(&parts.join(" · "));
        });
    }
    // Low and high in heat/cool mode, one target otherwise (only what the current mode uses).
    if sf & 2 != 0 && !big {
        let lo = target_temp(ctx, t("Low"), "target_temp_low", "climate", Some(("target_temp_low", "target_temp_high")));
        let hi = target_temp(ctx, t("High"), "target_temp_high", "climate", Some(("target_temp_low", "target_temp_high")));
        body.append(&lo);
        body.append(&hi);
        ctx.on_update(move |e| {
            lo.set_visible(e.attr("target_temp_low").is_number());
            hi.set_visible(e.attr("target_temp_high").is_number());
        });
    }
    if sf & 1 != 0 && !big {
        let one = target_temp(ctx, t("Target temperature"), "temperature", "climate", None);
        body.append(&one);
        ctx.on_update(move |e| one.set_visible(e.attr("temperature").is_number()));
    }
    if big {
        // Mode, preset, fan mode and swing as Home Assistant's row of buttons under the dial.
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&option_chip(ctx, "mdi-sun-snowflake-variant-symbolic", t("Mode"), "hvac_modes", "state", "climate", "set_hvac_mode", "hvac_mode", |s| model::hvac_text(s).to_string()));
        if sf & 16 != 0 {
            row.append(&option_chip(ctx, "mdi-home-symbolic", t("Preset"), "preset_modes", "preset_mode", "climate", "set_preset_mode", "preset_mode", plain));
        }
        if sf & 8 != 0 {
            row.append(&option_chip(ctx, "mdi-fan-symbolic", t("Fan mode"), "fan_modes", "fan_mode", "climate", "set_fan_mode", "fan_mode", plain));
        }
        if sf & 32 != 0 {
            row.append(&option_chip(ctx, "mdi-arrow-oscillating-symbolic", t("Swing"), "swing_modes", "swing_mode", "climate", "set_swing_mode", "swing_mode", plain));
        }
        body.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&row).build());
        return;
    }
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    l.append(&option_row(ctx, t("Mode"), "hvac_modes", "state", "climate", "set_hvac_mode", "hvac_mode", |s| model::hvac_text(s).to_string()));
    if sf & 8 != 0 {
        l.append(&option_row(ctx, t("Fan mode"), "fan_modes", "fan_mode", "climate", "set_fan_mode", "fan_mode", plain));
    }
    if sf & 16 != 0 {
        l.append(&option_row(ctx, t("Preset"), "preset_modes", "preset_mode", "climate", "set_preset_mode", "preset_mode", plain));
    }
    if sf & 32 != 0 {
        l.append(&option_row(ctx, t("Swing"), "swing_modes", "swing_mode", "climate", "set_swing_mode", "swing_mode", plain));
    }
    body.append(&l);
}

fn water_heater(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    if !ctx.big.get() {
        body.append(&target_temp(ctx, t("Target temperature"), "temperature", "water_heater", None));
    }
    if e.supported() & 2 != 0 {
        body.append(&list_of(&[&option_row(ctx, t("Mode"), "operation_list", "operation_mode", "water_heater", "set_operation_mode", "operation_mode", plain)]));
    }
}

fn humidifier(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let l = list_of(&[&power_row(ctx, t("Humidifier"))]);
    if e.supported() & 1 != 0 {
        l.append(&option_row(ctx, t("Mode"), "available_modes", "mode", "humidifier", "set_mode", "mode", plain));
    }
    body.append(&l);
    let val = gtk::Label::new(None);
    let c2 = ctx.clone();
    let s = slider(ctx, e.attr_f64("min_humidity").unwrap_or(0.0), e.attr_f64("max_humidity").unwrap_or(100.0), 1.0, &["big"], move |v| c2.call("humidifier", "set_humidity", json!({"humidity": v.round()})));
    body.append(&control_card(t("Target humidity"), Some(&val), &s));
    let (s2, c3) = (s.clone(), ctx.clone());
    ctx.on_update(move |e| {
        let h = e.attr_f64("humidity").unwrap_or(0.0);
        val.set_label(&format!("{h:.0} %"));
        if !c3.held() {
            s2.set_value(h);
        }
    });
}

fn media(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let sf = e.supported();
    let art = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["picture"]).height_request(200).build();
    art.set_overflow(gtk::Overflow::Hidden);
    body.append(&art);
    let title = gtk::Label::builder().css_classes(["title-row"]).xalign(0.0).wrap(true).build();
    let artist = gtk::Label::builder().css_classes(["dim-label"]).xalign(0.0).wrap(true).build();
    body.append(&title);
    body.append(&artist);
    let mut items: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![];
    if sf & 16 != 0 {
        items.push(("media-skip-backward-symbolic", t("Previous"), svc(ctx, "media_player", "media_previous_track")));
    }
    items.push(("media-playback-start-symbolic", t("Play or pause"), svc(ctx, "media_player", "media_play_pause")));
    if sf & 32 != 0 {
        items.push(("media-skip-forward-symbolic", t("Next"), svc(ctx, "media_player", "media_next_track")));
    }
    let row = buttons_row(&items);
    body.append(&row);
    let last_pic = Rc::new(RefCell::new(String::new()));
    {
        let (art, title, artist, row) = (art.clone(), title.clone(), artist.clone(), row.clone());
        ctx.on_update(move |e| {
            title.set_label(e.attr_str("media_title").unwrap_or(""));
            title.set_visible(e.attr_str("media_title").is_some());
            let who = [e.attr_str("media_artist"), e.attr_str("media_album_name")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            artist.set_label(&who);
            artist.set_visible(!who.is_empty());
            let p = e.attr_str("entity_picture").unwrap_or("").to_string();
            if *last_pic.borrow() != p {
                last_pic.replace(p.clone());
                crate::ui::camera::load_picture(&art, &p);
            }
            art.set_visible(!p.is_empty());
            // The middle button shows pause while playing.
            let mut c = row.first_child();
            while let Some(col) = c {
                if let Some(b) = col.first_child().and_then(|b| b.downcast::<gtk::Button>().ok())
                    && b.tooltip_text().as_deref() == Some(t("Play or pause")) {
                        b.set_icon_name(if e.state == "playing" { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
                        if e.state == "playing" {
                            b.add_css_class("on");
                        } else {
                            b.remove_css_class("on");
                        }
                    }
                c = col.next_sibling();
            }
        });
    }
    if sf & 4 != 0 {
        let vol = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let mute = gtk::Button::builder().icon_name("audio-volume-high-symbolic").tooltip_text(t("Mute")).css_classes(["flat"]).build();
        let c2 = ctx.clone();
        let s = slider(ctx, 0.0, 100.0, 1.0, &[], move |v| c2.call("media_player", "volume_set", json!({"volume_level": (v / 100.0 * 100.0).round() / 100.0})));
        vol.append(&mute);
        vol.append(&s);
        let val = gtk::Label::new(None);
        body.append(&control_card(t("Volume"), Some(&val), &vol));
        let c3 = ctx.clone();
        mute.set_sensitive(sf & 8 != 0);
        mute.connect_clicked(move |_| {
            let muted = c3.entity().and_then(|e| e.attr("is_volume_muted").as_bool()).unwrap_or(false);
            c3.call("media_player", "volume_mute", json!({"is_volume_muted": !muted}));
        });
        let (s2, c4) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let v = e.attr_f64("volume_level").unwrap_or(0.0) * 100.0;
            val.set_label(&format!("{v:.0} %"));
            mute.set_icon_name(if e.attr("is_volume_muted").as_bool() == Some(true) { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" });
            if !c4.held() {
                s2.set_value(v);
            }
        });
    }
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let mut any = false;
    if sf & (128 | 256) != 0 {
        l.append(&power_row(ctx, t("Power")));
        any = true;
    }
    if sf & 2048 != 0 {
        l.append(&option_row(ctx, t("Source"), "source_list", "source", "media_player", "select_source", "source", |s| s.to_string()));
        any = true;
    }
    if sf & 65536 != 0 {
        l.append(&option_row(ctx, t("Sound mode"), "sound_mode_list", "sound_mode", "media_player", "select_sound_mode", "sound_mode", |s| s.to_string()));
        any = true;
    }
    if any {
        body.append(&l);
    }
}

fn lock(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let mut items: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![("system-lock-screen-symbolic", t("Lock"), svc(ctx, "lock", "lock")), ("homectrl-lock-open-symbolic", t("lock|Unlock"), svc(ctx, "lock", "unlock"))];
    if e.supported() & 1 != 0 {
        items.push(("homectrl-door-symbolic", t("Open"), svc(ctx, "lock", "open")));
    }
    body.append(&buttons_row(&items));
}

fn alarm(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let sf = e.supported();
    let code = gtk::PasswordEntry::builder().placeholder_text(t("Code")).show_peek_icon(true).build();
    let needs_code = e.attr("code_format").is_string();
    if needs_code {
        body.append(&code);
    }
    let call = |service: &'static str| -> Rc<dyn Fn()> {
        let (ctx, code) = (ctx.clone(), code.clone());
        Rc::new(move || {
            let data = if needs_code { json!({"code": code.text().to_string()}) } else { json!({}) };
            ctx.call("alarm_control_panel", service, data);
            code.set_text("");
        })
    };
    let mut items: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![("security-low-symbolic", t("Disarm"), call("alarm_disarm"))];
    if sf & 1 != 0 {
        items.push(("homectrl-home-symbolic", t("Arm home"), call("alarm_arm_home")));
    }
    if sf & 2 != 0 {
        items.push(("security-high-symbolic", t("Arm away"), call("alarm_arm_away")));
    }
    if sf & 4 != 0 {
        items.push(("weather-clear-night-symbolic", t("Arm night"), call("alarm_arm_night")));
    }
    body.append(&buttons_row(&items));
    let mut more: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![];
    if sf & 32 != 0 {
        more.push(("x-office-calendar-symbolic", t("Arm vacation"), call("alarm_arm_vacation")));
    }
    if sf & 16 != 0 {
        more.push(("emblem-system-symbolic", t("Custom bypass"), call("alarm_arm_custom_bypass")));
    }
    if sf & 8 != 0 {
        more.push(("alarm-symbolic", t("Trigger"), call("alarm_trigger")));
    }
    if !more.is_empty() {
        body.append(&buttons_row(&more));
    }
}

fn vacuum(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity, mower: bool) {
    let sf = e.supported();
    let mut items: Vec<(&str, &str, Rc<dyn Fn()>)> = vec![];
    if mower {
        items.push(("media-playback-start-symbolic", t("Start"), svc(ctx, "lawn_mower", "start_mowing")));
        items.push(("media-playback-pause-symbolic", t("Pause"), svc(ctx, "lawn_mower", "pause")));
        items.push(("homectrl-home-symbolic", t("Dock"), svc(ctx, "lawn_mower", "dock")));
    } else {
        if sf & 8192 != 0 {
            items.push(("media-playback-start-symbolic", t("Start"), svc(ctx, "vacuum", "start")));
        }
        if sf & 4 != 0 {
            items.push(("media-playback-pause-symbolic", t("Pause"), svc(ctx, "vacuum", "pause")));
        }
        if sf & 8 != 0 {
            items.push(("media-playback-stop-symbolic", t("Stop"), svc(ctx, "vacuum", "stop")));
        }
        if sf & 16 != 0 {
            items.push(("homectrl-home-symbolic", t("Dock"), svc(ctx, "vacuum", "return_to_base")));
        }
        if sf & 512 != 0 {
            items.push(("audio-volume-high-symbolic", t("Locate"), svc(ctx, "vacuum", "locate")));
        }
    }
    body.append(&buttons_row(&items));
    if !mower && sf & 32 != 0 {
        body.append(&list_of(&[&option_row(ctx, t("Fan speed"), "fan_speed_list", "fan_speed", "vacuum", "set_fan_speed", "fan_speed", plain)]));
    }
}

fn number(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let d: &'static str = if e.domain() == "number" { "number" } else { "input_number" };
    let lo = e.attr_f64("min").unwrap_or(0.0);
    let hi = e.attr_f64("max").unwrap_or(100.0);
    let step = e.attr_f64("step").unwrap_or(1.0).max(1e-6);
    let unit = e.attr_str("unit_of_measurement").unwrap_or("").to_string();
    if e.attr_str("mode") == Some("box") || (hi - lo) / step > 10000.0 {
        let entry = gtk::Entry::builder().input_purpose(gtk::InputPurpose::Number).hexpand(true).build();
        let set = gtk::Button::builder().label(t("Set")).css_classes(["strong", "small"]).build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&entry);
        row.append(&set);
        body.append(&control_card(t("Value"), None, &row));
        let (c2, e2) = (ctx.clone(), entry.clone());
        let go = move || {
            if let Ok(v) = e2.text().replace(',', ".").trim().parse::<f64>() {
                c2.call(d, "set_value", json!({"value": v}));
            }
        };
        let go2 = go.clone();
        set.connect_clicked(move |_| go());
        entry.connect_activate(move |_| go2());
        let e3 = entry.clone();
        ctx.on_update(move |e| {
            if !e3.has_focus() {
                e3.set_text(&e.state);
            }
        });
    } else {
        let val = gtk::Label::new(None);
        let c2 = ctx.clone();
        let s = slider(ctx, lo, hi, step, &[], move |v| c2.call(d, "set_value", json!({"value": (v / step).round() * step})));
        body.append(&control_card(t("Value"), Some(&val), &s));
        let (s2, c3) = (s.clone(), ctx.clone());
        ctx.on_update(move |e| {
            let v = e.state.parse::<f64>().unwrap_or(lo);
            val.set_label(format!("{} {unit}", model::trim_num(v)).trim());
            if !c3.held() {
                s2.set_value(v);
            }
        });
    }
}

fn text(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let d: &'static str = if e.domain() == "text" { "text" } else { "input_text" };
    let entry = if e.attr_str("mode") == Some("password") { gtk::PasswordEntry::builder().show_peek_icon(true).hexpand(true).build().upcast::<gtk::Widget>() } else { gtk::Entry::builder().hexpand(true).build().upcast::<gtk::Widget>() };
    let editable = entry.clone().dynamic_cast::<gtk::Editable>().expect("editable");
    if let Some(max) = e.attr_f64("max")
        && let Some(en) = entry.downcast_ref::<gtk::Entry>() {
            en.set_max_length(max as i32);
        }
    let set = gtk::Button::builder().label(t("Save")).css_classes(["strong", "small"]).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&entry);
    row.append(&set);
    body.append(&control_card(t("Text"), None, &row));
    let (c2, ed) = (ctx.clone(), editable.clone());
    set.connect_clicked(move |_| c2.call(d, "set_value", json!({"value": ed.text().to_string()})));
    ctx.on_update(move |e| {
        if !editable.has_focus() {
            editable.set_text(&e.state);
        }
    });
}

fn datetime(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let has_date = e.attr("has_date").as_bool().unwrap_or(false);
    let has_time = e.attr("has_time").as_bool().unwrap_or(false);
    let hint = match (has_date, has_time) {
        (true, true) => "YYYY-MM-DD HH:MM",
        (true, false) => "YYYY-MM-DD",
        _ => "HH:MM",
    };
    let entry = gtk::Entry::builder().placeholder_text(hint).hexpand(true).build();
    let set = gtk::Button::builder().label(t("Set")).css_classes(["strong", "small"]).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&entry);
    row.append(&set);
    body.append(&control_card(if has_date { t("Date and time") } else { t("Time") }, None, &row));
    let (c2, en) = (ctx.clone(), entry.clone());
    set.connect_clicked(move |_| {
        let v = en.text().trim().to_string();
        let data = match (has_date, has_time) {
            (true, true) => json!({"datetime": if v.len() == 16 { format!("{v}:00") } else { v }}),
            (true, false) => json!({"date": v}),
            _ => json!({"time": if v.len() == 5 { format!("{v}:00") } else { v }}),
        };
        c2.call("input_datetime", "set_datetime", data);
    });
    ctx.on_update(move |e| {
        if !entry.has_focus() {
            let s = e.state.clone();
            entry.set_text(if s.len() >= 16 && has_time { &s[..16] } else if !has_date && s.len() >= 5 { &s[..5] } else { &s });
        }
    });
}

fn weather(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let now = gtk::Box::new(gtk::Orientation::Vertical, 4);
    body.append(&now);
    {
        let now = now.clone();
        ctx.on_update(move |e| {
            widgets::clear(&now);
            let mut parts = vec![];
            for (k, label, unit_k) in [("humidity", t("Humidity"), ""), ("pressure", t("Pressure"), "pressure_unit"), ("wind_speed", t("Wind"), "wind_speed_unit"), ("visibility", t("Visibility"), "visibility_unit")] {
                if let Some(v) = e.attr_f64(k) {
                    let unit = if unit_k.is_empty() { "%".to_string() } else { e.attr_str(unit_k).unwrap_or("").to_string() };
                    parts.push(format!("{label} {} {unit}", model::trim_num(v)));
                }
            }
            now.append(&gtk::Label::builder().label(parts.join(" · ")).css_classes(["sheet-sub"]).xalign(0.0).wrap(true).build());
        });
    }
    let list = widgets::Group::new(Some(t("Forecast")));
    list.root.add_css_class("flush-group");
    body.append(&list.root);
    list.add(&widgets::row(t("Loading…"), None, None));
    let sf = e.supported();
    let kind = if sf & 1 != 0 { "daily" } else if sf & 4 != 0 { "twice_daily" } else { "hourly" };
    let (id, list2, unit) = (ctx.id.clone(), list.clone(), e.attr_str("temperature_unit").unwrap_or("°").to_string());
    rt::spawn_local(async move {
        let Some(c) = live::active() else { return };
        let r = c.service_response("weather", "get_forecasts", &id, json!({"type": kind})).await;
        list2.clear();
        let items = r.ok().and_then(|v| v[&id]["forecast"].as_array().cloned()).unwrap_or_default();
        if items.is_empty() {
            list2.add(&widgets::row(t("No forecast"), None, None));
        }
        for it in items.iter().take(10) {
            let when = it["datetime"].as_str().and_then(crate::api::ha::parse_time).unwrap_or(0.0);
            let label = if kind == "hourly" { format!("{} {}", crate::fmt::day(when), crate::fmt::clock(when)) } else { crate::fmt::day(when) };
            let cond = it["condition"].as_str().unwrap_or("");
            let hi = it["temperature"].as_f64().map(model::trim_num).unwrap_or_default();
            let lo = it["templow"].as_f64().map(model::trim_num);
            let temps = match lo {
                Some(lo) => format!("{hi}{unit} / {lo}{unit}"),
                None => format!("{hi}{unit}"),
            };
            let row = widgets::row(&label, Some(model::weather_text(cond)), Some(model::weather_icon(cond)));
            row.add_suffix(&gtk::Label::builder().label(temps).css_classes(["meta"]).build());
            list2.add(&row);
        }
    });
}

fn simple_actions(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    match e.domain() {
        "scene" => body.append(&buttons_row(&[("media-playback-start-symbolic", t("Activate"), svc(ctx, "scene", "turn_on"))])),
        "script" => body.append(&buttons_row(&[("media-playback-start-symbolic", t("Run"), svc(ctx, "script", "turn_on")), ("media-playback-stop-symbolic", t("Stop"), svc(ctx, "script", "turn_off"))])),
        "button" => body.append(&buttons_row(&[("homectrl-button-symbolic", t("Press"), svc(ctx, "button", "press"))])),
        "input_button" => body.append(&buttons_row(&[("homectrl-button-symbolic", t("Press"), svc(ctx, "input_button", "press"))])),
        "automation" => {
            body.append(&list_of(&[&power_row(ctx, t("Enabled"))]));
            body.append(&buttons_row(&[("media-playback-start-symbolic", t("Run actions"), svc(ctx, "automation", "trigger"))]));
        }
        "counter" => body.append(&buttons_row(&[
            ("list-remove-symbolic", t("Decrease"), svc(ctx, "counter", "decrement")),
            ("list-add-symbolic", t("Increase"), svc(ctx, "counter", "increment")),
            ("edit-undo-symbolic", t("Reset"), svc(ctx, "counter", "reset")),
        ])),
        "timer" => body.append(&buttons_row(&[
            ("media-playback-start-symbolic", t("Start"), svc(ctx, "timer", "start")),
            ("media-playback-pause-symbolic", t("Pause"), svc(ctx, "timer", "pause")),
            ("media-playback-stop-symbolic", t("Cancel"), svc(ctx, "timer", "cancel")),
            ("object-select-symbolic", t("Finish"), svc(ctx, "timer", "finish")),
        ])),
        "update" => {
            let b = widgets::strong_button(t("Install"));
            let c2 = ctx.clone();
            b.connect_clicked(move |_| c2.call("update", "install", json!({})));
            let b2 = b.clone();
            ctx.on_update(move |e| b2.set_visible(e.state == "on" && e.supported() & 1 != 0));
            body.append(&b);
        }
        "switch" | "input_boolean" | "siren" if !ctx.big.get() => body.append(&list_of(&[&power_row(ctx, t("On"))])),
        "input_select" | "select" => {
            let d: &'static str = if e.domain() == "select" { "select" } else { "input_select" };
            body.append(&list_of(&[&option_row(ctx, t("Option"), "options", "state", d, "select_option", "option", |s| s.to_string())]));
        }
        "camera" => {
            let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["camera-thumb"]).height_request(200).build();
            pic.set_overflow(gtk::Overflow::Hidden);
            crate::ui::camera::keep_fresh(&pic, &ctx.id, 5);
            body.append(&pic);
            let b = widgets::icon_label_button("camera-video-symbolic", t("Live"), &["strong"]);
            let (w, id) = (ctx.win.clone(), ctx.id.clone());
            b.connect_clicked(move |_| crate::ui::camera::open(&w, &id));
            body.append(&b);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- history, attributes

fn history(ctx: &Rc<Ctx>, body: &gtk::Box, e: &Entity) {
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = widgets::section(t("History"));
    l.set_hexpand(true);
    head.append(&l);
    let ranges = gtk::Box::builder().css_classes(["segmented"]).build();
    head.append(&ranges);
    body.append(&head);
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&slot);
    let numeric = model::is_numeric(e);
    let unit = e.attr_str("unit_of_measurement").unwrap_or("").to_string();
    let load: Rc<dyn Fn(u32)> = {
        let (slot, id) = (slot.clone(), ctx.id.clone());
        Rc::new(move |hours: u32| {
            widgets::clear(&slot);
            slot.append(&widgets::loading());
            let Some(session) = live::active().map(|c| c.session()) else { return };
            let end = crate::api::now_secs();
            let start = end - hours as i64 * 3600;
            let (slot, id, unit) = (slot.clone(), id.clone(), unit.clone());
            rt::spawn_local(async move {
                let id2 = id.clone();
                let r = rt::run(async move { crate::api::ha::history(&session, &id2, start, end).await }).await;
                widgets::clear(&slot);
                match r {
                    Ok(points) if points.is_empty() => slot.append(&widgets::label(t("No history in this time."), &["dim-label"])),
                    Ok(points) => {
                        let mut states: Vec<String> = vec![];
                        for (_, s) in &points {
                            if !states.contains(s) {
                                states.push(s.clone());
                            }
                        }
                        slot.append(&crate::ui::chart::graph(points, start as f64, end as f64, numeric, unit.clone()));
                        if !numeric {
                            // A legend: each state's colour and words.
                            let legend = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).build();
                            let e = live::active().and_then(|c| c.entity(&id));
                            for s in states.iter().take(8) {
                                let mut fake = e.clone().unwrap_or_default();
                                fake.state = s.clone();
                                let item = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                                let dot = gtk::DrawingArea::builder().content_width(10).content_height(10).valign(gtk::Align::Center).build();
                                let (s2, st2) = (s.clone(), states.clone());
                                dot.set_draw_func(move |_, cr, w, h| {
                                    let pal = crate::theme::palette();
                                    let (c, a) = crate::ui::chart::colour_for(&s2, &st2, &pal);
                                    let (c, a) = if a == 0.0 { (pal.track, 1.0) } else { (c, a) };
                                    cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, a);
                                    cr.arc(w as f64 / 2.0, h as f64 / 2.0, 5.0, 0.0, std::f64::consts::TAU);
                                    let _ = cr.fill();
                                });
                                item.append(&dot);
                                item.append(&gtk::Label::builder().label(model::state_text(&fake)).css_classes(["meta"]).build());
                                legend.append(&item);
                            }
                            slot.append(&legend);
                        }
                    }
                    Err(e) => slot.append(&widgets::label(&e.message(), &["error-text"])),
                }
            });
        })
    };
    let cur = prefs::load().history_hours;
    let mut first: Option<gtk::ToggleButton> = None;
    for (h, label) in [(6u32, "6 h"), (24, "24 h"), (168, "7 d")] {
        let b = gtk::ToggleButton::builder().label(label).active(cur == h).build();
        if let Some(fb) = &first {
            b.set_group(Some(fb));
        } else {
            first = Some(b.clone());
        }
        let load = load.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                prefs::update(|p| p.history_hours = h);
                load(h);
            }
        });
        ranges.append(&b);
    }
    load(if [6, 24, 168].contains(&cur) { cur } else { 24 });
}

fn attr_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map(model::trim_num).unwrap_or_else(|| n.to_string()),
        Value::Bool(b) => if *b { t("Yes") } else { t("No") }.to_string(),
        Value::Array(a) => a.iter().map(attr_value).collect::<Vec<_>>().join(", "),
        Value::Null => "–".into(),
        o => o.to_string(),
    }
}

fn attributes(ctx: &Rc<Ctx>, body: &gtk::Box) {
    // Collapsed at the bottom, as in Home Assistant.
    let g = widgets::Group::new(None);
    g.root.add_css_class("flush-group");
    let exp = gtk::Expander::builder().label(t("Attributes")).child(&g.root).css_classes(["ha-expander"]).build();
    body.append(&exp);
    let (g2, exp2) = (g.clone(), exp.clone());
    ctx.on_update(move |e| {
        g2.clear();
        let skip = ["friendly_name", "supported_features", "icon", "entity_picture", "supported_color_modes", "attribution", "access_token", "assumed_state", "restored", "editable", "id", "device_class", "unit_of_measurement", "state_class", "display_precision"];
        let mut keys: Vec<&String> = e.attrs.keys().filter(|k| !skip.contains(&k.as_str())).collect();
        keys.sort();
        exp2.set_visible(!keys.is_empty());
        for k in keys {
            let mut v = attr_value(&e.attrs[k]);
            if v.chars().count() > 300 {
                v = v.chars().take(300).collect::<String>() + "…";
            }
            g2.add(&widgets::value_row(&model::capitalise(k), &v));
        }
        g2.add(&widgets::value_row(t("Entity ID"), &e.id));
        g2.add(&widgets::value_row(t("Last changed"), &crate::fmt::relative(e.last_changed)));
        if e.last_updated > e.last_changed + 1.0 {
            g2.add(&widgets::value_row(t("Last updated"), &crate::fmt::relative(e.last_updated)));
        }
    });
}

// ---------------------------------------------------------------- the sheet

/// Kinds with Home Assistant's newer details: the big state on top and a big control.
const NEW_INFO: &[&str] = &["alarm_control_panel", "cover", "climate", "fan", "humidifier", "input_boolean", "lawn_mower", "light", "lock", "siren", "script", "switch", "timer", "vacuum", "valve", "water_heater", "weather", "media_player"];

/// The big control of Home Assistant's details for this kind of entity, if it has one: the tall
/// brightness slider (or switch) of a light, the tall switch of a switch, a fan's speed, a cover's
/// or valve's position, the circular thermostat.
fn big_control(ctx: &Rc<Ctx>, e: &Entity) -> Option<gtk::Widget> {
    use crate::ui::controls;
    let sf = e.supported();
    let dom = e.domain();
    let colour: Rc<dyn Fn() -> (f64, f64, f64)> = {
        let ctx = ctx.clone();
        Rc::new(move || ctx.entity().map(|e| controls::state_rgb(&e)).unwrap_or((0.5, 0.5, 0.5)))
    };
    let dims = dom == "light" && e.attr("supported_color_modes").as_array().is_some_and(|m| m.iter().any(|x| x != "onoff"));
    let level: Option<(&'static str, &'static str, &'static str)> = match dom {
        "light" if dims => Some(("light", "turn_on", "brightness_pct")),
        "fan" if sf & 1 != 0 => Some(("fan", "set_percentage", "percentage")),
        "cover" if sf & 4 != 0 => Some(("cover", "set_cover_position", "position")),
        "valve" if sf & 4 != 0 => Some(("valve", "set_valve_position", "position")),
        _ => None,
    };
    if let Some((d, svc, key)) = level {
        let c2 = ctx.clone();
        let (area, set) = controls::tall_slider(colour, move |v| {
            if key == "brightness_pct" && v < 1.0 {
                c2.call("light", "turn_off", json!({}));
            } else {
                c2.call(d, svc, json!({ key: v.round() }));
            }
        });
        let c3 = ctx.clone();
        ctx.on_update(move |e| {
            if c3.held() {
                return;
            }
            let v = match e.domain() {
                "light" => if e.state == "on" { e.attr_f64("brightness").map(|b| (b / 255.0 * 100.0).round()).unwrap_or(100.0) } else { 0.0 },
                "fan" => if e.state == "on" { e.attr_f64("percentage").unwrap_or(0.0) } else { 0.0 },
                _ => e.attr_f64("current_position").or(e.attr_f64("position")).unwrap_or(0.0),
            };
            set(v);
        });
        let a2 = area.clone();
        ctx.on_update(move |_| a2.queue_draw());
        return Some(area.upcast());
    }
    match dom {
        "light" | "switch" | "input_boolean" | "siren" | "fan" | "humidifier" => {
            let c2 = ctx.clone();
            let d = dom.to_string();
            let (area, set) = controls::tall_switch(colour, move |on| c2.call(&d, if on { "turn_on" } else { "turn_off" }, json!({})));
            ctx.on_update(move |e| set(model::is_on(e)));
            Some(area.upcast())
        }
        "climate" | "water_heater" if e.attr("temperature").is_number() || e.attr("target_temp_low").is_number() => Some(controls::climate_dial(&ctx.win, &ctx.id, 300)),
        _ => None,
    }
}

/// A round power button under the big slider (lights and fans), as in Home Assistant.
fn power_button(ctx: &Rc<Ctx>) -> gtk::Widget {
    let row = gtk::Box::builder().halign(gtk::Align::Center).css_classes(["ha-mode-bar"]).build();
    let b = gtk::ToggleButton::builder().icon_name("mdi-power-symbolic").tooltip_text(t("On or off")).css_classes(["ha-mode-button"]).build();
    let c2 = ctx.clone();
    b.connect_toggled(move |b| {
        if c2.updating.get() {
            return;
        }
        let d = c2.id.split('.').next().unwrap_or("homeassistant").to_string();
        c2.call(&d, if b.is_active() { "turn_on" } else { "turn_off" }, json!({}));
    });
    let b2 = b.clone();
    ctx.on_update(move |e| b2.set_active(model::is_on(e)));
    row.append(&b);
    ctx.modes.replace(Some(row.clone()));
    row.upcast()
}

/// A round button of the mode row that shows `card` (and hides the other cards it controls).
fn mode_toggle(ctx: &Rc<Ctx>, icon: &str, tip: &str, card: &gtk::Box) {
    let Some(bar) = ctx.modes.borrow().clone() else { return };
    if bar.observe_children().n_items() == 1 {
        bar.append(&gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_top(8).margin_bottom(8).build());
    }
    // The first mode is brightness (the big slider), chosen at the start.
    let first = match bar.last_child().and_then(|w| w.downcast::<gtk::ToggleButton>().ok()).filter(|b| b.has_css_class("ha-mode-first")) {
        Some(f) => Some(f),
        None => {
            let mut c = bar.first_child();
            let mut found = None;
            while let Some(w) = c {
                if let Ok(t) = w.clone().downcast::<gtk::ToggleButton>()
                    && t.has_css_class("ha-mode-first") {
                        found = Some(t);
                    }
                c = w.next_sibling();
            }
            found
        }
    };
    let first = first.unwrap_or_else(|| {
        let f = gtk::ToggleButton::builder().icon_name("mdi-brightness-6-symbolic").tooltip_text(t("Brightness")).css_classes(["ha-mode-button", "ha-mode-first"]).active(true).build();
        bar.append(&f);
        f
    });
    let b = gtk::ToggleButton::builder().icon_name(icon).tooltip_text(tip).css_classes(["ha-mode-button"]).group(&first).build();
    card.set_visible(false);
    let c2 = card.clone();
    b.connect_toggled(move |b| c2.set_visible(b.is_active()));
    bar.append(&b);
}

/// Home Assistant's favourite colours under a light's controls: four whites, four colours.
fn swatches(ctx: &Rc<Ctx>, temps: bool, colours: bool) -> gtk::Widget {
    let grid = gtk::Grid::builder().column_spacing(16).row_spacing(16).halign(gtk::Align::Center).build();
    let mut items: Vec<(String, serde_json::Value)> = vec![];
    if temps {
        for (k, css) in [(2000, "#FF8B21"), (2700, "#FFC08C"), (4000, "#FFE3CC"), (6500, "#FFFFFF")] {
            items.push((css.into(), json!({"color_temp_kelvin": k})));
        }
    }
    if colours {
        for (rgb, css) in [([127, 172, 255], "#7FACFF"), ([215, 150, 255], "#D796FF"), ([255, 158, 243], "#FF9EF3"), ([255, 110, 84], "#FF6E54")] {
            items.push((css.into(), json!({"rgb_color": rgb})));
        }
    }
    for (i, (css, data)) in items.into_iter().enumerate() {
        let b = gtk::Button::builder().css_classes(["ha-swatch"]).build();
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&format!("button {{ background: {css}; }}"));
        #[allow(deprecated)]
        b.style_context().add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        let c2 = ctx.clone();
        b.connect_clicked(move |_| c2.call("light", "turn_on", data.clone()));
        grid.attach(&b, (i % 4) as i32, (i / 4) as i32, 1, 1);
    }
    grid.upcast()
}

/// The top of the sheet: close, the area and device above the name, the history (as Home
/// Assistant's chart button) and a menu with the favourite star and the logbook.
fn header(ctx: &Rc<Ctx>, d: &adw::Dialog, nav: &adw::NavigationView, id: &str) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ha-toolbar");
    bar.add_css_class("sheet");
    let close = crate::ui::home::bar_button("mdi-close-symbolic", t("Close"));
    {
        let d = d.clone();
        close.connect_clicked(move |_| {
            d.close();
        });
    }
    bar.append(&close);
    let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
    titles.set_hexpand(true);
    titles.set_valign(gtk::Align::Center);
    let crumb = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-breadcrumb"]).build();
    let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-main-title"]).build();
    titles.append(&crumb);
    titles.append(&name);
    bar.append(&titles);
    {
        let id = id.to_string();
        ctx.on_update(move |_| {
            let Some(c) = live::active() else { return };
            let area = c.area_of(&id).and_then(|a| c.area_name(&a));
            let device = c.device_of(&id).map(|(_, n)| n).filter(|n| !n.is_empty());
            let full = c.name(&id);
            // The entity's own name without the device's in front, like Home Assistant 2025+.
            let short = match &device {
                Some(dn) if full.starts_with(dn.as_str()) && full.len() > dn.len() => full[dn.len()..].trim().to_string(),
                _ => full.clone(),
            };
            let mut parts: Vec<String> = area.into_iter().collect();
            if let Some(dn) = device.filter(|dn| *dn != full) {
                parts.push(dn);
            }
            crumb.set_label(&parts.join(" ▸ "));
            crumb.set_visible(!parts.is_empty());
            name.set_label(if short.is_empty() { &full } else { &short });
        });
    }
    let hist = crate::ui::home::bar_button("mdi-chart-box-outline-symbolic", t("History"));
    {
        let (ctx, nav) = (ctx.clone(), nav.clone());
        hist.connect_clicked(move |_| history_page(&ctx, &nav));
    }
    if !matches!(id.split('.').next(), Some("camera" | "button" | "input_button" | "scene")) {
        bar.append(&hist);
    }
    // ⋮: favourite and the logbook.
    let group = gtk::gio::SimpleActionGroup::new();
    let is_fav = servers::active().is_some_and(|s| s.favourites.iter().any(|f| f == id));
    let fav = gtk::gio::SimpleAction::new_stateful("favourite", None, &is_fav.to_variant());
    {
        let id = id.to_string();
        fav.connect_activate(move |a, _| {
            let on = !a.state().and_then(|v| v.get::<bool>()).unwrap_or(false);
            a.set_state(&on.to_variant());
            let Some(s) = servers::active() else { return };
            servers::update(&s.id, |s| {
                s.favourites.retain(|f| *f != id);
                if on {
                    s.favourites.push(id.clone());
                }
            });
        });
    }
    group.add_action(&fav);
    let logbook = gtk::gio::SimpleAction::new("logbook", None);
    {
        // Weak: the sheet keeps this action (through its menu button).
        let (w, id, d) = (ctx.win.clone(), id.to_string(), d.downgrade());
        logbook.connect_activate(move |_, _| {
            if let Some(d) = d.upgrade() {
                d.close();
            }
            crate::ui::logbook::open_for(&w, &id);
        });
    }
    group.add_action(&logbook);
    let menu = gtk::gio::Menu::new();
    menu.append(Some(t("Favourite")), Some("info.favourite"));
    menu.append(Some(t("Activity")), Some("info.logbook"));
    let more = gtk::MenuButton::builder().icon_name("mdi-dots-vertical-symbolic").menu_model(&menu).css_classes(["ha-bar-button"]).valign(gtk::Align::Center).tooltip_text(t("More")).build();
    more.insert_action_group("info", Some(&group));
    if let Some(p) = more.popover() {
        p.add_css_class("ha-menu");
        p.set_has_arrow(false);
    }
    bar.append(&more);
    bar
}

/// The history and activity of the entity, as a page inside the sheet (Home Assistant's chart button).
fn history_page(ctx: &Rc<Ctx>, nav: &adw::NavigationView) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.add_css_class("sheet-body");
    if let Some(e) = ctx.entity() {
        history(ctx, &body, &e);
    }
    let more = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    {
        let (w, id) = (ctx.win.clone(), ctx.id.clone());
        more.append(&widgets::nav_row(t("Activity"), Some(t("What happened to it, and why")), Some("mdi-format-list-bulleted-type-symbolic"), move || {
            if let Some(d) = w.widget().visible_dialog() {
                d.close();
            }
            crate::ui::logbook::open_for(&w, &id);
        }));
    }
    body.append(&more);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ha-toolbar");
    bar.add_css_class("sheet");
    let back = crate::ui::home::bar_button("mdi-arrow-left-symbolic", t("Back"));
    {
        let nav = nav.clone();
        back.connect_clicked(move |_| {
            nav.pop();
        });
    }
    bar.append(&back);
    let tl = crate::ui::home::bar_title(t("History"));
    tl.set_hexpand(true);
    bar.append(&tl);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    tv.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&body).build()));
    nav.push(&adw::NavigationPage::builder().title(t("History")).child(&tv).build());
}

/// Opens the details of entity `id`, laid out like Home Assistant's: the big state and its big
/// control on top (or the state, its history and activity for sensors and the like), then its
/// other controls, then its attributes.
pub fn open(win: &Window, id: &str) {
    let Some(c) = live::active() else { return };
    let Some(e) = c.entity(id) else {
        win.toast(&f("{id} isn't in Home Assistant (any more).", &[("id", &id)]));
        return;
    };
    let ctx = Rc::new(Ctx { win: win.clone(), id: id.to_string(), updaters: RefCell::new(vec![]), touched: Cell::new(0), updating: Cell::new(false), big: Cell::new(false), modes: RefCell::new(None) });
    let d = adw::Dialog::builder().title(c.name(id)).content_width(460).content_height(780).build();
    let nav = adw::NavigationView::new();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
    body.add_css_class("sheet-body");
    let new_info = NEW_INFO.contains(&e.domain());
    if new_info {
        // The state in big letters and when it changed.
        let head = gtk::Box::new(gtk::Orientation::Vertical, 4);
        head.add_css_class("ha-state-info");
        let climate = matches!(e.domain(), "climate" | "water_heater" | "humidifier");
        let state = gtk::Label::builder().css_classes([if climate { "ha-climate-current" } else { "ha-big-state" }]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build();
        let when = gtk::Label::builder().css_classes([if climate { "ha-climate-caption" } else { "ha-state-when" }]).build();
        if climate {
            head.append(&when);
            head.append(&state);
        } else {
            head.append(&state);
            head.append(&when);
        }
        body.append(&head);
        ctx.on_update(move |e| {
            state.set_label(&match e.domain() {
                "media_player" => model::media_state(e),
                "light" if e.state == "on" && e.attr_f64("brightness").is_some() => format!("{:.0}%", e.attr_f64("brightness").unwrap_or(0.0) / 255.0 * 100.0),
                "climate" => e.attr_f64("current_temperature").map(|c| format!("{} {}", model::trim_num(c), live::active().map(|c| c.temperature_unit()).unwrap_or_default())).unwrap_or_else(|| model::state_text(e)),
                _ => model::state_text(e),
            });
            when.set_label(&if e.domain() == "climate" { t("Current temperature").to_string() } else { crate::fmt::relative(e.last_changed) });
        });
        if let Some(w) = big_control(&ctx, &e) {
            ctx.big.set(true);
            w.set_margin_top(8);
            body.append(&w);
            if matches!(e.domain(), "light" | "fan") && e.supported() & 1 != 0 || e.domain() == "light" && e.attr("supported_color_modes").as_array().is_some_and(|m| m.iter().any(|x| x != "onoff")) {
                body.append(&power_button(&ctx));
            }
        }
    } else {
        // Sensors and the like: icon, name and state in a row, then the history and activity.
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("ha-state-row");
        let icon = gtk::Image::builder().pixel_size(24).css_classes(["ha-row-icon"]).valign(gtk::Align::Center).build();
        let name = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-row-name"]).build();
        let state = gtk::Label::builder().xalign(1.0).css_classes(["ha-row-state"]).wrap(true).build();
        row.append(&icon);
        row.append(&name);
        row.append(&state);
        body.append(&row);
        {
            let id = id.to_string();
            ctx.on_update(move |e| {
                if let Some(c) = live::active() {
                    icon.set_icon_name(Some(crate::ui::lovelace::look::entity_icon(&c, e, None)));
                    crate::ui::lovelace::look::paint(&icon, crate::ui::lovelace::look::state_colour(e));
                    name.set_label(&c.name(&id));
                }
                state.set_label(&model::state_text(e));
            });
        }
    }
    match e.domain() {
        "light" => light(&ctx, &body, &e),
        "fan" => fan(&ctx, &body, &e),
        "cover" => cover(&ctx, &body, &e, false),
        "valve" => cover(&ctx, &body, &e, true),
        "climate" => climate(&ctx, &body, &e),
        "water_heater" => water_heater(&ctx, &body, &e),
        "humidifier" => humidifier(&ctx, &body, &e),
        "media_player" => media(&ctx, &body, &e),
        "lock" => lock(&ctx, &body, &e),
        "alarm_control_panel" => alarm(&ctx, &body, &e),
        "vacuum" => vacuum(&ctx, &body, &e, false),
        "lawn_mower" => vacuum(&ctx, &body, &e, true),
        "input_number" | "number" => number(&ctx, &body, &e),
        "input_text" | "text" => text(&ctx, &body, &e),
        "input_datetime" => datetime(&ctx, &body, &e),
        "weather" => weather(&ctx, &body, &e),
        _ => simple_actions(&ctx, &body, &e),
    }
    if !new_info && !matches!(e.domain(), "camera" | "button" | "input_button" | "scene") {
        history(&ctx, &body, &e);
        let more = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let (w, id2, d2) = (win.clone(), id.to_string(), d.clone());
        more.append(&widgets::nav_row(t("Activity"), Some(t("What happened to it, and why")), Some("mdi-format-list-bulleted-type-symbolic"), move || {
            d2.close();
            crate::ui::logbook::open_for(&w, &id2);
        }));
        body.append(&more);
    }
    attributes(&ctx, &body);
    // First fill, then every change.
    let run = {
        let ctx = ctx.clone();
        move || {
            if let Some(e) = ctx.entity() {
                ctx.updating.set(true);
                for f in ctx.updaters.borrow().iter() {
                    f(&e);
                }
                ctx.updating.set(false);
            }
        }
    };
    let bar = header(&ctx, &d, &nav, id);
    run();
    live::watch_entity(&body, id, run);
    // The updaters hold the sheet's widgets (and some the context): let go once it's closed.
    {
        let c = Rc::downgrade(&ctx);
        crate::ui::release::on_close(&body, move || {
            if let Some(c) = c.upgrade() {
                c.updaters.borrow_mut().clear();
                c.modes.replace(None);
            }
        });
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    tv.set_content(Some(&sc));
    nav.add(&adw::NavigationPage::builder().title(c.name(id)).child(&tv).build());
    d.set_child(Some(&nav));
    d.present(Some(win.widget()));
}
