// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's big controls, drawn natively in the Ctrl colours: the circular thermostat dial
//! (ha-state-control-climate-temperature: an arc with one or two handles, the target in big
//! numbers, − and + below), the tall vertical slider (lights' brightness, covers' position, fans'
//! speed: ha-control-slider) and the tall switch (ha-control-switch).

use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::json;

use crate::i18n::t;
use crate::live::{self, Entity};
use crate::model;
use crate::theme::{self, Rgb};
use crate::ui::window::Window;

fn set(cr: &gtk::cairo::Context, c: (f64, f64, f64), a: f64) {
    cr.set_source_rgba(c.0, c.1, c.2, a);
}

fn rgb(c: Rgb) -> (f64, f64, f64) {
    (c.0 as f64, c.1 as f64, c.2 as f64)
}

fn hex(v: u32) -> (f64, f64, f64) {
    (((v >> 16) & 255) as f64 / 255.0, ((v >> 8) & 255) as f64 / 255.0, (v & 255) as f64 / 255.0)
}

/// Home Assistant's colours for climate modes and actions.
pub fn mode_colour(mode: &str) -> (f64, f64, f64) {
    match mode {
        "heat" | "heating" => hex(0xFF8100),
        "cool" | "cooling" => hex(0x2B9AF9),
        "heat_cool" => hex(0x8F6FD8),
        "auto" => hex(0x008000),
        "dry" | "drying" => hex(0xEFBD07),
        "fan_only" | "fan" => hex(0x8A8A8A),
        _ => hex(0x8A8A8A),
    }
}

fn entity(id: &str) -> Option<Entity> {
    live::active().and_then(|c| c.entity(id))
}

fn call(win: &Window, id: &str, domain: &str, service: &str, data: serde_json::Value) {
    if let Some(e) = entity(id) {
        crate::ui::tile::act(win, &e, domain, service, data);
    }
}

// ---------------------------------------------------------------- the thermostat dial

/// The angle of the arc's start (135°) and its sweep (270°), as in Home Assistant.
const START: f64 = 0.75 * PI;
const SWEEP: f64 = 1.5 * PI;

struct DialState {
    min: f64,
    max: f64,
    step: f64,
    /// One target, or low and high.
    low: Option<f64>,
    high: Option<f64>,
    target: Option<f64>,
    current: Option<f64>,
    mode: String,
    /// Which handle a drag moves: 0 target/low, 1 high.
    dragging: Option<usize>,
    /// When you last changed it (server updates wait a little).
    touched: i64,
}

