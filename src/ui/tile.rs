// SPDX-License-Identifier: GPL-3.0-only
//! An entity's tile: its icon in a rounded square (in the accent when it's on), its name and state.
//! A tap on the icon does the quick thing (toggle, open, press, play); a tap anywhere else opens the
//! details. Cameras, weather and media players get a wide card with a picture or more to see.

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::i18n::{f, t};
use crate::live::{self, Entity};
use crate::model;
use crate::rt;
use crate::ui::window::Window;

/// Calls a service on an entity, asking first where that's wise (unlocking), with errors as toasts.
pub fn act(win: &Window, e: &Entity, domain: &str, service: &str, data: Value) {
    let go = {
        let (win, id, domain, service, data) = (win.clone(), e.id.clone(), domain.to_string(), service.to_string(), data.clone());
        move || {
            let (win, id, domain, service, data) = (win.clone(), id.clone(), domain.clone(), service.clone(), data.clone());
            rt::spawn_local(async move {
                let Some(c) = live::active() else { return };
                if let Err(e) = c.service(&domain, &service, Some(&id), data).await {
                    win.toast(&e.message());
                }
            });
        }
    };
    if model::needs_confirm(e, service) {
        let name = live::active().map(|c| c.name(&e.id)).unwrap_or_default();
        let (title, label) = match service {
            "open" => (f("Open {name}?", &[("name", &name)]), t("Open")),
            s if s.starts_with("alarm_disarm") => (f("Disarm {name}?", &[("name", &name)]), t("Disarm")),
            _ => (f("Unlock {name}?", &[("name", &name)]), t("lock|Unlock")),
        };
        crate::ui::widgets::confirm(win, &title, None, label, false, go);
    } else {
        go();
    }
}

/// The tap on an entity's icon.
pub fn quick(win: &Window, e: &Entity) {
    if !model::has_quick_action(e) {
        crate::ui::detail::open(win, &e.id);
        return;
    }
    let (d, s) = model::quick_action(e);
    act(win, e, &d, s, json!({}));
}

fn fill(icon: &gtk::Button, name: &gtk::Label, state: &gtk::Label, card: &gtk::Box, id: &str) {
    let Some(c) = live::active() else { return };
    let Some(e) = c.entity(id) else {
        state.set_label(t("Not found"));
        card.add_css_class("unavailable");
        return;
    };
    name.set_label(&c.name(id));
    state.set_label(&model::state_text(&e));
    icon.set_icon_name(model::icon(&e));
    for cls in ["on", "warm", "cold", "alert"] {
        icon.remove_css_class(cls);
    }
    if model::is_on(&e) {
        let cls = match (e.domain(), e.state.as_str()) {
            ("climate", "heat") | ("water_heater", _) => "warm",
            ("climate", "cool") => "cold",
            ("alarm_control_panel", "triggered") | ("lock", "jammed") => "alert",
            ("binary_sensor", _) if matches!(e.device_class(), "smoke" | "gas" | "carbon_monoxide" | "moisture" | "problem" | "safety" | "tamper") => "alert",
            _ => "on",
        };
        icon.add_css_class(cls);
    }
    if e.unavailable() {
        card.add_css_class("unavailable");
    } else {
        card.remove_css_class("unavailable");
    }
    icon.set_tooltip_text(Some(&if model::has_quick_action(&e) { t("Quick action") } else { t("Details") }.to_string()));
}

/// The usual square-ish tile.
pub fn tile(win: &Window, id: &str) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card.add_css_class("tile");
    let icon = gtk::Button::builder().icon_name("homectrl-binary-symbolic").css_classes(["tile-icon"]).valign(gtk::Align::Center).build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).lines(2).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["tile-name"]).build();
    let state = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build();
    text.append(&name);
    text.append(&state);
    card.append(&icon);
    card.append(&text);
    let button = gtk::Button::builder().css_classes(["tile-button"]).child(&card).build();
    fill(&icon, &name, &state, &card, id);
    {
        let (icon, name, state, card, id2) = (icon.clone(), name.clone(), state.clone(), card.clone(), id.to_string());
        live::watch_entity(&button, id, move || fill(&icon, &name, &state, &card, &id2));
    }
    {
        let (w, id) = (win.clone(), id.to_string());
        icon.connect_clicked(move |_| {
            if let Some(e) = live::active().and_then(|c| c.entity(&id)) {
                quick(&w, &e);
            }
        });
    }
    {
        let (w, id) = (win.clone(), id.to_string());
        button.connect_clicked(move |_| crate::ui::detail::open(&w, &id));
    }
    button.upcast()
}

/// Whether the entity gets a wide card instead of a tile.
pub fn is_wide(domain: &str) -> bool {
    matches!(domain, "camera" | "weather" | "media_player")
}