/// The circular thermostat of a climate or water heater entity, `size` pixels wide.
pub fn climate_dial(win: &Window, id: &str, size: i32) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("ha-dial");
    let overlay = gtk::Overlay::new();
    let area = gtk::DrawingArea::builder().content_width(size).content_height(size).halign(gtk::Align::Center).build();
    overlay.set_child(Some(&area));
    // The middle: the mode, the target in big numbers, the current temperature.
    let mid = gtk::Box::new(gtk::Orientation::Vertical, 2);
    mid.set_halign(gtk::Align::Center);
    mid.set_valign(gtk::Align::Center);
    mid.set_can_target(false);
    let mode_l = gtk::Label::builder().css_classes(["ha-dial-mode"]).build();
    let big = gtk::Box::builder().spacing(16).halign(gtk::Align::Center).build();
    let cur_l = gtk::Label::builder().css_classes(["ha-dial-current"]).build();
    let cur_box = gtk::Box::builder().spacing(4).halign(gtk::Align::Center).build();
    cur_box.append(&gtk::Image::builder().icon_name("mdi-thermometer-symbolic").pixel_size(16).css_classes(["dim-label"]).build());
    cur_box.append(&cur_l);
    mid.append(&mode_l);
    mid.append(&big);
    mid.append(&cur_box);
    overlay.add_overlay(&mid);
    root.append(&overlay);
    // Over the bottom fifth of the dial, as Home Assistant's (an overlay: a negative margin would
    // make the row's size negative, which GTK warns about).
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    buttons.set_halign(gtk::Align::Center);
    buttons.set_valign(gtk::Align::Start);
    buttons.set_margin_top(size - size / 5);
    let minus = gtk::Button::builder().icon_name("mdi-minus-symbolic").tooltip_text(t("Lower")).css_classes(["ha-dial-button"]).valign(gtk::Align::Center).build();
    let plus = gtk::Button::builder().icon_name("mdi-plus-symbolic").tooltip_text(t("Higher")).css_classes(["ha-dial-button"]).valign(gtk::Align::Center).build();
    buttons.append(&minus);
    buttons.append(&plus);
    overlay.add_overlay(&buttons);
    let (minus_c, plus_c) = (minus.clone(), plus.clone());
    let st = Rc::new(RefCell::new(DialState { min: 7.0, max: 35.0, step: 0.5, low: None, high: None, target: None, current: None, mode: String::new(), dragging: None, touched: 0 }));
    let unit = live::active().map(|c| c.temperature_unit()).unwrap_or_else(|| "°C".into());
    let show = {
        let (st, big, mode_l, cur_l, area, unit, minus_c, plus_c) = (st.clone(), big.clone(), mode_l.clone(), cur_l.clone(), area.clone(), unit.clone(), minus_c.clone(), plus_c.clone());
        Rc::new(move || {
            let s = st.borrow();
            // Home Assistant's big number: the whole degrees, with the unit above the decimals.
            let group = |v: f64, dim: bool| -> gtk::Box {
                let g = gtk::Box::new(gtk::Orientation::Horizontal, 2);
                let whole = gtk::Label::builder().label(format!("{}", v.trunc() as i64)).css_classes(["ha-big-number"]).build();
                g.append(&whole);
                let side = gtk::Box::new(gtk::Orientation::Vertical, 0);
                side.set_valign(gtk::Align::Center);
                side.append(&gtk::Label::builder().label(&unit).xalign(0.0).css_classes(["ha-big-unit"]).build());
                if s.step < 1.0 {
                    side.append(&gtk::Label::builder().label(format!(".{}", ((v.fract().abs() * 10.0).round() as i64) % 10)).xalign(0.0).css_classes(["ha-big-decimal"]).build());
                }
                g.append(&side);
                if dim {
                    g.add_css_class("dim-label");
                }
                g
            };
            while let Some(c) = big.first_child() {
                big.remove(&c);
            }
            match (s.low, s.high, s.target) {
                (Some(l), Some(h), None) => {
                    big.append(&group(l, false));
                    big.append(&group(h, true));
                }
                (_, _, Some(v)) => big.append(&group(v, false)),
                _ => big.append(&gtk::Label::builder().label("–").css_classes(["ha-big-number"]).build()),
            }
            mode_l.set_label(model::hvac_text(&s.mode));
            cur_l.set_label(&s.current.map(|c| format!("{} {unit}", model::trim_num(c))).unwrap_or_default());
            // − and + in the colour of what they move (heating, cooling).
            for b in [&minus_c, &plus_c] {
                for c in ["heat", "cool"] {
                    b.remove_css_class(c);
                }
            }
            match (s.low.is_some() && s.target.is_none(), s.mode.as_str()) {
                (true, _) => {
                    minus_c.add_css_class("heat");
                    plus_c.add_css_class("heat");
                }
                (false, "heat") => {
                    minus_c.add_css_class("heat");
                    plus_c.add_css_class("heat");
                }
                (false, "cool") => {
                    minus_c.add_css_class("cool");
                    plus_c.add_css_class("cool");
                }
                _ => {}
            }
            area.queue_draw();
        })
    };
    // Reading the entity.
    {
        let (st, show, id2) = (st.clone(), show.clone(), id.to_string());
        let read = move || {
            let id = &id2;
            let Some(e) = entity(id) else { return };
            let mut s = st.borrow_mut();
            if s.dragging.is_some() || glib::monotonic_time() / 1000 - s.touched < 2500 {
                return;
            }
            s.min = e.attr_f64("min_temp").unwrap_or(7.0);
            s.max = e.attr_f64("max_temp").unwrap_or(35.0).max(s.min + 1.0);
            s.step = e.attr_f64("target_temp_step").unwrap_or(if e.attr_str("temperature_unit") == Some("°F") || unit_is_f() { 1.0 } else { 0.5 });
            s.target = e.attr_f64("temperature");
            s.low = e.attr_f64("target_temp_low");
            s.high = e.attr_f64("target_temp_high");
            if s.target.is_some() {
                s.low = None;
                s.high = None;
            }
            s.current = e.attr_f64("current_temperature");
            s.mode = e.state.clone();
            drop(s);
            show();
        };
        read();
        live::watch_entity(&root, id, read);
    }
    // Sending a second after the last change.
    let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let send = {
        let (st, win, id, pending) = (st.clone(), win.clone(), id.to_string(), pending.clone());
        Rc::new(move || {
            if let Some(p) = pending.take() {
                p.remove();
            }
            let (st, win, id, p2) = (st.clone(), win.clone(), id.clone(), pending.clone());
            pending.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
                p2.set(None);
                let s = st.borrow();
                let domain = id.split('.').next().unwrap_or("climate").to_string();
                let data = match (s.low, s.high, s.target) {
                    (Some(l), Some(h), None) => json!({"target_temp_low": l, "target_temp_high": h}),
                    (_, _, Some(v)) => json!({"temperature": v}),
                    _ => return,
                };
                call(&win, &id, &domain, "set_temperature", data);
            })));
        })
    };
    // − and + move the target (in heat/cool the low one when heating, else the high one).
    for (b, sign) in [(&minus, -1.0), (&plus, 1.0)] {
        let (st, show, send) = (st.clone(), show.clone(), send.clone());
        b.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                let (min, max, step) = (s.min, s.max, s.step);
                let bump = |v: f64| (((v + sign * step) / step).round() * step).clamp(min, max);
                if let Some(v) = s.target {
                    s.target = Some(bump(v));
                } else if let (Some(l), Some(h)) = (s.low, s.high) {
                    if sign < 0.0 { s.low = Some(bump(l).min(h)) } else { s.high = Some(bump(h).max(l)) }
                }
                s.touched = glib::monotonic_time() / 1000;
            }
            crate::app::haptic("button-pressed");
            show();
            send();
        });
    }
    // Drawing: the track, the coloured part, the handles and the current temperature.
    {
        let st = st.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let s = st.borrow();
            let pal = theme::palette();
            let (w, h) = (w as f64, h as f64);
            let thick = (w.min(h) * 0.075).max(12.0);
            let r = w.min(h) / 2.0 - thick / 2.0 - 4.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            let ang = |v: f64| START + SWEEP * ((v - s.min) / (s.max - s.min)).clamp(0.0, 1.0);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_line_width(thick);
            set(cr, rgb(pal.track), 1.0);
            cr.arc(cx, cy, r, START, START + SWEEP);
            let _ = cr.stroke();
            let off = matches!(s.mode.as_str(), "off" | "unavailable" | "unknown" | "");
            let heat = mode_colour("heat");
            let cool = mode_colour("cool");
            let mut handles: Vec<(f64, (f64, f64, f64))> = vec![];
            match (s.low, s.high, s.target) {
                (Some(l), Some(hh), None) => {
                    set(cr, heat, if off { 0.3 } else { 0.7 });
                    cr.arc(cx, cy, r, START, ang(l));
                    let _ = cr.stroke();
                    set(cr, cool, if off { 0.3 } else { 0.7 });
                    cr.arc(cx, cy, r, ang(hh), START + SWEEP);
                    let _ = cr.stroke();
                    handles.push((ang(l), heat));
                    handles.push((ang(hh), cool));
                }
                (_, _, Some(v)) => {
                    let c = if off { rgb(pal.muted) } else { mode_colour(&s.mode) };
                    if s.mode == "cool" {
                        set(cr, c, 0.7);
                        cr.arc(cx, cy, r, ang(v), START + SWEEP);
                    } else {
                        set(cr, c, 0.7);
                        cr.arc(cx, cy, r, START, ang(v));
                    }
                    let _ = cr.stroke();
                    handles.push((ang(v), c));
                }
                _ => {}
            }
            // The current temperature: a small dot on the track.
            if let Some(cur) = s.current {
                let a = ang(cur);
                set(cr, rgb(pal.muted), 1.0);
                cr.arc(cx + r * a.cos(), cy + r * a.sin(), thick * 0.18, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
            for (a, c) in handles {
                let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
                set(cr, c, 1.0);
                cr.arc(x, y, thick * 0.62, 0.0, 2.0 * PI);
                let _ = cr.fill();
                set(cr, (1.0, 1.0, 1.0), 1.0);
                cr.arc(x, y, thick * 0.46, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
        });
    }
    // Dragging a handle along the arc.
    {
        let drag = gtk::GestureDrag::new();
        let start_xy: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
        let value_at = {
            let (st, area) = (st.clone(), area.clone());
            move |x: f64, y: f64| -> Option<f64> {
                let s = st.borrow();
                let (w, h) = (area.width() as f64, area.height() as f64);
                let mut a = (y - h / 2.0).atan2(x - w / 2.0);
                while a < START - 0.25 * PI {
                    a += 2.0 * PI;
                }
                let f = ((a - START) / SWEEP).clamp(0.0, 1.0);
                let v = s.min + f * (s.max - s.min);
                Some(((v / s.step).round() * s.step).clamp(s.min, s.max))
            }
        };
        let value_at = Rc::new(value_at);
        {
            let (st, value_at, start_xy) = (st.clone(), value_at.clone(), start_xy.clone());
            drag.connect_drag_begin(move |_, x, y| {
                start_xy.set((x, y));
                let Some(v) = value_at(x, y) else { return };
                let mut s = st.borrow_mut();
                s.dragging = Some(match (s.low, s.high) {
                    (Some(l), Some(h)) if s.target.is_none() => usize::from((v - h).abs() < (v - l).abs()),
                    _ => 0,
                });
            });
        }
        let apply = {
            let (st, show, value_at) = (st.clone(), show.clone(), value_at.clone());
            Rc::new(move |x: f64, y: f64| {
                let Some(v) = value_at(x, y) else { return };
                {
                    let mut s = st.borrow_mut();
                    match s.dragging {
                        Some(1) => s.high = Some(v.max(s.low.unwrap_or(v))),
                        Some(_) if s.target.is_some() => s.target = Some(v),
                        Some(_) => s.low = Some(v.min(s.high.unwrap_or(v))),
                        None => return,
                    }
                    s.touched = glib::monotonic_time() / 1000;
                }
                show();
            })
        };
        {
            let (apply, start_xy) = (apply.clone(), start_xy.clone());
            drag.connect_drag_update(move |_, dx, dy| {
                let (x, y) = start_xy.get();
                apply(x + dx, y + dy);
            });
        }
        {
            let (st, send, start_xy) = (st.clone(), send.clone(), start_xy.clone());
            drag.connect_drag_end(move |_, dx, dy| {
                let (x, y) = start_xy.get();
                apply(x + dx, y + dy);
                st.borrow_mut().dragging = None;
                send();
            });
        }
        area.add_controller(drag);
    }
    root.upcast()
}

fn unit_is_f() -> bool {
    live::active().is_some_and(|c| c.temperature_unit() == "°F")
}

// ---------------------------------------------------------------- the tall slider and switch

/// A tall rounded slider (ha-control-slider): filled from the bottom to `value` (0–100), dragged
/// up and down; `send` gets the value when you let go. Returns the widget and a setter.
pub fn tall_slider(colour: Rc<dyn Fn() -> (f64, f64, f64)>, send: impl Fn(f64) + 'static) -> (gtk::DrawingArea, Rc<dyn Fn(f64)>) {
    let area = gtk::DrawingArea::builder().content_width(130).content_height(320).halign(gtk::Align::Center).css_classes(["ha-tall-slider"]).build();
    let value = Rc::new(Cell::new(0.0f64));
    let dragging = Rc::new(Cell::new(false));
    {
        let (value, colour) = (value.clone(), colour.clone());
        area.set_draw_func(move |_, cr, w, h| {
            let pal = theme::palette();
            let (w, h) = (w as f64, h as f64);
            let r = 36.0f64.min(w / 2.0);
            let rounded = |cr: &gtk::cairo::Context, x: f64, y: f64, ww: f64, hh: f64, rr: f64| {
                let rr = rr.min(ww / 2.0).min(hh / 2.0);
                cr.new_sub_path();
                cr.arc(x + ww - rr, y + rr, rr, -PI / 2.0, 0.0);
                cr.arc(x + ww - rr, y + hh - rr, rr, 0.0, PI / 2.0);
                cr.arc(x + rr, y + hh - rr, rr, PI / 2.0, PI);
                cr.arc(x + rr, y + rr, rr, PI, 1.5 * PI);
                cr.close_path();
            };
            let c = colour();
            set(cr, c, 0.25);
            rounded(cr, 0.0, 0.0, w, h, r);
            let _ = cr.fill();
            let v = value.get().clamp(0.0, 100.0);
            if v > 0.0 {
                let fh = (h * v / 100.0).max(r);
                cr.save().ok();
                rounded(cr, 0.0, 0.0, w, h, r);
                cr.clip();
                set(cr, c, 1.0);
                rounded(cr, 0.0, h - fh, w, fh, r * 0.5);
                cr.rectangle(0.0, h - fh + r, w, fh - r);
                let _ = cr.fill();
                // The handle: a short bar near the top of the filled part.
                set(cr, (1.0, 1.0, 1.0), 1.0);
                let y = h - fh + 18.0;
                cr.set_line_width(4.0);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.move_to(w * 0.3, y);
                cr.line_to(w * 0.7, y);
                let _ = cr.stroke();
                cr.restore().ok();
            }
            let _ = pal;
        });
    }
    let setter: Rc<dyn Fn(f64)> = {
        let (value, area, dragging) = (value.clone(), area.clone(), dragging.clone());
        Rc::new(move |v: f64| {
            if !dragging.get() {
                value.set(v);
                area.queue_draw();
            }
        })
    };
    let drag = gtk::GestureDrag::new();
    let start_y = Rc::new(Cell::new(0.0));
    let send = Rc::new(send);
    {
        let (value, area, dragging, start_y) = (value.clone(), area.clone(), dragging.clone(), start_y.clone());
        drag.connect_drag_begin(move |_, _, y| {
            dragging.set(true);
            start_y.set(y);
            let h = area.height() as f64;
            value.set(((h - y) / h * 100.0).clamp(0.0, 100.0).round());
            area.queue_draw();
        });
    }
    {
        let (value, area, start_y) = (value.clone(), area.clone(), start_y.clone());
        drag.connect_drag_update(move |_, _, dy| {
            let h = area.height() as f64;
            value.set(((h - (start_y.get() + dy)) / h * 100.0).clamp(0.0, 100.0).round());
            area.queue_draw();
        });
    }
    {
        let (value, dragging) = (value.clone(), dragging.clone());
        drag.connect_drag_end(move |_, _, _| {
            dragging.set(false);
            crate::app::haptic("button-released");
            send(value.get());
        });
    }
    area.add_controller(drag);
    area.update_property(&[gtk::accessible::Property::Label(t("Slider"))]);
    (area, setter)
}

/// The tall on/off switch (ha-control-switch): the lower half is the knob when off, the upper
/// half when on; a tap flips it.
pub fn tall_switch(colour: Rc<dyn Fn() -> (f64, f64, f64)>, on_toggle: impl Fn(bool) + 'static) -> (gtk::DrawingArea, Rc<dyn Fn(bool)>) {
    let area = gtk::DrawingArea::builder().content_width(130).content_height(320).halign(gtk::Align::Center).css_classes(["ha-tall-slider"]).build();
    let on = Rc::new(Cell::new(false));
    {
        let (on, colour) = (on.clone(), colour.clone());
        area.set_draw_func(move |_, cr, w, h| {
            let pal = theme::palette();
            let (w, h) = (w as f64, h as f64);
            let r = 36.0f64.min(w / 2.0);
            let rounded = |x: f64, y: f64, ww: f64, hh: f64, rr: f64| {
                cr.new_sub_path();
                cr.arc(x + ww - rr, y + rr, rr, -PI / 2.0, 0.0);
                cr.arc(x + ww - rr, y + hh - rr, rr, 0.0, PI / 2.0);
                cr.arc(x + rr, y + hh - rr, rr, PI / 2.0, PI);
                cr.arc(x + rr, y + rr, rr, PI, 1.5 * PI);
                cr.close_path();
            };
            let lit = on.get();
            let c = colour();
            if lit {
                set(cr, c, 1.0);
            } else {
                set(cr, rgb(pal.track), 1.0);
            }
            rounded(0.0, 0.0, w, h, r);
            let _ = cr.fill();
            let pad = 6.0;
            let kh = h / 2.0 - pad;
            let ky = if lit { pad } else { h / 2.0 };
            if lit {
                set(cr, (1.0, 1.0, 1.0), 1.0);
            } else {
                set(cr, rgb(pal.muted), 1.0);
            }
            rounded(pad, ky, w - 2.0 * pad, kh, r - pad);
            let _ = cr.fill();
            // A small mark in the knob: a dot when off, a bar when on.
            if lit {
                set(cr, c, 1.0);
                cr.set_line_width(4.0);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.move_to(w / 2.0, ky + kh / 2.0 - 12.0);
                cr.line_to(w / 2.0, ky + kh / 2.0 + 12.0);
                let _ = cr.stroke();
            } else {
                set(cr, (1.0, 1.0, 1.0), 1.0);
                cr.set_line_width(3.0);
                cr.arc(w / 2.0, ky + kh / 2.0, 12.0, 0.0, 2.0 * PI);
                let _ = cr.stroke();
            }
        });
    }
    let setter: Rc<dyn Fn(bool)> = {
        let (on, area) = (on.clone(), area.clone());
        Rc::new(move |v: bool| {
            on.set(v);
            area.queue_draw();
        })
    };
    let click = gtk::GestureClick::new();
    {
        let (on, area) = (on.clone(), area.clone());
        click.connect_released(move |_, _, _, _| {
            let v = !on.get();
            on.set(v);
            area.queue_draw();
            crate::app::haptic("button-pressed");
            on_toggle(v);
        });
    }
    area.add_controller(click);
    area.update_property(&[gtk::accessible::Property::Label(t("On or off"))]);
    (area, setter)
}

/// The colour of an entity in its state (Home Assistant's state colours), for the big controls.
pub fn state_rgb(e: &Entity) -> (f64, f64, f64) {
    if e.domain() == "light"
        && let Some(c) = e.attr("rgb_color").as_array().filter(|a| a.len() == 3) {
            let v: Vec<f64> = c.iter().map(|x| x.as_f64().unwrap_or(0.0) / 255.0).collect();
            return (v[0], v[1], v[2]);
        }
    let class = crate::ui::lovelace::look::state_colour(e).unwrap_or("hc-accent");
    if class == "hc-accent" {
        return rgb(theme::palette().accent);
    }
    crate::ui::lovelace::cards::rgb_of(class)
}