/// A wide card: a camera's picture, the weather, or what's playing.
pub fn wide(win: &Window, id: &str) -> gtk::Widget {
    let domain = id.split('.').next().unwrap_or("");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("tile");
    card.add_css_class("wide-tile");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let icon = gtk::Button::builder().icon_name("homectrl-binary-symbolic").css_classes(["tile-icon"]).valign(gtk::Align::Center).build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build();
    let state = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build();
    text.append(&name);
    text.append(&state);
    top.append(&icon);
    top.append(&text);
    let button = gtk::Button::builder().css_classes(["tile-button"]).child(&card).build();
    match domain {
        "camera" => {
            let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["camera-thumb"]).height_request(180).build();
            pic.set_overflow(gtk::Overflow::Hidden);
            card.append(&pic);
            card.append(&top);
            crate::ui::camera::keep_fresh(&pic, id, 10);
        }
        "weather" => {
            card.append(&top);
            let big = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let temp = gtk::Label::builder().css_classes(["big-number"]).xalign(0.0).build();
            let unit = gtk::Label::builder().css_classes(["big-unit"]).valign(gtk::Align::Start).margin_top(10).build();
            let extra = gtk::Label::builder().css_classes(["meta"]).xalign(1.0).hexpand(true).valign(gtk::Align::End).justify(gtk::Justification::Right).margin_bottom(10).build();
            big.append(&temp);
            big.append(&unit);
            big.append(&extra);
            card.append(&big);
            let fill_w = {
                let (temp, unit, extra, id) = (temp.clone(), unit.clone(), extra.clone(), id.to_string());
                move || {
                    let Some(e) = live::active().and_then(|c| c.entity(&id)) else { return };
                    temp.set_label(&e.attr_f64("temperature").map(model::trim_num).unwrap_or_else(|| "–".into()));
                    unit.set_label(e.attr_str("temperature_unit").unwrap_or("°"));
                    let mut parts = vec![];
                    if let Some(h) = e.attr_f64("humidity") {
                        parts.push(format!("{} {} %", t("Humidity"), model::trim_num(h)));
                    }
                    if let Some(w) = e.attr_f64("wind_speed") {
                        parts.push(format!("{} {} {}", t("Wind"), model::trim_num(w), e.attr_str("wind_speed_unit").unwrap_or("")));
                    }
                    extra.set_label(&parts.join("\n"));
                }
            };
            fill_w();
            live::watch_entity(&button, id, fill_w);
        }
        _ => {
            // Media: artwork, title and play/pause.
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let art = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["picture"]).width_request(64).height_request(64).build();
            art.set_overflow(gtk::Overflow::Hidden);
            row.append(&art);
            row.append(&top);
            top.set_hexpand(true);
            card.append(&row);
            let controls = gtk::Box::builder().spacing(10).halign(gtk::Align::Start).build();
            let prev = gtk::Button::builder().icon_name("media-skip-backward-symbolic").css_classes(["circle-control"]).tooltip_text(t("Previous")).build();
            let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").css_classes(["circle-control", "on"]).tooltip_text(t("Play or pause")).build();
            let next = gtk::Button::builder().icon_name("media-skip-forward-symbolic").css_classes(["circle-control"]).tooltip_text(t("Next")).build();
            controls.append(&prev);
            controls.append(&play);
            controls.append(&next);
            card.append(&controls);
            for (b, svc) in [(&prev, "media_previous_track"), (&play, "media_play_pause"), (&next, "media_next_track")] {
                let (w, id) = (win.clone(), id.to_string());
                b.connect_clicked(move |_| {
                    if let Some(e) = live::active().and_then(|c| c.entity(&id)) {
                        act(&w, &e, "media_player", svc, json!({}));
                    }
                });
            }
            let last_pic = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
            let fill_m = {
                let (art, play, prev, next, id) = (art.clone(), play.clone(), prev.clone(), next.clone(), id.to_string());
                move || {
                    let Some(e) = live::active().and_then(|c| c.entity(&id)) else { return };
                    play.set_icon_name(if e.state == "playing" { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
                    let sf = e.supported();
                    prev.set_sensitive(sf & 16 != 0 && !e.unavailable());
                    next.set_sensitive(sf & 32 != 0 && !e.unavailable());
                    play.set_sensitive(!e.unavailable() && e.state != "off");
                    let p = e.attr_str("entity_picture").unwrap_or("").to_string();
                    if *last_pic.borrow() != p {
                        last_pic.replace(p.clone());
                        crate::ui::camera::load_picture(&art, &p);
                    }
                    art.set_visible(!p.is_empty());
                }
            };
            fill_m();
            live::watch_entity(&button, id, fill_m);
        }
    }
    fill(&icon, &name, &state, &card, id);
    {
        let (icon, name, state, card2, id2) = (icon.clone(), name.clone(), state.clone(), card.clone(), id.to_string());
        live::watch_entity(&button, id, move || fill(&icon, &name, &state, &card2, &id2));
    }
    {
        let (w, id) = (win.clone(), id.to_string());
        icon.connect_clicked(move |_| {
            if let Some(e) = live::active().and_then(|c| c.entity(&id)) {
                quick(&w, &e);
            }
        });
    }
    {
        let (w, id, domain) = (win.clone(), id.to_string(), domain.to_string());
        button.connect_clicked(move |_| {
            if domain == "camera" {
                crate::ui::camera::open(&w, &id);
            } else {
                crate::ui::detail::open(&w, &id);
            }
        });
    }
    let _ = glib::Propagation::Proceed;
    button.upcast()
}
