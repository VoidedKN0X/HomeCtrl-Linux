// SPDX-License-Identifier: GPL-3.0-only
//! Dashboard views and cards, drawn natively with Home Assistant's meaning: sections (a 12-column
//! grid per section, headings, badges on top), masonry, panel and sidebar views (one column on a
//! phone), and the cards: tile (with features), entities (with its special rows), button, glance,
//! heading, entity, sensor, gauge, history and statistics graphs, thermostat, humidifier, light,
//! media control, weather forecast, alarm panel, area, picture cards, markdown (with templates),
//! logbook, to-do list, calendar, grid and stacks, conditional, web pages (opened in the browser).
//! Anything else, custom cards included, becomes a tidy card with the entities it mentions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use super::action::{self, Default as D};
use super::fit::{ButtonCard, Fit, ScaledIcon, SectionGrid, fit};
use super::{Ctx, cond, follow, look, markdown};
use crate::api;
use crate::i18n::{f, t};
use crate::live::{self, Entity};
use crate::model;
use crate::rt;
use crate::ui::widgets;

// ---------------------------------------------------------------- helpers

/// The entity of a card or row: `"light.x"` or `{entity: "light.x"}`.
pub(crate) fn ent(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.contains('.') => Some(s.clone()),
        Value::Object(o) => o.get("entity").and_then(|e| e.as_str()).filter(|s| s.contains('.')).map(str::to_owned),
        _ => None,
    }
}

pub(crate) fn entity(id: &str) -> Option<Entity> {
    live::active().and_then(|c| c.entity(id))
}

/// The name to show: the card's, else the entity's.
pub(crate) fn name_of(cfg: &Value, id: &str) -> String {
    match cfg["name"].as_str() {
        Some(n) => n.to_string(),
        None => live::active().map(|c| c.name(id)).unwrap_or_else(|| id.to_string()),
    }
}

pub(crate) fn icon_of(e: &Entity, cfg: &Value) -> &'static str {
    match live::active() {
        Some(c) => look::entity_icon(&c, e, cfg["icon"].as_str()),
        None => cfg["icon"].as_str().and_then(look::mdi).unwrap_or_else(|| model::icon(e)),
    }
}

pub(crate) fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    for c in classes {
        l.add_css_class(c);
    }
    l
}

/// A card: the Ctrl surface with rounded corners.
pub(crate) fn frame() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.add_css_class("ha-card");
    b
}

/// A card with its title (when it has one).
pub(crate) fn titled(cfg: &Value) -> gtk::Box {
    let b = frame();
    if let Some(title) = cfg["title"].as_str().filter(|s| !s.is_empty()) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if let Some(i) = cfg["icon"].as_str().and_then(look::mdi) {
            row.append(&gtk::Image::from_icon_name(i));
        }
        let l = label(title, &["card-title"]);
        l.set_hexpand(true);
        row.append(&l);
        b.append(&row);
    }
    b
}

/// The state text, with the card's `attribute`, prefix and suffix when set.
fn state_of(e: &Entity, cfg: &Value) -> String {
    if let Some(a) = cfg["attribute"].as_str() {
        let v = e.attr(a);
        let s = match v {
            Value::Number(n) => n.as_f64().map(model::trim_num).unwrap_or_default(),
            Value::String(s) => s.clone(),
            Value::Null => t("Unknown").to_string(),
            other => other.to_string(),
        };
        return format!("{}{}{}", cfg["prefix"].as_str().unwrap_or(""), s, cfg["suffix"].as_str().unwrap_or(""));
    }
    let mut s = model::state_text(e);
    if let Some(u) = cfg["unit"].as_str() {
        if let Ok(v) = e.state.parse::<f64>() {
            s = format!("{} {u}", model::trim_num(v));
        }
    }
    s
}

/// What a tile or row shows under the name (`state_content`: state, last-changed, attributes).
pub(crate) fn state_content(e: &Entity, cfg: &Value) -> String {
    let items: Vec<String> = match &cfg["state_content"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
        _ => return state_only(e),
    };
    items
        .iter()
        .filter_map(|k| match k.as_str() {
            "state" => Some(state_only(e)),
            // Temperatures and humidity with their unit, as Home Assistant shows attributes.
            "temperature" | "current_temperature" | "target_temperature" | "dew_point" | "apparent_temperature" => e.attr_f64(k).map(|v| {
                let unit = e.attr_str("temperature_unit").map(str::to_owned).or_else(|| live::active().map(|c| c.temperature_unit())).unwrap_or_default();
                format!("{} {unit}", model::trim_num(v))
            }),
            "humidity" | "current_humidity" | "current_position" | "current_tilt_position" | "percentage" => e.attr_f64(k).map(|v| model::percent(&model::trim_num(v))),
            "last_changed" | "last-changed" => Some(crate::fmt::relative(e.last_changed)),
            "last_updated" | "last-updated" => Some(crate::fmt::relative(e.last_updated)),
            a => match e.attr(a) {
                Value::Null => None,
                Value::Number(n) => n.as_f64().map(model::trim_num),
                Value::String(s) => Some(s.clone()),
                v => Some(v.to_string()),
            },
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The state alone, in words (what a tile shows by default): a media player's "Playing", the
/// weather's "Rainy".
fn state_only(e: &Entity) -> String {
    match e.domain() {
        "media_player" => model::media_state(e),
        "weather" => model::weather_text(&e.state).to_string(),
        _ => model::state_text(e),
    }
}

/// The colour class for an entity's icon: the card's colour while it's active, else its state colour.
pub(crate) fn colour(e: &Entity, cfg: &Value) -> Option<&'static str> {
    let sc = look::state_colour(e)?;
    match cfg["color"].as_str() {
        Some(c) if !c.is_empty() && c != "state" => look::named(c).or(Some(sc)),
        _ => Some(sc),
    }
}

/// A note in a card (dimmed, wrapping).
pub(crate) fn note(text: &str) -> gtk::Label {
    widgets::label(text, &["dim-label", "card-note"])
}

/// A picture from a dashboard: on the server (with the sign-in), or on another site (without).
pub fn load_image(pic: &gtk::Picture, url: &str) {
    if url.is_empty() {
        return;
    }
    if url.starts_with('/') {
        crate::ui::camera::load_picture(pic, url);
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    // A full address of the server itself goes with the sign-in; others without.
    let same = live::active().and_then(|c| c.session().current_base()).is_some_and(|b| url.starts_with(b.as_str()));
    let (pic, url) = (pic.clone(), url.to_string());
    if same {
        let path = url::Url::parse(&url).map(|u| format!("{}{}", u.path(), u.query().map(|q| format!("?{q}")).unwrap_or_default())).unwrap_or_default();
        crate::ui::camera::load_picture(&pic, &path);
        return;
    }
    rt::spawn_local(async move {
        if let Ok(b) = rt::run(async move { api::ha::public_picture(&url).await }).await {
            if let Ok(tx) = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)) {
                pic.set_paintable(Some(&tx));
            }
        }
    });
}

/// Every entity id mentioned anywhere in a card's configuration.
pub fn mentioned(cfg: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    fn walk(v: &Value, out: &mut Vec<String>, key: &str) {
        match v {
            Value::String(s) if matches!(key, "entity" | "entities" | "entity_id" | "camera_image" | "image_entity" | "") => {
                if s.contains('.') && !s.contains(' ') && !s.contains('/') && s.split('.').count() == 2 && entity(s).is_some() && !out.contains(s) {
                    out.push(s.clone());
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out, key)),
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(x, out, k)),
            _ => {}
        }
    }
    walk(cfg, &mut out, "");
    out
}

/// A slider that sends its value a moment after the finger stops, and follows the entity otherwise.
fn slider(min: f64, max: f64, step: f64, send: impl Fn(f64) + 'static) -> (gtk::Scale, Rc<Cell<i64>>) {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step.max(0.01));
    s.set_hexpand(true);
    s.set_draw_value(false);
    s.add_css_class("ha-slider");
    let touched = Rc::new(Cell::new(0i64));
    let planned: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let send = Rc::new(send);
    let t2 = touched.clone();
    s.connect_change_value(move |_, _, v| {
        t2.set(glib::monotonic_time());
        if let Some(id) = planned.take() {
            id.remove();
        }
        let (send, p2) = (send.clone(), planned.clone());
        let v = (v / step.max(0.01)).round() * step.max(0.01);
        let v = v.clamp(min, max);
        planned.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            p2.set(None);
            send(v);
        })));
        glib::Propagation::Proceed
    });
    (s, touched)
}

/// The slider was used in the last two seconds (the entity's state lags behind).
fn recently(touched: &Cell<i64>) -> bool {
    glib::monotonic_time() - touched.get() < 2_000_000
}

pub(crate) fn call(ctx: &Rc<Ctx>, id: &str, domain: &str, service: &str, data: Value) {
    if let Some(e) = entity(id) {
        crate::ui::tile::act(&ctx.win, &e, domain, service, data);
    }
}

// ---------------------------------------------------------------- views

/// A view, laid out as Home Assistant lays it out on a phone: sections in one column 8 px from
/// the edges with 24 px between them and the badges centred on top; masonry and sidebar views as
/// one column of cards 8 px apart; a panel view's card filling the page.
pub fn view(ctx: &Rc<Ctx>, v: &Value) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("ha-view");
    // A view of its own strategy (generated): the generated layout.
    if v["strategy"].is_object() {
        if let Some(c) = live::active().filter(|c| c.loaded()) {
            let g = if v["strategy"]["type"] == "home" { crate::home_strategy::generate(&c, &v["strategy"]) } else { crate::lovelace::generated(&c) };
            return view(ctx, &g["views"][0]);
        }
        root.append(&widgets::loading());
        return root.upcast();
    }
    let kind = v["type"].as_str().unwrap_or(if v["sections"].is_array() { "sections" } else { "masonry" });
    let has_badges = v["badges"].as_array().is_some_and(|b| !b.is_empty());
    match kind {
        "sections" => {
            root.add_css_class("sections");
            let col = gtk::Box::new(gtk::Orientation::Vertical, 24);
            col.set_margin_start(8);
            col.set_margin_end(8);
            col.set_margin_top(24);
            col.set_margin_bottom(24);
            if let Some(card_cfg) = v["header"]["card"].as_object() {
                let h = card(ctx, &Value::Object(card_cfg.clone()));
                h.add_css_class("ha-view-header");
                col.append(&h);
            }
            if has_badges {
                col.append(&badges(ctx, &v["badges"]));
            }
            for s in v["sections"].as_array().into_iter().flatten() {
                col.append(&section(ctx, s));
            }
            // A sidebar's sections come after the main ones on a phone.
            for s in v["sidebar"]["sections"].as_array().into_iter().flatten() {
                if live::active().is_none_or(|c| cond::all(&c, &v["sidebar"]["visibility"])) {
                    col.append(&section(ctx, s));
                }
            }
            root.append(&col);
        }
        "panel" => {
            if let Some(c) = v["cards"].as_array().and_then(|a| a.first()) {
                let w = card(ctx, c);
                w.set_vexpand(true);
                root.append(&w);
            }
        }
        _ => {
            root.add_css_class("masonry");
            let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
            col.set_margin_start(8);
            col.set_margin_end(8);
            col.set_margin_top(8);
            col.set_margin_bottom(8);
            if has_badges {
                let b = badges(ctx, &v["badges"]);
                b.set_margin_top(8);
                b.set_margin_bottom(8);
                col.append(&b);
            }
            for c in v["cards"].as_array().into_iter().flatten() {
                // Cards are as tall as their content: room left on the page stays empty below them
                // (a card's expanding icon or tile row mustn't stretch it to the screen's height).
                let w = fit(&visible_wrap(ctx, c, card(ctx, c)));
                w.set_vexpand(false);
                col.append(&w);
            }
            root.append(&col);
        }
    }
    let empty = v["cards"].as_array().is_none_or(|a| a.is_empty()) && v["sections"].as_array().is_none_or(|a| a.is_empty()) && !has_badges && !v["header"]["card"].is_object();
    if empty {
        root.append(&widgets::status_page("view-grid-symbolic", t("This view is empty"), Some(t("Add cards to it in Home Assistant."))));
    }
    root.upcast()
}

/// Shows `w` only while the card's `visibility` conditions hold.
fn visible_wrap(ctx: &Rc<Ctx>, cfg: &Value, w: gtk::Widget) -> gtk::Widget {
    let _ = ctx;
    let conds = cfg["visibility"].clone();
    if !conds.is_array() {
        return w;
    }
    let ids = cond::entities(&conds);
    let w2 = w.clone();
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.append(&w);
    follow(&holder, ids, move || {
        let ok = live::active().is_none_or(|c| cond::all(&c, &conds));
        w2.set_visible(ok);
    });
    holder.upcast()
}

/// A section grid's row height and gap (Home Assistant's 56 px rows, 8 px apart).
pub const ROW: i32 = 56;
pub const GAP: i32 = 8;

/// The default size of a card in a section (its getGridOptions): (columns of 12, rows or None for
/// its natural height, smallest columns, smallest rows).
fn default_size(cfg: &Value) -> (i32, Option<i32>, i32, i32) {
    let features = cfg["features"].as_array().map(|f| f.len() as i32).unwrap_or(0);
    let inline = cfg["features_position"] == "inline" && features > 0;
    let vertical = cfg["vertical"].as_bool() == Some(true);
    match cfg["type"].as_str().unwrap_or("") {
        "tile" => {
            let mut rows = 1 + if inline { 0 } else { features };
            let mut min_c = if inline { 12 } else { 6 };
            if vertical {
                rows += 1;
                min_c = 3;
            }
            (6, Some(rows), min_c, rows)
        }
        "home-summary" | "repairs" | "updates" => (6, Some(if vertical { 2 } else { 1 }), if vertical { 3 } else { 6 }, 1),
        "area" => {
            let compact = cfg["display_type"] == "compact";
            let mut rows = 1 + if inline { 0 } else { features };
            let mut min_c = 6;
            let mut cols = 6;
            if inline {
                cols = 12;
                min_c = 12;
            }
            if vertical {
                rows += 1;
                min_c = 3;
            }
            if !compact {
                rows += if inline { 3 } else { 2 };
            }
            (cols, Some(rows), min_c, rows)
        }
        "button" => {
            let icon = cfg["show_icon"].as_bool() != Some(false);
            let text = cfg["show_name"].as_bool() != Some(false) || cfg["show_state"].as_bool() == Some(true);
            if icon && text { (6, Some(2), 2, 2) } else { (3, Some(1), 2, 1) }
        }
        "entity" | "sensor" | "statistic" => (6, Some(2), 6, 2),
        "thermostat" | "humidifier" => {
            let fh = (features * 2 + 2) / 3;
            (12, Some(5 + fh), 6, 2 + fh)
        }
        "weather-forecast" => {
            let current = cfg["show_current"].as_bool() != Some(false);
            let forecast = cfg["show_forecast"].as_bool() != Some(false);
            let rows = 1 + i32::from(current) + i32::from(forecast) + i32::from(forecast && cfg["forecast_type"] == "daily");
            (12, Some(rows), 4, rows)
        }
        "picture-entity" | "picture-glance" | "picture" if cfg["grid_options"]["rows"].is_number() => (12, None, 3, 1),
        "heading" => (12, None, 3, 1),
        _ => (12, None, 1, 1),
    }
}

/// How many of the 12 columns and how many rows a card takes in a section: its grid_options (or
/// the old layout_options), within its smallest size, else its default.
pub fn grid_size(cfg: &Value) -> (i32, Option<i32>) {
    let (mut cols, mut rows, min_c, min_r) = default_size(cfg);
    let go = &cfg["grid_options"];
    let lo = &cfg["layout_options"];
    if go["columns"] == "full" || lo["grid_columns"] == "full" {
        cols = 12;
    } else if let Some(n) = go["columns"].as_i64() {
        cols = n as i32;
    } else if let Some(n) = lo["grid_columns"].as_i64() {
        cols = (n * 3) as i32;
    }
    if cfg["type"] == "heading" && go["columns"].is_null() {
        cols = 12;
    }
    if go["rows"] == "auto" || lo["grid_rows"] == "auto" {
        rows = None;
    } else if let Some(n) = go["rows"].as_i64().or(lo["grid_rows"].as_i64()) {
        rows = Some(n as i32);
    }
    cols = cols.max(min_c.min(12)).clamp(1, 12);
    if let Some(max) = go["max_columns"].as_i64() {
        cols = cols.min(max as i32);
    }
    let rows = rows.map(|r| {
        let mut r = r.max(min_r);
        if let Some(max) = go["max_rows"].as_i64() {
            r = r.min(max as i32);
        }
        r.max(1)
    });
    (cols, rows)
}

/// Where cards go in a 12-column grid, the way CSS grid places them (row by row, each card at the
/// first free place after the one before): (column, row) per card.
pub fn place(sizes: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut used: Vec<[bool; 12]> = vec![];
    let (mut cr, mut cc) = (0usize, 0i32);
    let mut out = vec![];
    for &(w, h) in sizes {
        let (w, h) = (w.clamp(1, 12), h.max(1) as usize);
        loop {
            if cc + w > 12 {
                cr += 1;
                cc = 0;
                continue;
            }
            while used.len() < cr + h {
                used.push([false; 12]);
            }
            let free = (cr..cr + h).all(|r| (cc..cc + w).all(|c| !used[r][c as usize]));
            if free {
                for r in cr..cr + h {
                    for c in cc..cc + w {
                        used[r][c as usize] = true;
                    }
                }
                out.push((cc, cr as i32));
                cc += w;
                break;
            }
            cc += 1;
        }
    }
    out
}

/// A section: its cards in Home Assistant's 12-column grid (rows of 56 px, 8 px apart: two tiles
/// side by side on a phone), rebuilt when a card's visibility changes.
fn section(ctx: &Rc<Ctx>, s: &Value) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("ha-section");
    let mut cards: Vec<Value> = s["cards"].as_array().cloned().unwrap_or_default();
    // Sections from 2024.3 had a title instead of a heading card.
    if let Some(title) = s["title"].as_str().filter(|t| !t.is_empty()) {
        cards.insert(0, json!({"type": "heading", "heading": title}));
    }
    let mut ids = cond::entities(&s["visibility"]);
    for c in &cards {
        ids.extend(cond::entities(&c["visibility"]));
    }
    let shown: Rc<RefCell<Option<Vec<bool>>>> = Rc::new(RefCell::new(None));
    let (ctx, h2, sec) = (ctx.clone(), holder.clone(), s.clone());
    follow(&holder, ids, move || {
        let c = live::active();
        let vis: Vec<bool> = cards.iter().map(|x| c.as_ref().is_none_or(|c| cond::all(c, &x["visibility"]) && !hidden_card(c, x))).collect();
        let sec_ok = c.as_ref().is_none_or(|c| cond::all(c, &sec["visibility"]));
        h2.set_visible(sec_ok && vis.iter().any(|v| *v));
        if shown.borrow().as_ref() == Some(&vis) {
            return;
        }
        shown.replace(Some(vis.clone()));
        widgets::clear(&h2);
        let grid = SectionGrid::new(GAP, GAP);
        let list: Vec<&Value> = cards.iter().zip(vis.iter()).filter(|(_, ok)| **ok).map(|(c, _)| c).collect();
        let sizes: Vec<(i32, Option<i32>)> = list.iter().map(|c| grid_size(c)).collect();
        let at = place(&sizes.iter().map(|(w, h)| (*w, h.unwrap_or(1))).collect::<Vec<_>>());
        for ((cfg, (w, h)), (col, row)) in list.iter().zip(sizes.iter()).zip(at.iter()) {
            let mut cfg = (*cfg).clone();
            if let Some(r) = h {
                cfg["homectrl_rows"] = json!(r);
            }
            let inner = card(&ctx, &cfg);
            if h.is_some() {
                inner.add_css_class("fit-rows");
            }
            inner.set_valign(gtk::Align::Fill);
            // Exactly its rows tall (Home Assistant's fit-rows), and never wider than its columns.
            let px = h.map(|rows| rows * ROW + (rows - 1) * GAP);
            let child = Fit::new(&inner, px.unwrap_or(0), false);
            grid.attach(&child, *col, *row, *w, h.unwrap_or(1), px);
        }
        h2.append(&grid);
    });
    holder.upcast()
}

/// Cards Home Assistant leaves out here: repairs and updates while there are none (and for
/// people who aren't admins), and headings shown on wide screens only.
fn hidden_card(c: &live::Conn, cfg: &Value) -> bool {
    match cfg["type"].as_str().unwrap_or("") {
        "repairs" => !c.is_admin() || crate::ui::home::repairs_count() == 0,
        "updates" => !c.is_admin() || crate::home_strategy::summary_state(c, "updates").is_empty(),
        _ => false,
    }
}

// ---------------------------------------------------------------- badges

fn badge(ctx: &Rc<Ctx>, cfg: &Value, small: bool) -> Option<gtk::Widget> {
    let cfg = match cfg {
        Value::String(s) => json!({"type": "entity", "entity": s, "show_name": true}),
        other => other.clone(),
    };
    let kind = cfg["type"].as_str().unwrap_or("entity");
    if kind == "entity-filter" {
        return None;
    }
    // A heading's button badge (an icon and a text, tinted, with an action).
    if kind == "button" {
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        pill.add_css_class("ha-heading-button");
        let colour = cfg["color"].as_str().and_then(look::named);
        if let Some(c) = colour {
            pill.add_css_class(c);
        }
        if let Some(i) = cfg["icon"].as_str().and_then(look::mdi) {
            pill.append(&gtk::Image::builder().icon_name(i).pixel_size(18).build());
        }
        if let Some(text) = cfg["text"].as_str() {
            pill.append(&gtk::Label::new(Some(text)));
        }
        let conds = cfg["visibility"].clone();
        let p2 = pill.clone();
        follow(&pill, cond::entities(&conds), move || p2.set_visible(live::active().is_none_or(|c| cond::all(&c, &conds))));
        action::attach(ctx, &pill, &cfg, None, D::None, D::None);
        return Some(pill.upcast());
    }
    let id = ent(&cfg)?;
    let pill = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    pill.add_css_class(if small { "ha-heading-badge" } else { "ha-badge" });
    let icon = gtk::Image::builder().pixel_size(18).valign(gtk::Align::Center).build();
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
    texts.set_valign(gtk::Align::Center);
    let name_l = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(48).css_classes(["ha-badge-name"]).build();
    let text = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(48).css_classes(["ha-badge-state"]).build();
    texts.append(&name_l);
    texts.append(&text);
    let show_icon = cfg["show_icon"].as_bool().unwrap_or(true);
    let show_name = cfg["show_name"].as_bool().unwrap_or(false);
    let show_state = cfg["show_state"].as_bool().unwrap_or(true);
    icon.set_visible(show_icon);
    pill.append(&icon);
    pill.append(&texts);
    let conds = cfg["visibility"].clone();
    let mut ids = cond::entities(&conds);
    ids.push(id.clone());
    let (p2, id2, cfg2) = (pill.clone(), id.clone(), cfg.clone());
    follow(&pill, ids, move || {
        let c = live::active();
        let ok = c.as_ref().is_none_or(|c| cond::all(c, &conds));
        p2.set_visible(ok);
        let Some(e) = entity(&id2) else {
            text.set_label(&name_of(&cfg2, &id2));
            name_l.set_visible(false);
            return;
        };
        icon.set_icon_name(Some(icon_of(&e, &cfg2)));
        // A colour set on the badge is used as it is (Home Assistant's area badges: red, indigo).
        let fixed = cfg2["color"].as_str().filter(|c| !c.is_empty() && *c != "state").and_then(look::named);
        look::paint(&icon, fixed.or(colour(&e, &cfg2)));
        // The name above the state (both: Home Assistant's two lines), or one of them.
        name_l.set_label(&name_of(&cfg2, &id2));
        text.set_label(&if show_state { state_content(&e, &cfg2) } else { name_of(&cfg2, &id2) });
        name_l.set_visible(show_name && show_state);
        text.set_visible(show_state || show_name);
        if e.unavailable() {
            p2.add_css_class("unavailable");
        } else {
            p2.remove_css_class("unavailable");
        }
    });
    action::attach(ctx, &pill, &cfg, Some(id), D::MoreInfo, D::MoreInfo);
    Some(pill.upcast())
}

/// The badges on top of a view: centred, wrapping onto more lines, 8 px apart.
fn badges(ctx: &Rc<Ctx>, list: &Value) -> gtk::Widget {
    let fb = adw::WrapBox::builder().child_spacing(8).line_spacing(8).align(0.5).build();
    fb.add_css_class("ha-badges");
    for b in list.as_array().into_iter().flatten() {
        if b["type"] == "entity-filter" {
            // Badges for the entities in the given states.
            let filt = b["state_filter"].clone();
            for e in b["entities"].as_array().into_iter().flatten() {
                if let Some(id) = ent(e) {
                    if entity(&id).is_some_and(|x| filt.as_array().is_none_or(|f| f.iter().any(|s| s.as_str() == Some(x.state.as_str())))) {
                        if let Some(w) = badge(ctx, &json!({"type": "entity", "entity": id}), false) {
                            fb.append(&w);
                        }
                    }
                }
            }
            continue;
        }
        if let Some(w) = badge(ctx, b, false) {
            fb.append(&w);
        }
    }
    fb.upcast()
}

// ---------------------------------------------------------------- the card switch

/// A card by its type.
pub fn card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let kind = cfg["type"].as_str().unwrap_or("");
    match kind {
        "tile" => tile(ctx, cfg),
        "entities" => entities(ctx, cfg),
        "button" => button(ctx, cfg),
        "glance" => glance(ctx, cfg),
        "heading" => heading(ctx, cfg),
        "entity" => entity_card(ctx, cfg, false),
        "sensor" => entity_card(ctx, cfg, true),
        "gauge" => gauge(ctx, cfg),
        "history-graph" => history_graph(ctx, cfg),
        "statistics-graph" | "statistic" => statistics_graph(ctx, cfg),
        "thermostat" => thermostat(ctx, cfg),
        "humidifier" => humidifier(ctx, cfg),
        "light" => light(ctx, cfg),
        "media-control" => media(ctx, cfg),
        "weather-forecast" => weather(ctx, cfg),
        "alarm-panel" => alarm(ctx, cfg),
        "area" => area(ctx, cfg),
        "picture" => picture(ctx, cfg),
        "picture-entity" => picture_entity(ctx, cfg),
        "picture-glance" => picture_glance(ctx, cfg),
        "markdown" => markdown_card(ctx, cfg),
        "map" => map_note(ctx, cfg),
        "logbook" => logbook(ctx, cfg),
        "todo-list" => todo(ctx, cfg),
        "shopping-list" => todo(ctx, &json!({"type": "todo-list", "entity": cfg["entity"].as_str().unwrap_or("todo.shopping_list"), "title": cfg["title"]})),
        "calendar" => calendar(ctx, cfg),
        "grid" => grid(ctx, cfg),
        "vertical-stack" | "horizontal-stack" => stack(ctx, cfg, kind == "horizontal-stack"),
        "conditional" => conditional(ctx, cfg),
        "entity-filter" => entity_filter(ctx, cfg),
        "iframe" | "webpage" => web_card(ctx, cfg),
        "home-summary" | "repairs" | "updates" => summary_card(ctx, cfg),
        "empty-state" => empty_state(ctx, cfg),
        k if k.starts_with("custom:") && super::custom::known(cfg) => super::custom::card(ctx, cfg).unwrap_or_else(|| placeholder(ctx, cfg)),
        _ => placeholder(ctx, cfg),
    }
}

// ---------------------------------------------------------------- tile and its features

fn tile(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.add_css_class("tile");
    root.add_css_class("ha-tile");
    let vertical = cfg["vertical"].as_bool() == Some(true);
    let top = gtk::Box::new(if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, if vertical { 6 } else { 12 });
    let icon = gtk::Button::builder().icon_name("homectrl-binary-symbolic").css_classes(["tile-icon"]).valign(gtk::Align::Center).build();
    if vertical {
        icon.set_halign(gtk::Align::Center);
    }
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    let xalign = if vertical { 0.5 } else { 0.0 };
    let name = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build();
    let state = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build();
    state.set_visible(cfg["hide_state"].as_bool() != Some(true));
    text.append(&name);
    text.append(&state);
    top.append(&icon);
    top.append(&text);
    // Taller than its content (more rows, a square grid cell): the content in the middle.
    if cfg["features"].as_array().is_none_or(|f| f.is_empty()) {
        top.set_vexpand(true);
        top.set_valign(gtk::Align::Center);
    }
    root.append(&top);
    let inline = cfg["features_position"] == "inline";
    for feat in cfg["features"].as_array().into_iter().flatten() {
        if let Some(w) = feature(ctx, &id, feat) {
            if inline && !vertical {
                w.set_hexpand(true);
                top.append(&w);
            } else {
                root.append(&w);
            }
        }
    }
    {
        let (icon, root2, id2, cfg2) = (icon.clone(), root.clone(), id.clone(), cfg.clone());
        follow(&root, vec![id.clone()], move || {
            name.set_label(&name_of(&cfg2, &id2));
            let Some(e) = entity(&id2) else {
                state.set_label(t("Not found"));
                root2.add_css_class("unavailable");
                return;
            };
            state.set_label(&state_content(&e, &cfg2));
            icon.set_icon_name(icon_of(&e, &cfg2));
            look::paint(&icon, colour(&e, &cfg2));
            if e.unavailable() {
                root2.add_css_class("unavailable");
            } else {
                root2.remove_css_class("unavailable");
            }
        });
    }
    {
        let (ctx2, id2) = (ctx.clone(), id.clone());
        // Home Assistant's default: lights, switches, fans and the like toggle; the rest opens
        // the details, and only an icon that does something else gets its coloured background.
        let toggles = matches!(id.split('.').next(), Some("fan" | "input_boolean" | "light" | "switch" | "group" | "automation" | "humidifier" | "valve"));
        let a = action::configured(cfg, "icon_tap_action", if toggles { D::Toggle } else { D::MoreInfo }, Some(&id));
        if action::is_none(&a) {
            icon.set_can_target(false);
        }
        if matches!(a["action"].as_str(), Some("more-info" | "none") | None) {
            icon.add_css_class("plain");
        }
        icon.connect_clicked(move |_| action::run(&ctx2, &a, Some(&id2)));
    }
    action::attach(ctx, &root, cfg, Some(id), D::MoreInfo, D::MoreInfo);
    root.upcast()
}

/// A tile feature: brightness, cover buttons or position, target temperature, fan speed, a toggle,
/// HVAC modes. Others aren't shown (the details sheet has every control).
fn feature(ctx: &Rc<Ctx>, id: &str, f: &Value) -> Option<gtk::Widget> {
    let kind = f["type"].as_str().unwrap_or("");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("ha-feature");
    let id = id.to_string();
    match kind {
        "light-brightness" => {
            let (s, touched) = slider(1.0, 100.0, 1.0, {
                let (ctx, id) = (ctx.clone(), id.clone());
                move |v| call(&ctx, &id, "light", "turn_on", json!({"brightness_pct": v}))
            });
            row.append(&s);
            follow(&row, vec![id.clone()], move || {
                if recently(&touched) {
                    return;
                }
                if let Some(e) = entity(&id) {
                    s.set_value(e.attr_f64("brightness").map(|b| (b / 255.0 * 100.0).round()).unwrap_or(0.0));
                    s.set_sensitive(!e.unavailable());
                    // In the light's colour, as Home Assistant's slider.
                    look::paint(&s, look::state_colour(&e));
                }
            });
        }
        "cover-open-close" => {
            for (icon, svc, tip) in [("go-up-symbolic", "open_cover", t("Open")), ("media-playback-stop-symbolic", "stop_cover", t("Stop")), ("go-down-symbolic", "close_cover", t("Close"))] {
                let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["ha-feature-button"]).hexpand(true).build();
                let (ctx, id) = (ctx.clone(), id.clone());
                b.connect_clicked(move |_| call(&ctx, &id, "cover", svc, json!({})));
                row.append(&b);
            }
        }
        "cover-position" | "cover-tilt-position" => {
            let tilt = kind == "cover-tilt-position";
            let (s, touched) = slider(0.0, 100.0, 1.0, {
                let (ctx, id) = (ctx.clone(), id.clone());
                move |v| {
                    if tilt {
                        call(&ctx, &id, "cover", "set_cover_tilt_position", json!({"tilt_position": v}))
                    } else {
                        call(&ctx, &id, "cover", "set_cover_position", json!({"position": v}))
                    }
                }
            });
            row.append(&s);
            follow(&row, vec![id.clone()], move || {
                if recently(&touched) {
                    return;
                }
                if let Some(e) = entity(&id) {
                    s.set_value(e.attr_f64(if tilt { "current_tilt_position" } else { "current_position" }).unwrap_or(0.0));
                }
            });
        }
        "fan-speed" => {
            let step = entity(&id).and_then(|e| e.attr_f64("percentage_step")).unwrap_or(1.0);
            let (s, touched) = slider(0.0, 100.0, step, {
                let (ctx, id) = (ctx.clone(), id.clone());
                move |v| call(&ctx, &id, "fan", "set_percentage", json!({"percentage": v.round()}))
            });
            row.append(&s);
            follow(&row, vec![id.clone()], move || {
                if recently(&touched) {
                    return;
                }
                if let Some(e) = entity(&id) {
                    s.set_value(if e.state == "on" { e.attr_f64("percentage").unwrap_or(0.0) } else { 0.0 });
                }
            });
        }
        "target-temperature" | "water-heater-target-temperature" | "target-humidity" => {
            let humid = kind == "target-humidity";
            // Low and high (heat/cool): two of them side by side, as Home Assistant shows them.
            let ranged = !humid && f["homectrl_attr"].is_null() && entity(&id).is_some_and(|e| e.attr("temperature").is_null() && e.attr_f64("target_temp_low").is_some());
            if ranged {
                row.set_homogeneous(true);
                row.add_css_class("ha-feature-ranged");
                for a in ["target_temp_low", "target_temp_high"] {
                    let mut f2 = f.clone();
                    f2["homectrl_attr"] = json!(a);
                    if let Some(w) = feature(ctx, &id, &f2) {
                        row.append(&w);
                    }
                }
                return Some(row.upcast());
            }
            let attr_name: &'static str = match f["homectrl_attr"].as_str() {
                Some("target_temp_low") => "target_temp_low",
                Some("target_temp_high") => "target_temp_high",
                _ if humid => "humidity",
                _ => "temperature",
            };
            row.add_css_class("ha-feature-pill");
            row.set_spacing(0);
            let minus = gtk::Button::builder().icon_name("mdi-minus-symbolic").tooltip_text(t("Lower")).css_classes(["ha-feature-button", "flat"]).build();
            let plus = gtk::Button::builder().icon_name("mdi-plus-symbolic").tooltip_text(t("Higher")).css_classes(["ha-feature-button", "flat"]).build();
            let value = gtk::Label::builder().hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-feature-value"]).build();
            row.append(&minus);
            row.append(&value);
            row.append(&plus);
            let target: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
            let planned: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
            let show = {
                let (value, id) = (value.clone(), id.clone());
                move |v: Option<f64>| {
                    let unit = if attr_name.starts_with("target_temp_") { String::new() } else if humid { " %".to_string() } else { entity(&id).and_then(|e| e.attr_str("temperature_unit").map(|u| format!(" {u}"))).unwrap_or_else(|| " °".into()) };
                    let step = entity(&id).and_then(|e| e.attr_f64("target_temp_step")).unwrap_or(0.5);
                    let text = |v: f64| if humid || step >= 1.0 { model::trim_num(v) } else { format!("{v:.1}") };
                    value.set_label(&v.map(|v| format!("{}{unit}", text(v))).unwrap_or_else(|| "–".into()));
                }
            };
            for (b, sign) in [(&minus, -1.0), (&plus, 1.0)] {
                let (ctx, id, target, planned, show) = (ctx.clone(), id.clone(), target.clone(), planned.clone(), show.clone());
                b.connect_clicked(move |_| {
                    let Some(e) = entity(&id) else { return };
                    let attr = attr_name;
                    let step = if humid { 1.0 } else { e.attr_f64("target_temp_step").unwrap_or(if e.attr_str("temperature_unit") == Some("°F") { 1.0 } else { 0.5 }) };
                    let (lo, hi) = if humid { (e.attr_f64("min_humidity").unwrap_or(0.0), e.attr_f64("max_humidity").unwrap_or(100.0)) } else { (e.attr_f64("min_temp").unwrap_or(7.0), e.attr_f64("max_temp").unwrap_or(35.0)) };
                    let Some(cur) = target.get().or(e.attr_f64(attr)) else { return };
                    let next = ((cur + sign * step) / step).round() * step;
                    let next = next.clamp(lo, hi);
                    target.set(Some(next));
                    show(Some(next));
                    if let Some(p) = planned.take() {
                        p.remove();
                    }
                    let (ctx, id, target, p2) = (ctx.clone(), id.clone(), target.clone(), planned.clone());
                    let domain = e.domain().to_string();
                    planned.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
                        p2.set(None);
                        target.set(None);
                        let svc = if humid { "set_humidity" } else { "set_temperature" };
                        let data = match attr {
                            "target_temp_low" => json!({"target_temp_low": next, "target_temp_high": entity(&id).and_then(|e| e.attr_f64("target_temp_high"))}),
                            "target_temp_high" => json!({"target_temp_low": entity(&id).and_then(|e| e.attr_f64("target_temp_low")), "target_temp_high": next}),
                            _ => json!({attr: next}),
                        };
                        call(&ctx, &id, &domain, svc, data);
                    })));
                });
            }
            let (target2, id2) = (target.clone(), id.clone());
            follow(&row, vec![id.clone()], move || {
                if target2.get().is_some() {
                    return;
                }
                let v = entity(&id2).and_then(|e| e.attr_f64(attr_name));
                show(v);
            });
        }
        "toggle" => {
            let l = gtk::Label::builder().label(t("Power")).hexpand(true).xalign(0.0).build();
            let sw = gtk::Switch::builder().valign(gtk::Align::Center).build();
            row.append(&l);
            row.append(&sw);
            let updating = Rc::new(Cell::new(false));
            {
                let (ctx, id, updating) = (ctx.clone(), id.clone(), updating.clone());
                sw.connect_active_notify(move |s| {
                    if !updating.get() {
                        let d = id.split('.').next().unwrap_or("homeassistant").to_string();
                        call(&ctx, &id, &d, if s.is_active() { "turn_on" } else { "turn_off" }, json!({}));
                    }
                });
            }
            follow(&row, vec![id.clone()], move || {
                if let Some(e) = entity(&id) {
                    updating.set(true);
                    sw.set_active(model::is_on(&e));
                    sw.set_sensitive(!e.unavailable());
                    updating.set(false);
                }
            });
        }
        "climate-hvac-modes" | "climate-preset-modes" | "fan-preset-modes" | "select-options" => {
            let (attr_list, attr_cur, domain, svc, key) = match kind {
                "climate-hvac-modes" => ("hvac_modes", "", "climate", "set_hvac_mode", "hvac_mode"),
                "climate-preset-modes" => ("preset_modes", "preset_mode", "climate", "set_preset_mode", "preset_mode"),
                "fan-preset-modes" => ("preset_modes", "preset_mode", "fan", "set_preset_mode", "preset_mode"),
                _ => ("options", "", "select", "select_option", "option"),
            };
            let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            chips.add_css_class("ha-mode-chips");
            let sc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).hexpand(true).child(&chips).build();
            row.append(&sc);
            let only: Vec<String> = f["hvac_modes"].as_array().or(f["preset_modes"].as_array()).or(f["options"].as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            let (ctx, id2, select) = (ctx.clone(), id.clone(), kind == "select-options");
            let hvac = kind == "climate-hvac-modes";
            follow(&row, vec![id.clone()], move || {
                widgets::clear(&chips);
                let Some(e) = entity(&id2) else { return };
                let cur = if attr_cur.is_empty() { e.state.clone() } else { e.attr_str(attr_cur).unwrap_or("").to_string() };
                let domain = if select { e.domain().to_string() } else { domain.to_string() };
                for m in e.attr(attr_list).as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                    if !only.is_empty() && !only.iter().any(|o| o == m) {
                        continue;
                    }
                    let text = if hvac { model::hvac_text(m).to_string() } else { model::capitalise(m) };
                    let b = gtk::ToggleButton::builder().label(&text).active(cur == m).css_classes(["chip"]).build();
                    let (ctx, id, m, domain) = (ctx.clone(), id2.clone(), m.to_string(), domain.clone());
                    b.connect_clicked(move |_| call(&ctx, &id, &domain, svc, json!({key: m})));
                    chips.append(&b);
                }
            });
        }
        "media-player-volume-slider" => {
            let (s, touched) = slider(0.0, 100.0, 1.0, {
                let (ctx, id) = (ctx.clone(), id.clone());
                move |v| call(&ctx, &id, "media_player", "volume_set", json!({"volume_level": v / 100.0}))
            });
            row.append(&gtk::Image::from_icon_name("audio-volume-medium-symbolic"));
            row.append(&s);
            follow(&row, vec![id.clone()], move || {
                if !recently(&touched) {
                    if let Some(e) = entity(&id) {
                        s.set_value(e.attr_f64("volume_level").unwrap_or(0.0) * 100.0);
                    }
                }
            });
        }
        _ => return None,
    }
    Some(row.upcast())
}

// ---------------------------------------------------------------- entities card and its rows

fn toggles(id: &str) -> bool {
    matches!(id.split('.').next().unwrap_or(""), "light" | "switch" | "fan" | "input_boolean" | "automation" | "siren" | "humidifier" | "group" | "remote")
}

/// One row of an entities card.
fn row(ctx: &Rc<Ctx>, entry: &Value, card_cfg: &Value) -> Option<gtk::Widget> {
    let entry = match entry {
        Value::String(s) => json!({"entity": s}),
        other => other.clone(),
    };
    let kind = entry["type"].as_str().unwrap_or("");
    match kind {
        "section" => {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
            b.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            if let Some(l) = entry["label"].as_str() {
                b.append(&label(l, &["ha-row-section"]));
            }
            return Some(b.upcast());
        }
        "divider" => return Some(gtk::Separator::new(gtk::Orientation::Horizontal).upcast()),
        "weblink" => {
            let url = entry["url"].as_str().unwrap_or("").to_string();
            let r = simple_row(entry["icon"].as_str().and_then(look::mdi).unwrap_or("insert-link-symbolic"), entry["name"].as_str().unwrap_or(&url), None);
            let ctx = ctx.clone();
            let g = gtk::GestureClick::new();
            g.connect_released(move |_, _, _, _| action::open_url(&ctx, &url));
            r.add_controller(g);
            r.add_css_class("tappable");
            return Some(r.upcast());
        }
        "button" | "call-service" | "perform-action" => {
            let r = simple_row(entry["icon"].as_str().and_then(look::mdi).unwrap_or("homectrl-button-symbolic"), entry["name"].as_str().unwrap_or(""), None);
            let b = gtk::Button::builder().label(entry["action_name"].as_str().unwrap_or(t("Run"))).css_classes(["flat", "ha-row-button"]).valign(gtk::Align::Center).build();
            r.append(&b);
            let a = if kind == "button" { action::configured(&entry, "tap_action", D::ToggleOrInfo, entry["entity"].as_str()) } else { json!({"action": "perform-action", "perform_action": entry["perform_action"].as_str().or(entry["service"].as_str()), "data": entry["data"].clone(), "target": entry["target"].clone()}) };
            let (ctx, e) = (ctx.clone(), entry["entity"].as_str().map(str::to_owned));
            b.connect_clicked(move |_| action::run(&ctx, &a, e.as_deref()));
            return Some(r.upcast());
        }
        "text" => {
            let r = simple_row(entry["icon"].as_str().and_then(look::mdi).unwrap_or("text-x-generic-symbolic"), entry["name"].as_str().unwrap_or(""), None);
            r.append(&label(entry["text"].as_str().unwrap_or(""), &["meta"]));
            return Some(r.upcast());
        }
        "buttons" => {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            b.set_halign(gtk::Align::Center);
            for x in entry["entities"].as_array().into_iter().flatten() {
                let Some(id) = ent(x) else { continue };
                let cfg = if x.is_object() { x.clone() } else { json!({"entity": id}) };
                let btn = gtk::Button::builder().css_classes(["tile-icon"]).tooltip_text(name_of(&cfg, &id)).build();
                let (btn2, id2, cfg2) = (btn.clone(), id.clone(), cfg.clone());
                follow(&btn, vec![id.clone()], move || {
                    if let Some(e) = entity(&id2) {
                        btn2.set_icon_name(icon_of(&e, &cfg2));
                        look::paint(&btn2, colour(&e, &cfg2));
                    }
                });
                let a = action::configured(&cfg, "tap_action", D::ToggleOrInfo, Some(&id));
                let ctx = ctx.clone();
                btn.connect_clicked(move |_| action::run(&ctx, &a, Some(&id)));
                b.append(&btn);
            }
            return Some(b.upcast());
        }
        "conditional" => {
            let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let inner = entry["row"].clone();
            let conds = entry["conditions"].clone();
            let shown = Rc::new(Cell::new(None::<bool>));
            let (ctx, h2, card_cfg) = (ctx.clone(), holder.clone(), card_cfg.clone());
            follow(&holder, cond::entities(&conds), move || {
                let ok = live::active().is_some_and(|c| cond::all(&c, &conds));
                if shown.replace(Some(ok)) == Some(ok) {
                    return;
                }
                widgets::clear(&h2);
                if ok {
                    if let Some(r) = row(&ctx, &inner, &card_cfg) {
                        h2.append(&r);
                    }
                }
            });
            return Some(holder.upcast());
        }
        "attribute" => {
            let id = ent(&entry)?;
            return Some(entity_row(ctx, &id, &entry, card_cfg, false));
        }
        "cast" => return Some(simple_row("multimedia-player-symbolic", entry["name"].as_str().unwrap_or(t("Cast")), Some(t("HomeCtrl can't cast dashboards."))).upcast()),
        _ => {}
    }
    let id = ent(&entry)?;
    Some(entity_row(ctx, &id, &entry, card_cfg, kind != "simple-entity"))
}

pub(crate) fn simple_row(icon: &str, title: &str, sub: Option<&str>) -> gtk::Box {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("ha-row");
    r.append(&gtk::Image::builder().icon_name(icon).pixel_size(18).css_classes(["row-icon"]).valign(gtk::Align::Center).build());
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.append(&label(title, &["ha-row-name"]));
    if let Some(s) = sub {
        text.append(&widgets::label(s, &["meta"]));
    }
    r.append(&text);
    r
}

/// An entity in a row: icon, name (and secondary info), and its control: a switch for things
/// that turn on and off, a button for scenes, scripts and buttons, cover and lock buttons, else
/// its state.
pub(crate) fn entity_row(ctx: &Rc<Ctx>, id: &str, entry: &Value, card_cfg: &Value, control: bool) -> gtk::Widget {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("ha-row");
    let icon = gtk::Image::builder().pixel_size(24).css_classes(["ha-row-icon"]).valign(gtk::Align::Center).build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let name = label("", &["ha-row-name"]);
    let secondary = label("", &["meta"]);
    text.append(&name);
    text.append(&secondary);
    r.append(&icon);
    r.append(&text);
    let domain = id.split('.').next().unwrap_or("").to_string();
    let state = gtk::Label::builder().css_classes(["ha-row-state"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).valign(gtk::Align::Center).build();
    let is_attr = entry["type"] == "attribute";
    let sw = (control && !is_attr && toggles(id)).then(|| gtk::Switch::builder().valign(gtk::Align::Center).build());
    let mut extra: Vec<gtk::Button> = vec![];
    if control && !is_attr && sw.is_none() {
        match domain.as_str() {
            "scene" | "script" | "button" | "input_button" => {
                let text = match domain.as_str() {
                    "scene" => t("Activate"),
                    "script" => t("Run"),
                    _ => t("Press"),
                };
                let b = gtk::Button::builder().label(entry["action_name"].as_str().unwrap_or(text)).css_classes(["flat", "ha-row-button"]).valign(gtk::Align::Center).build();
                let (ctx, id) = (ctx.clone(), id.to_string());
                b.connect_clicked(move |_| {
                    if let Some(e) = entity(&id) {
                        crate::ui::tile::quick(&ctx.win, &e);
                    }
                });
                extra.push(b);
            }
            "cover" => {
                for (icon, svc, tip) in [("mdi-arrow-up-symbolic", "open_cover", t("Open")), ("mdi-stop-symbolic", "stop_cover", t("Stop")), ("mdi-arrow-down-symbolic", "close_cover", t("Close"))] {
                    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
                    let (ctx, id) = (ctx.clone(), id.to_string());
                    b.connect_clicked(move |_| call(&ctx, &id, "cover", svc, json!({})));
                    extra.push(b);
                }
            }
            "lock" => {
                let b = gtk::Button::builder().css_classes(["flat", "ha-row-button"]).valign(gtk::Align::Center).build();
                let (ctx, id) = (ctx.clone(), id.to_string());
                b.connect_clicked(move |_| {
                    if let Some(e) = entity(&id) {
                        crate::ui::tile::quick(&ctx.win, &e);
                    }
                });
                extra.push(b);
            }
            _ => {}
        }
    }
    if sw.is_none() && extra.is_empty() {
        r.append(&state);
    }
    for b in &extra {
        r.append(b);
    }
    if let Some(s) = &sw {
        r.append(s);
    }
    let updating = Rc::new(Cell::new(false));
    if let Some(s) = &sw {
        let (ctx, id, updating) = (ctx.clone(), id.to_string(), updating.clone());
        s.connect_active_notify(move |s| {
            if updating.get() {
                return;
            }
            crate::app::haptic(if s.is_active() { "button-pressed" } else { "button-released" });
            let d = if id.starts_with("group.") { "homeassistant".to_string() } else { id.split('.').next().unwrap_or("").to_string() };
            call(&ctx, &id, &d, if s.is_active() { "turn_on" } else { "turn_off" }, json!({}));
        });
    }
    let state_color = entry["state_color"].as_bool().or(card_cfg["state_color"].as_bool()).unwrap_or(card_cfg["type"] != "entities" || toggles(id) || domain == "climate");
    {
        let (id2, entry2, r2, lock_btn, icon) = (id.to_string(), entry.clone(), r.clone(), extra.first().cloned().filter(|_| domain == "lock"), icon.clone());
        follow(&r, vec![id.to_string()], move || {
            name.set_label(&name_of(&entry2, &id2));
            let Some(e) = entity(&id2) else {
                state.set_label(t("Not found"));
                r2.add_css_class("unavailable");
                return;
            };
            icon.set_icon_name(Some(icon_of(&e, &entry2)));
            look::paint(&icon, if state_color { colour(&e, &entry2) } else { None });
            state.set_label(&state_of(&e, &entry2));
            let sec = match entry2["secondary_info"].as_str().unwrap_or("") {
                "last-changed" => crate::fmt::relative(e.last_changed),
                "last-updated" => crate::fmt::relative(e.last_updated),
                "entity-id" => e.id.clone(),
                "brightness" => e.attr_f64("brightness").map(|b| format!("{} %", (b / 2.55).round())).unwrap_or_default(),
                "position" => e.attr_f64("current_position").map(|p| format!("{} %", p.round())).unwrap_or_default(),
                "tilt-position" => e.attr_f64("current_tilt_position").map(|p| format!("{} %", p.round())).unwrap_or_default(),
                "last-triggered" => e.attr_str("last_triggered").and_then(api::ha::parse_time).map(crate::fmt::relative).unwrap_or_else(|| t("Never").into()),
                _ => String::new(),
            };
            secondary.set_label(&sec);
            secondary.set_visible(!sec.is_empty());
            if let Some(s) = &sw {
                updating.set(true);
                s.set_active(model::is_on(&e));
                s.set_sensitive(!e.unavailable());
                updating.set(false);
            }
            if let Some(b) = &lock_btn {
                b.set_label(if e.state == "locked" { t("lock|Unlock") } else { t("Lock") });
            }
            if e.unavailable() {
                r2.add_css_class("unavailable");
            } else {
                r2.remove_css_class("unavailable");
            }
        });
    }
    action::attach(ctx, &text, entry, Some(id.to_string()), D::MoreInfo, D::MoreInfo);
    action::attach(ctx, &icon, entry, Some(id.to_string()), D::MoreInfo, D::MoreInfo);
    r.upcast()
}

fn entities(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = frame();
    let list: Vec<Value> = cfg["entities"].as_array().cloned().unwrap_or_default();
    let toggle_ids: Vec<String> = list.iter().filter(|x| x["type"].is_null()).filter_map(ent).filter(|i| toggles(i)).collect();
    let title = cfg["title"].as_str().filter(|s| !s.is_empty());
    let header_toggle = cfg["show_header_toggle"].as_bool().unwrap_or(toggle_ids.len() > 1) && toggle_ids.len() > 1;
    if title.is_some() || header_toggle {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if let Some(i) = cfg["icon"].as_str().and_then(look::mdi) {
            head.append(&gtk::Image::from_icon_name(i));
        }
        let l = label(title.unwrap_or(""), &["card-title"]);
        l.set_hexpand(true);
        head.append(&l);
        if header_toggle {
            let sw = gtk::Switch::builder().valign(gtk::Align::Center).tooltip_text(t("All on or off")).build();
            let updating = Rc::new(Cell::new(false));
            {
                let (ids, ctx, updating) = (toggle_ids.clone(), ctx.clone(), updating.clone());
                sw.connect_active_notify(move |s| {
                    if updating.get() {
                        return;
                    }
                    let (ids, w, on) = (ids.clone(), ctx.win.clone(), s.is_active());
                    rt::spawn_local(async move {
                        let Some(c) = live::active() else { return };
                        let msg = json!({"type": "call_service", "domain": "homeassistant", "service": if on { "turn_on" } else { "turn_off" }, "service_data": {}, "target": {"entity_id": ids}});
                        if let Err(e) = c.call(msg).await {
                            w.toast(&e.message());
                        }
                    });
                });
            }
            let (sw2, ids) = (sw.clone(), toggle_ids.clone());
            follow(&sw, toggle_ids.clone(), move || {
                updating.set(true);
                sw2.set_active(ids.iter().any(|i| entity(i).is_some_and(|e| model::is_on(&e))));
                updating.set(false);
            });
            head.append(&sw);
        }
        b.append(&head);
    }
    for x in &list {
        if let Some(r) = row(ctx, x, cfg) {
            b.append(&r);
        }
    }
    if list.is_empty() {
        b.append(&note(t("No entities in this card.")));
    }
    b.upcast()
}

fn entity_filter(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let ids: Vec<String> = cfg["entities"].as_array().into_iter().flatten().filter_map(ent).collect();
    let filt = cfg["state_filter"].clone();
    let shown = RefCell::new(None::<Vec<String>>);
    let (ctx, h2, cfg2) = (ctx.clone(), holder.clone(), cfg.clone());
    follow(&holder, ids.clone(), move || {
        let keep: Vec<String> = ids
            .iter()
            .filter(|i| {
                entity(i).is_some_and(|e| {
                    filt.as_array().is_none_or(|f| {
                        f.iter().any(|s| match s {
                            Value::String(s) => *s == e.state,
                            Value::Object(o) => o.get("value").and_then(|v| v.as_str()) == Some(e.state.as_str()),
                            _ => false,
                        })
                    })
                })
            })
            .cloned()
            .collect();
        if shown.borrow().as_ref() == Some(&keep) {
            return;
        }
        shown.replace(Some(keep.clone()));
        widgets::clear(&h2);
        if keep.is_empty() && cfg2["show_empty"].as_bool() == Some(false) {
            return;
        }
        let mut inner = cfg2["card"].clone();
        if !inner.is_object() {
            inner = json!({"type": "entities"});
        }
        inner["entities"] = json!(keep);
        if inner["type"].is_null() {
            inner["type"] = json!("entities");
        }
        h2.append(&card(&ctx, &inner));
    });
    holder.upcast()
}

// ---------------------------------------------------------------- button, glance, heading, entity

fn button(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let id = ent(cfg);
    // Home Assistant's button icon: 40 % of the card's width (or its icon_height).
    let fixed = cfg["icon_height"].as_str().and_then(|h| h.trim_end_matches("px").parse::<i32>().ok()).unwrap_or(0).clamp(0, 400);
    let icon = ScaledIcon::new(0.4, fixed);
    // The name wraps like Home Assistant's (centred, at most three lines).
    let name = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["tile-name"]).build();
    let state = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build();
    icon.set_visible(cfg["show_icon"].as_bool() != Some(false));
    name.set_visible(cfg["show_name"].as_bool() != Some(false));
    state.set_visible(cfg["show_state"].as_bool() == Some(true));
    // As tall as its content, centred in a taller cell; it never makes the page's column stretch it.
    let b = ButtonCard::new(&icon, &[name.upcast_ref(), state.upcast_ref()], cfg["homectrl_rows"].is_number());
    b.add_css_class("ha-card");
    b.add_css_class("ha-button-card");
    let cfg2 = cfg.clone();
    match id.clone() {
        Some(id) => {
            let id2 = id.clone();
            let state_color = cfg["state_color"].as_bool().unwrap_or(true);
            follow(&b, vec![id], move || {
                name.set_label(&name_of(&cfg2, &id2));
                if let Some(e) = entity(&id2) {
                    icon.set_icon_name(Some(icon_of(&e, &cfg2)));
                    look::paint(&icon, if state_color { colour(&e, &cfg2) } else { None });
                    state.set_label(&model::state_text(&e));
                }
            });
        }
        None => {
            name.set_label(cfg["name"].as_str().unwrap_or(""));
            icon.set_icon_name(Some(cfg["icon"].as_str().and_then(look::mdi).unwrap_or("homectrl-button-symbolic")));
        }
    }
    action::attach(ctx, &b, cfg, id, D::ToggleOrInfo, D::MoreInfo);
    b.upcast()
}

fn glance(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let items: Vec<Value> = cfg["entities"].as_array().cloned().unwrap_or_default();
    let cols = cfg["columns"].as_u64().map(|c| c as i32).unwrap_or((items.len() as i32).clamp(1, 5)).max(1);
    let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(12).column_spacing(4).build();
    let (show_name, show_icon, show_state) = (cfg["show_name"].as_bool() != Some(false), cfg["show_icon"].as_bool() != Some(false), cfg["show_state"].as_bool() != Some(false));
    for (i, x) in items.iter().enumerate() {
        let Some(id) = ent(x) else { continue };
        let ecfg = if x.is_object() { x.clone() } else { json!({"entity": id}) };
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 4);
        cell.add_css_class("ha-glance-item");
        let name = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-glance-name"]).visible(show_name).build();
        let icon = gtk::Image::builder().pixel_size(24).visible(show_icon).build();
        let state = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).visible(show_state).build();
        cell.append(&name);
        cell.append(&icon);
        cell.append(&state);
        let (id2, e2) = (id.clone(), ecfg.clone());
        let state_color = cfg["state_color"].as_bool().unwrap_or(true);
        follow(&cell, vec![id.clone()], move || {
            name.set_label(&name_of(&e2, &id2));
            if let Some(e) = entity(&id2) {
                icon.set_icon_name(Some(icon_of(&e, &e2)));
                look::paint(&icon, if state_color { colour(&e, &e2) } else { None });
                state.set_label(&if e2["show_last_changed"].as_bool() == Some(true) { crate::fmt::relative(e.last_changed) } else { state_of(&e, &e2) });
            }
        });
        let mut acfg = ecfg.clone();
        if acfg["tap_action"].is_null() {
            acfg["tap_action"] = cfg["tap_action"].clone();
        }
        action::attach(ctx, &cell, &acfg, Some(id), D::MoreInfo, D::MoreInfo);
        grid.attach(&cell, i as i32 % cols, i as i32 / cols, 1, 1);
    }
    b.append(&grid);
    b.upcast()
}

fn heading(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let sub = cfg["heading_style"] == "subtitle";
    row.add_css_class(if sub { "ha-heading-subtitle" } else { "ha-heading" });
    let left = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    left.set_hexpand(true);
    if let Some(i) = cfg["icon"].as_str().and_then(look::mdi) {
        left.append(&gtk::Image::from_icon_name(i));
    }
    let text = cfg["heading"].as_str().unwrap_or("");
    left.append(&label(text, &[if sub { "ha-heading-subtitle-text" } else { "ha-heading-text" }]));
    let a = action::configured(cfg, "tap_action", D::None, None);
    if !action::is_none(&a) {
        left.append(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["dim-label"]).build());
        action::attach(ctx, &left, cfg, None, D::None, D::None);
    }
    row.append(&left);
    let list = cfg["badges"].as_array().or(cfg["entities"].as_array());
    for bdg in list.into_iter().flatten() {
        let mut bc = match bdg {
            Value::String(s) => json!({"type": "entity", "entity": s}),
            o => o.clone(),
        };
        if bc["show_state"].is_null() {
            bc["show_state"] = json!(true);
        }
        if let Some(w) = badge(ctx, &bc, true) {
            row.append(&w);
        }
    }
    row.upcast()
}

/// The entity card (and the sensor card, with its graph).
fn entity_card(ctx: &Rc<Ctx>, cfg: &Value, sensor: bool) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let name = label("", &["dim-label", "ha-entity-name"]);
    name.set_hexpand(true);
    let icon = gtk::Image::builder().pixel_size(24).css_classes(["ha-entity-icon"]).build();
    top.append(&name);
    top.append(&icon);
    b.append(&top);
    let value_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let value = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-entity-value"]).build();
    let unit = gtk::Label::builder().xalign(0.0).valign(gtk::Align::End).margin_bottom(4).css_classes(["dim-label"]).build();
    value_row.append(&value);
    value_row.append(&unit);
    b.append(&value_row);
    let (id2, cfg2) = (id.clone(), cfg.clone());
    follow(&b, vec![id.clone()], move || {
        name.set_label(&name_of(&cfg2, &id2));
        let Some(e) = entity(&id2) else { return };
        icon.set_icon_name(Some(icon_of(&e, &cfg2)));
        look::paint(&icon, if cfg2["state_color"].as_bool() == Some(true) || model::is_on(&e) { colour(&e, &cfg2) } else { None });
        let u = cfg2["unit"].as_str().or(e.attr_str("unit_of_measurement")).unwrap_or("");
        match (cfg2["attribute"].as_str(), e.state.parse::<f64>()) {
            (None, Ok(v)) if !u.is_empty() => {
                let s = match e.attr("display_precision").as_u64() {
                    Some(p) => {
                        let s = format!("{v:.*}", p as usize);
                        if crate::i18n::language() == "en" { s } else { s.replace('.', ",") }
                    }
                    None => model::trim_num(v),
                };
                value.set_label(&s);
                unit.set_label(u);
            }
            _ => {
                value.set_label(&state_of(&e, &cfg2));
                unit.set_label("");
            }
        }
    });
    if sensor && cfg["graph"].as_str() == Some("line") {
        let hours = cfg["hours_to_show"].as_f64().unwrap_or(24.0);
        b.append(&history_chart(&id, hours, false));
    }
    action::attach(ctx, &b, cfg, Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

// ---------------------------------------------------------------- gauge

fn gauge(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    let min = cfg["min"].as_f64().unwrap_or(0.0);
    let max = cfg["max"].as_f64().unwrap_or(100.0).max(min + 1e-6);
    let area = gtk::DrawingArea::builder().content_height(118).hexpand(true).build();
    let value = gtk::Label::builder().css_classes(["ha-gauge-value"]).valign(gtk::Align::End).margin_bottom(2).build();
    let name = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-gauge-name"]).build();
    let o = gtk::Overlay::new();
    o.set_child(Some(&area));
    o.add_overlay(&value);
    b.append(&o);
    b.append(&name);
    let current = Rc::new(Cell::new(f64::NAN));
    let severity = cfg["severity"].clone();
    let segments = cfg["segments"].clone();
    let needle = cfg["needle"].as_bool() == Some(true);
    {
        let current = current.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let pal = crate::theme::palette();
            let (w, h) = (w as f64, h as f64);
            let thick = (h * 0.2).max(16.0);
            let r = (w / 2.0).min(h) - thick / 2.0 - 2.0;
            let (cx, cy) = (w / 2.0, h - 2.0);
            cr.set_line_width(thick);
            cr.set_line_cap(gtk::cairo::LineCap::Butt);
            cr.set_source_rgba(pal.track.0 as f64, pal.track.1 as f64, pal.track.2 as f64, 1.0);
            cr.arc(cx, cy, r, std::f64::consts::PI, 2.0 * std::f64::consts::PI);
            let _ = cr.stroke();
            let v = current.get();
            if v.is_nan() {
                return;
            }
            let frac = ((v - min) / (max - min)).clamp(0.0, 1.0);
            let c = gauge_colour(v, &severity, &segments).unwrap_or((pal.primary.0 as f64, pal.primary.1 as f64, pal.primary.2 as f64));
            cr.set_source_rgba(c.0, c.1, c.2, 1.0);
            if needle {
                let a = std::f64::consts::PI * (1.0 + frac);
                cr.set_line_width(4.0);
                cr.move_to(cx, cy);
                cr.line_to(cx + r * a.cos(), cy + r * a.sin());
            } else {
                cr.arc(cx, cy, r, std::f64::consts::PI, std::f64::consts::PI * (1.0 + frac));
            }
            let _ = cr.stroke();
        });
    }
    let weak = area.downgrade();
    crate::theme::on_change(move || {
        if let Some(a) = weak.upgrade() {
            a.queue_draw();
        }
    });
    let (id2, cfg2, area2) = (id.clone(), cfg.clone(), area.clone());
    follow(&b, vec![id.clone()], move || {
        name.set_label(&name_of(&cfg2, &id2));
        let Some(e) = entity(&id2) else { return };
        let raw = match cfg2["attribute"].as_str() {
            Some(a) => e.attr_f64(a),
            None => e.state.parse::<f64>().ok(),
        };
        current.set(raw.unwrap_or(f64::NAN));
        let unit = cfg2["unit"].as_str().or(e.attr_str("unit_of_measurement")).unwrap_or("");
        value.set_label(&match raw {
            Some(v) if unit == "%" => model::percent(&model::trim_num(v)),
            Some(v) => format!("{} {unit}", model::trim_num(v)).trim().to_string(),
            None => model::state_text(&e),
        });
        area2.queue_draw();
    });
    action::attach(ctx, &b, cfg, Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

pub fn rgb_of(class: &str) -> (f64, f64, f64) {
    let hex = match class {
        "hc-red" => 0xF44336,
        "hc-pink" => 0xE91E63,
        "hc-purple" => 0x926BC7,
        "hc-deep-purple" => 0x6E41AB,
        "hc-indigo" => 0x3F51B5,
        "hc-blue" => 0x2196F3,
        "hc-light-blue" => 0x03A9F4,
        "hc-cyan" => 0x00BCD4,
        "hc-teal" => 0x009688,
        "hc-green" => 0x4CAF50,
        "hc-light-green" => 0x8BC34A,
        "hc-lime" => 0xCDDC39,
        "hc-yellow" => 0xFFEB3B,
        "hc-amber" => 0xFFC107,
        "hc-orange" => 0xFF9800,
        "hc-deep-orange" => 0xFF6F22,
        "hc-brown" => 0x795548,
        "hc-blue-grey" => 0x607D8B,
        "hc-black" => 0x000000,
        "hc-white" => 0xFFFFFF,
        _ => 0x9E9E9E,
    };
    (((hex >> 16) & 255) as f64 / 255.0, ((hex >> 8) & 255) as f64 / 255.0, (hex & 255) as f64 / 255.0)
}

/// A gauge's colour for a value: its segments, else its severity (green, yellow, red from).
fn gauge_colour(v: f64, severity: &Value, segments: &Value) -> Option<(f64, f64, f64)> {
    if let Some(segs) = segments.as_array() {
        let mut best: Option<(f64, &str)> = None;
        for s in segs {
            let from = s["from"].as_f64()?;
            if v >= from && best.is_none_or(|(b, _)| from >= b) {
                best = Some((from, s["color"].as_str().unwrap_or("")));
            }
        }
        return best.and_then(|(_, c)| look::named(c)).map(rgb_of);
    }
    let sev = severity.as_object()?;
    let mut levels: Vec<(f64, &str)> = ["green", "yellow", "red"].iter().filter_map(|k| sev.get(*k).and_then(|x| x.as_f64()).map(|x| (x, *k))).collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cur = None;
    for (from, c) in levels {
        if v >= from {
            cur = Some(c);
        }
    }
    cur.and_then(look::named).map(rgb_of)
}

// ---------------------------------------------------------------- graphs

/// A history graph of one entity for the last `hours`, loaded when it's first shown.
pub fn history_chart(id: &str, hours: f64, with_name: bool) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if with_name {
        b.append(&label(&live::active().map(|c| c.name(id)).unwrap_or_else(|| id.to_string()), &["meta"]));
    }
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    slot.set_size_request(-1, 64);
    b.append(&slot);
    let loaded = Rc::new(Cell::new(false));
    let (id, slot2) = (id.to_string(), slot.clone());
    b.connect_map(move |_| {
        if loaded.replace(true) {
            return;
        }
        let Some(c) = live::active() else {
            loaded.set(false);
            return;
        };
        let session = c.session();
        let numeric = c.entity(&id).is_some_and(|e| model::is_numeric(&e));
        let unit = c.entity(&id).and_then(|e| e.attr_str("unit_of_measurement").map(str::to_owned)).unwrap_or_default();
        let end = api::now_secs();
        let start = end - (hours * 3600.0) as i64;
        let (id, slot, loaded) = (id.clone(), slot2.clone(), loaded.clone());
        rt::spawn_local(async move {
            let id2 = id.clone();
            let r = rt::run(async move { api::ha::history(&session, &id2, start, end).await }).await;
            widgets::clear(&slot);
            match r {
                Ok(p) if p.is_empty() => slot.append(&note(t("No history in this time."))),
                Ok(p) => slot.append(&crate::ui::chart::graph(p, start as f64, end as f64, numeric, unit)),
                Err(e) => {
                    loaded.set(false);
                    slot.append(&note(&e.message()));
                }
            }
        });
    });
    b.upcast()
}

fn history_graph(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let hours = cfg["hours_to_show"].as_f64().unwrap_or(24.0);
    for x in cfg["entities"].as_array().into_iter().flatten() {
        if let Some(id) = ent(x) {
            let w = history_chart(&id, hours, true);
            action::attach(ctx, &w, &json!({}), Some(id), D::MoreInfo, D::None);
            b.append(&w);
        }
    }
    b.upcast()
}

fn statistics_graph(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let mut ids: Vec<String> = cfg["entities"].as_array().into_iter().flatten().filter_map(ent).collect();
    if let Some(e) = ent(cfg) {
        ids.push(e);
    }
    let days = cfg["days_to_show"].as_f64().unwrap_or(30.0);
    let period = cfg["period"].as_str().unwrap_or(if days > 7.0 { "day" } else { "hour" }).to_string();
    let stat_type = cfg["stat_types"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()).or(cfg["stat_type"].as_str()).unwrap_or("mean").to_string();
    for id in ids {
        let w = gtk::Box::new(gtk::Orientation::Vertical, 4);
        w.append(&label(&live::active().map(|c| c.name(&id)).unwrap_or_else(|| id.clone()), &["meta"]));
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        slot.set_size_request(-1, 64);
        w.append(&slot);
        let loaded = Rc::new(Cell::new(false));
        let (id2, period, stat_type) = (id.clone(), period.clone(), stat_type.clone());
        w.connect_map(move |_| {
            if loaded.replace(true) {
                return;
            }
            let Some(c) = live::active() else {
                loaded.set(false);
                return;
            };
            let end = api::now_secs();
            let start = end - (days * 86400.0) as i64;
            let unit = c.entity(&id2).and_then(|e| e.attr_str("unit_of_measurement").map(str::to_owned)).unwrap_or_default();
            let msg = json!({"type": "recorder/statistics_during_period", "start_time": api::ha::iso(start), "end_time": api::ha::iso(end), "statistic_ids": [id2], "period": period, "types": ["mean", "min", "max", "state", "sum", "change"]});
            let (slot, id3, stat_type, loaded) = (slot.clone(), id2.clone(), stat_type.clone(), loaded.clone());
            rt::spawn_local(async move {
                let r = c.call(msg).await;
                widgets::clear(&slot);
                match r {
                    Ok(v) => {
                        let pts: Vec<api::ha::Point> = v[&id3]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|p| {
                                let t = p["start"].as_f64()? / 1000.0;
                                let val = p[stat_type.as_str()].as_f64().or(p["mean"].as_f64()).or(p["state"].as_f64()).or(p["change"].as_f64())?;
                                Some((t, val.to_string()))
                            })
                            .collect();
                        if pts.is_empty() {
                            slot.append(&note(t("No statistics in this time.")));
                        } else {
                            slot.append(&crate::ui::chart::graph(pts, start as f64, end as f64, true, unit));
                        }
                    }
                    Err(e) => {
                        loaded.set(false);
                        slot.append(&note(&e.message()));
                    }
                }
            });
        });
        action::attach(ctx, &w, &json!({}), Some(id), D::MoreInfo, D::None);
        b.append(&w);
    }
    b.upcast()
}

// ---------------------------------------------------------------- climate, humidifier, light

/// A big value with − and + (thermostat, humidifier): sends the new target a second after the last tap.
fn stepper(ctx: &Rc<Ctx>, id: &str, attr: &'static str, service: &'static str, label_text: &str) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let caption = gtk::Label::builder().label(label_text).css_classes(["meta"]).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    row.set_halign(gtk::Align::Center);
    let minus = gtk::Button::builder().icon_name("value-decrease-symbolic").tooltip_text(t("Lower")).css_classes(["circle-control"]).valign(gtk::Align::Center).build();
    let plus = gtk::Button::builder().icon_name("value-increase-symbolic").tooltip_text(t("Higher")).css_classes(["circle-control"]).valign(gtk::Align::Center).build();
    let value = gtk::Label::builder().css_classes(["ha-big-value"]).width_chars(5).build();
    row.append(&minus);
    row.append(&value);
    row.append(&plus);
    b.append(&caption);
    b.append(&row);
    let pending: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
    let planned: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let humid = attr == "humidity";
    let show = {
        let (value, id) = (value.clone(), id.to_string());
        move |v: Option<f64>| {
            let u = if humid { "%".to_string() } else { entity(&id).and_then(|e| e.attr_str("temperature_unit").map(str::to_owned)).or_else(|| live::active().map(|c| c.temperature_unit())).unwrap_or_else(|| "°".into()) };
            value.set_label(&v.map(|v| format!("{} {u}", model::trim_num(v))).unwrap_or_else(|| "–".into()));
        }
    };
    for (btn, sign) in [(&minus, -1.0), (&plus, 1.0)] {
        let (ctx, id, pending, planned, show) = (ctx.clone(), id.to_string(), pending.clone(), planned.clone(), show.clone());
        btn.connect_clicked(move |_| {
            let Some(e) = entity(&id) else { return };
            let step = if humid { 1.0 } else { e.attr_f64("target_temp_step").unwrap_or(if e.attr_str("temperature_unit") == Some("°F") { 1.0 } else { 0.5 }) };
            let (lo, hi) = if humid { (e.attr_f64("min_humidity").unwrap_or(0.0), e.attr_f64("max_humidity").unwrap_or(100.0)) } else { (e.attr_f64("min_temp").unwrap_or(7.0), e.attr_f64("max_temp").unwrap_or(35.0)) };
            let Some(cur) = pending.get().or(e.attr_f64(attr)) else { return };
            let next = (((cur + sign * step) / step).round() * step).clamp(lo, hi);
            pending.set(Some(next));
            show(Some(next));
            if let Some(p) = planned.take() {
                p.remove();
            }
            let mut data = json!({attr: next});
            // A thermostat with a range keeps the other end.
            if let (Some(l), Some(h)) = (e.attr_f64("target_temp_low"), e.attr_f64("target_temp_high")) {
                if attr == "target_temp_low" {
                    data["target_temp_high"] = json!(h);
                } else if attr == "target_temp_high" {
                    data["target_temp_low"] = json!(l);
                }
            }
            let domain = e.domain().to_string();
            let (ctx, id, pending, p2) = (ctx.clone(), id.clone(), pending.clone(), planned.clone());
            planned.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
                p2.set(None);
                pending.set(None);
                call(&ctx, &id, &domain, service, data);
            })));
        });
    }
    let (id2, pending2) = (id.to_string(), pending.clone());
    follow(&b, vec![id.to_string()], move || {
        if pending2.get().is_none() {
            let e = entity(&id2);
            show(e.as_ref().and_then(|e| e.attr_f64(attr)));
            let ok = e.as_ref().is_some_and(|e| !e.unavailable() && e.attr_f64(attr).is_some());
            minus.set_sensitive(ok);
            plus.set_sensitive(ok);
        }
    });
    b.upcast()
}

fn thermostat(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    b.add_css_class("ha-centered");
    b.add_css_class("ha-thermostat");
    let name = gtk::Label::builder().css_classes(["ha-thermostat-name"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
    b.append(&name);
    b.append(&crate::ui::controls::climate_dial(&ctx.win, &id, 250));
    for f in cfg["features"].as_array().into_iter().flatten() {
        if let Some(w) = feature(ctx, &id, f) {
            b.append(&w);
        }
    }
    let (id2, cfg2, name2) = (id.clone(), cfg.clone(), name.clone());
    follow(&b, vec![id.clone()], move || name2.set_label(&name_of(&cfg2, &id2)));
    // The ⋮ of Home Assistant's card: the details.
    let more = gtk::Button::builder().icon_name("mdi-dots-vertical-symbolic").tooltip_text(t("Details")).css_classes(["flat", "circular", "ha-card-more"]).halign(gtk::Align::End).valign(gtk::Align::Start).build();
    {
        let (w, id) = (ctx.win.clone(), id.clone());
        more.connect_clicked(move |_| crate::ui::detail::open(&w, &id));
    }
    let o = gtk::Overlay::new();
    o.set_child(Some(&b));
    o.add_overlay(&more);
    o.upcast()
}

fn humidifier(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    b.add_css_class("ha-centered");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let name = gtk::Label::builder().css_classes(["card-title"]).hexpand(true).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    top.append(&name);
    if let Some(w) = feature(ctx, &id, &json!({"type": "toggle"})) {
        if let Some(sw) = w.last_child() {
            sw.unparent();
            top.append(&sw);
        }
    }
    b.append(&top);
    let current = gtk::Label::builder().css_classes(["meta"]).build();
    b.append(&current);
    b.append(&stepper(ctx, &id, "humidity", "set_humidity", t("Target humidity")));
    for f in cfg["features"].as_array().into_iter().flatten() {
        if let Some(w) = feature(ctx, &id, f) {
            b.append(&w);
        }
    }
    let (id2, cfg2, name2) = (id.clone(), cfg.clone(), name.clone());
    follow(&b, vec![id.clone()], move || {
        name2.set_label(&name_of(&cfg2, &id2));
        if let Some(e) = entity(&id2) {
            let mut parts = vec![model::state_text(&e)];
            if let Some(h) = e.attr_f64("current_humidity") {
                parts.push(f("Now {value}", &[("value", &format!("{} %", model::trim_num(h)))]));
            }
            if let Some(m) = e.attr_str("mode") {
                parts.push(model::capitalise(m));
            }
            current.set_label(&parts.join(" · "));
        }
    });
    action::attach(ctx, &name, &json!({}), Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

fn light(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    b.add_css_class("ha-centered");
    let icon = gtk::Button::builder().css_classes(["ha-light-button"]).halign(gtk::Align::Center).tooltip_text(t("On or off")).build();
    let img = gtk::Image::builder().pixel_size(40).build();
    icon.set_child(Some(&img));
    let pct = gtk::Label::builder().css_classes(["tile-state"]).build();
    let name = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build();
    b.append(&icon);
    b.append(&pct);
    b.append(&name);
    if entity(&id).is_some_and(|e| e.attr("supported_color_modes").as_array().is_some_and(|m| m.iter().any(|x| x != "onoff"))) {
        if let Some(w) = feature(ctx, &id, &json!({"type": "light-brightness"})) {
            b.append(&w);
        }
    }
    let (id2, cfg2, ib, name2) = (id.clone(), cfg.clone(), icon.clone(), name.clone());
    follow(&b, vec![id.clone()], move || {
        name2.set_label(&name_of(&cfg2, &id2));
        if let Some(e) = entity(&id2) {
            img.set_icon_name(Some(icon_of(&e, &cfg2)));
            look::paint(&ib, colour(&e, &cfg2));
            pct.set_label(&model::state_text(&e));
        }
    });
    let a = action::configured(cfg, "tap_action", D::Toggle, Some(&id));
    {
        let (ctx, id) = (ctx.clone(), id.clone());
        icon.connect_clicked(move |_| action::run(&ctx, &a, Some(&id)));
    }
    let mut hold = cfg.clone();
    hold["tap_action"] = json!({"action": "more-info"});
    action::attach(ctx, &name, &hold, Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

fn media(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    crate::ui::tile::wide(&ctx.win, &id)
}

// ---------------------------------------------------------------- weather

fn weather(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    if cfg["show_current"].as_bool() != Some(false) {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let icon = gtk::Image::builder().pixel_size(44).build();
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let cond_l = label("", &["tile-name"]);
        let name = label("", &["meta"]);
        text.append(&cond_l);
        text.append(&name);
        let temp = gtk::Label::builder().css_classes(["ha-big-value"]).valign(gtk::Align::Center).build();
        top.append(&icon);
        top.append(&text);
        top.append(&temp);
        b.append(&top);
        let extra = label("", &["meta"]);
        b.append(&extra);
        let (id2, cfg2) = (id.clone(), cfg.clone());
        follow(&b, vec![id.clone()], move || {
            name.set_label(&name_of(&cfg2, &id2));
            let Some(e) = entity(&id2) else { return };
            icon.set_icon_name(Some(model::weather_icon(&e.state)));
            cond_l.set_label(model::weather_text(&e.state));
            temp.set_label(&e.attr_f64("temperature").map(|v| format!("{}{}", model::trim_num(v), e.attr_str("temperature_unit").unwrap_or("°"))).unwrap_or_default());
            let mut parts = vec![];
            if let Some(h) = e.attr_f64("humidity") {
                parts.push(format!("{} {} %", t("Humidity"), model::trim_num(h)));
            }
            if let Some(w) = e.attr_f64("wind_speed") {
                parts.push(format!("{} {} {}", t("Wind"), model::trim_num(w), e.attr_str("wind_speed_unit").unwrap_or("")));
            }
            extra.set_label(&parts.join(" · "));
            extra.set_visible(!parts.is_empty());
        });
    }
    if cfg["show_forecast"].as_bool() != Some(false) {
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.set_homogeneous(true);
        b.append(&strip);
        let sf = entity(&id).map(|e| e.supported()).unwrap_or(0);
        let wanted = cfg["forecast_type"].as_str().unwrap_or("daily").to_string();
        // Daily = 1, hourly = 2, twice daily = 4.
        let kind = match wanted.as_str() {
            "hourly" if sf & 2 != 0 => "hourly",
            "twice_daily" if sf & 4 != 0 => "twice_daily",
            _ if sf & 1 != 0 => "daily",
            _ if sf & 4 != 0 => "twice_daily",
            _ => "hourly",
        }
        .to_string();
        let loaded = Rc::new(Cell::new(false));
        let (id2, strip2) = (id.clone(), strip.clone());
        strip.connect_map(move |_| {
            if loaded.replace(true) {
                return;
            }
            let Some(c) = live::active() else {
                loaded.set(false);
                return;
            };
            let (id, strip, kind) = (id2.clone(), strip2.clone(), kind.clone());
            rt::spawn_local(async move {
                let r = c.service_response("weather", "get_forecasts", &id, json!({"type": kind})).await;
                widgets::clear(&strip);
                let list = r.ok().and_then(|v| v[&id]["forecast"].as_array().cloned()).unwrap_or_default();
                let unit = c.entity(&id).and_then(|e| e.attr_str("temperature_unit").map(str::to_owned)).unwrap_or_else(|| "°".into());
                for item in list.iter().take(5) {
                    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
                    let when = item["datetime"].as_str().and_then(api::ha::parse_time).unwrap_or(0.0);
                    let lbl = if kind == "hourly" { crate::fmt::clock(when) } else { weekday(when) };
                    col.append(&gtk::Label::builder().label(&lbl).css_classes(["meta"]).build());
                    col.append(&gtk::Image::builder().icon_name(model::weather_icon(item["condition"].as_str().unwrap_or(""))).pixel_size(22).build());
                    if let Some(hi) = item["temperature"].as_f64() {
                        col.append(&gtk::Label::builder().label(format!("{}{unit}", model::trim_num(hi))).css_classes(["tile-name"]).build());
                    }
                    if let Some(lo) = item["templow"].as_f64() {
                        col.append(&gtk::Label::builder().label(format!("{}{unit}", model::trim_num(lo))).css_classes(["meta"]).build());
                    }
                    strip.append(&col);
                }
            });
        });
    }
    action::attach(ctx, &b, cfg, Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

/// A short weekday name in the phone's language.
fn weekday(ts: f64) -> String {
    gtk::glib::DateTime::from_unix_local(ts as i64).ok().and_then(|d| d.format("%a").ok()).map(|s| s.to_string()).unwrap_or_default()
}

// ---------------------------------------------------------------- alarm panel

fn alarm(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let b = frame();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let name = label("", &["card-title"]);
    name.set_hexpand(true);
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    chip.add_css_class("ha-alarm-chip");
    chip.set_valign(gtk::Align::Center);
    let icon = gtk::Image::builder().pixel_size(20).build();
    let state = gtk::Label::new(None);
    chip.append(&icon);
    chip.append(&state);
    top.append(&name);
    top.append(&chip);
    b.append(&top);
    let code = gtk::Entry::builder().placeholder_text(t("Code")).visibility(false).input_purpose(gtk::InputPurpose::Pin).build();
    b.append(&code);
    let buttons = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(8).row_spacing(8).min_children_per_line(1).max_children_per_line(3).homogeneous(true).build();
    b.append(&buttons);
    let states: Vec<String> = cfg["states"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_else(|| vec!["arm_home".into(), "arm_away".into()]);
    let (ctx2, id2, cfg2, code2) = (ctx.clone(), id.clone(), cfg.clone(), code.clone());
    follow(&b, vec![id.clone()], move || {
        name.set_label(&name_of(&cfg2, &id2));
        let Some(e) = entity(&id2) else { return };
        icon.set_icon_name(Some(icon_of(&e, &cfg2)));
        look::paint(&chip, look::state_colour(&e).or(Some("hc-grey")));
        state.set_label(model::alarm_text(&e.state));
        let needs_code = !e.attr("code_format").is_null();
        code2.set_visible(needs_code);
        while let Some(c) = buttons.first_child() {
            buttons.remove(&c);
        }
        let actions: Vec<(String, String)> = if e.state == "disarmed" {
            states
                .iter()
                .map(|s| {
                    let l = match s.as_str() {
                        "arm_home" => t("Arm home"),
                        "arm_away" => t("Arm away"),
                        "arm_night" => t("Arm night"),
                        "arm_vacation" => t("Arm vacation"),
                        "arm_custom_bypass" => t("Custom bypass"),
                        _ => t("Arm"),
                    };
                    (format!("alarm_{s}"), l.to_string())
                })
                .collect()
        } else {
            vec![("alarm_disarm".into(), t("Disarm").into())]
        };
        for (svc, l) in actions {
            let btn = gtk::Button::builder().label(&l).css_classes(["ha-feature-button"]).build();
            let (ctx, id, code) = (ctx2.clone(), id2.clone(), code2.clone());
            btn.connect_clicked(move |_| {
                let mut data = json!({});
                if WidgetExt::is_visible(&code) && !code.text().is_empty() {
                    data["code"] = json!(code.text().to_string());
                }
                code.set_text("");
                call(&ctx, &id, "alarm_control_panel", &svc, data);
            });
            buttons.insert(&btn, -1);
        }
    });
    action::attach(ctx, &top, &json!({}), Some(id), D::MoreInfo, D::MoreInfo);
    b.upcast()
}

// ---------------------------------------------------------------- area

fn area(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(area_id) = cfg["area"].as_str().map(str::to_owned) else { return placeholder(ctx, cfg) };
    if cfg["display_type"] == "compact" {
        return area_compact(ctx, cfg, &area_id);
    }
    let b = frame();
    b.add_css_class("flush");
    let c = live::active();
    let a = c.as_ref().and_then(|c| c.areas.borrow().iter().find(|a| a.id == area_id).cloned());
    let ids: Vec<String> = c.as_ref().map(|c| c.entities.borrow().keys().filter(|i| c.area_of(i).as_deref() == Some(area_id.as_str()) && c.visible(i)).cloned().collect()).unwrap_or_default();
    let camera = cfg["camera_image"].as_str().map(str::to_owned);
    let picture = a.as_ref().and_then(|a| a.picture.clone());
    if camera.is_some() || picture.is_some() || cfg["image"].is_string() {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).height_request(140).css_classes(["ha-card-picture"]).build();
        pic.set_overflow(gtk::Overflow::Hidden);
        match (&camera, &picture) {
            (Some(cam), _) => crate::ui::camera::keep_fresh(&pic, cam, 10),
            (None, Some(p)) => load_image(&pic, p),
            _ => load_image(&pic, cfg["image"].as_str().unwrap_or("")),
        }
        b.append(&pic);
    }
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    inner.add_css_class("ha-card-inner");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    if let Some(i) = a.as_ref().and_then(|a| a.icon.as_deref()).and_then(look::mdi) {
        top.append(&gtk::Image::from_icon_name(i));
    }
    let name = label(&cfg["name"].as_str().map(str::to_owned).or(a.as_ref().map(|a| a.name.clone())).unwrap_or_else(|| area_id.clone()), &["card-title"]);
    name.set_hexpand(true);
    top.append(&name);
    let alerts = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    top.append(&alerts);
    inner.append(&top);
    let sensors = label("", &["meta"]);
    inner.append(&sensors);
    let toggles_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    inner.append(&toggles_row);
    b.append(&inner);
    let sensor_classes: Vec<String> = cfg["sensor_classes"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_else(|| vec!["temperature".into(), "humidity".into()]);
    let alert_classes: Vec<String> = cfg["alert_classes"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_else(|| vec!["moisture".into(), "motion".into()]);
    // A button per kind that turns all of them on or off.
    let mut kinds: Vec<(&str, Vec<String>, gtk::Button)> = vec![];
    for d in ["light", "switch", "fan"] {
        let list: Vec<String> = ids.iter().filter(|i| i.split('.').next() == Some(d)).cloned().collect();
        if list.is_empty() {
            continue;
        }
        let btn = gtk::Button::builder().icon_name(match d {
            "light" => "homectrl-light-symbolic",
            "switch" => "homectrl-switch-symbolic",
            _ => "homectrl-fan-symbolic",
        })
        .tooltip_text(model::domain_name(d))
        .css_classes(["tile-icon"])
        .build();
        let (list2, ctx2) = (list.clone(), ctx.clone());
        btn.connect_clicked(move |_| {
            let on = list2.iter().any(|i| entity(i).is_some_and(|e| e.state == "on"));
            let (ids, w) = (list2.clone(), ctx2.win.clone());
            rt::spawn_local(async move {
                let Some(c) = live::active() else { return };
                let msg = json!({"type": "call_service", "domain": "homeassistant", "service": if on { "turn_off" } else { "turn_on" }, "service_data": {}, "target": {"entity_id": ids}});
                if let Err(e) = c.call(msg).await {
                    w.toast(&e.message());
                }
            });
        });
        toggles_row.append(&btn);
        kinds.push((d, list, btn));
    }
    let watch = ids.clone();
    follow(&b, watch, move || {
        let Some(c) = live::active() else { return };
        let mut parts = vec![];
        for class in &sensor_classes {
            let vals: Vec<(f64, String)> = ids
                .iter()
                .filter(|i| i.starts_with("sensor."))
                .filter_map(|i| c.entity(i))
                .filter(|e| e.device_class() == class)
                .filter_map(|e| Some((e.state.parse::<f64>().ok()?, e.attr_str("unit_of_measurement").unwrap_or("").to_string())))
                .collect();
            if let Some((_, unit)) = vals.first() {
                let avg = vals.iter().map(|(v, _)| v).sum::<f64>() / vals.len() as f64;
                parts.push(if unit == "%" { format!("{} %", model::trim_num(avg)) } else { format!("{} {unit}", model::trim_num(avg)) });
            }
        }
        sensors.set_label(&parts.join(" · "));
        sensors.set_visible(!parts.is_empty());
        widgets::clear(&alerts);
        for class in &alert_classes {
            if let Some(e) = ids.iter().filter(|i| i.starts_with("binary_sensor.")).filter_map(|i| c.entity(i)).find(|e| e.device_class() == class && e.state == "on") {
                let img = gtk::Image::builder().icon_name(model::icon(&e)).tooltip_text(c.name(&e.id)).build();
                look::paint(&img, look::state_colour(&e));
                alerts.append(&img);
            }
        }
        for (_, list, btn) in &kinds {
            let on = list.iter().filter_map(|i| c.entity(i)).find(|e| e.state == "on");
            look::paint(btn, on.as_ref().and_then(look::state_colour));
        }
    });
    let mut acfg = cfg.clone();
    if acfg["tap_action"].is_null() {
        if let Some(p) = cfg["navigation_path"].as_str() {
            acfg["tap_action"] = json!({"action": "navigate", "navigation_path": p});
        }
    }
    action::attach(ctx, &top, &acfg, None, D::None, D::None);
    b.upcast()
}

// ---------------------------------------------------------------- pictures

pub(crate) fn picture_box(height: i32) -> gtk::Picture {
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).height_request(height).css_classes(["ha-card-picture"]).hexpand(true).build();
    pic.set_overflow(gtk::Overflow::Hidden);
    pic
}

/// Shows an entity's picture: a camera's latest frame, an image entity, or its entity_picture.
pub(crate) fn entity_picture(pic: &gtk::Picture, id: &str) {
    if id.starts_with("camera.") {
        crate::ui::camera::keep_fresh(pic, id, 10);
        return;
    }
    let last = Rc::new(RefCell::new(String::new()));
    let (pic2, id2) = (pic.clone(), id.to_string());
    follow(pic, vec![id.to_string()], move || {
        if let Some(p) = entity(&id2).and_then(|e| e.attr_str("entity_picture").map(str::to_owned)) {
            if *last.borrow() != p {
                last.replace(p.clone());
                load_image(&pic2, &p);
            }
        }
    });
}

fn picture(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let pic = picture_box(180);
    pic.set_content_fit(gtk::ContentFit::Cover);
    // As tall as the picture is for the card's width.
    pic.connect_paintable_notify(|p| {
        if let Some(r) = p.paintable().map(|x| x.intrinsic_aspect_ratio()).filter(|r| *r > 0.0) {
            let w = if p.width() > 0 { p.width() } else { 328 };
            p.set_height_request((w as f64 / r).round() as i32);
        }
    });
    match cfg["image_entity"].as_str() {
        Some(id) => entity_picture(&pic, id),
        None => load_image(&pic, cfg["image"].as_str().or(cfg["image"]["media_content_id"].as_str()).unwrap_or("")),
    }
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("ha-picture-card");
    holder.append(&pic);
    let id = cfg["image_entity"].as_str().map(str::to_owned);
    action::attach(ctx, &holder, cfg, id.clone(), if id.is_some() { D::MoreInfo } else { D::None }, D::None);
    holder.upcast()
}

/// A bar at the bottom of a picture (name, state, icons).
fn overlay_bar() -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("ha-picture-bar");
    bar.set_valign(gtk::Align::End);
    bar
}

fn picture_entity(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let pic = picture_box(190);
    match (cfg["camera_image"].as_str(), cfg["image"].as_str()) {
        (Some(cam), _) => crate::ui::camera::keep_fresh(&pic, cam, 10),
        (None, Some(img)) => load_image(&pic, img),
        _ => entity_picture(&pic, &id),
    }
    let o = gtk::Overlay::new();
    o.add_css_class("ha-picture-card");
    o.set_child(Some(&pic));
    let bar = overlay_bar();
    let name = label("", &["on-dark", "tile-name"]);
    name.set_hexpand(true);
    let state = label("", &["on-dark", "tile-state"]);
    bar.append(&name);
    bar.append(&state);
    name.set_visible(cfg["show_name"].as_bool() != Some(false));
    state.set_visible(cfg["show_state"].as_bool() != Some(false));
    if name.is_visible() || state.is_visible() {
        o.add_overlay(&bar);
    }
    let (id2, cfg2) = (id.clone(), cfg.clone());
    follow(&o, vec![id.clone()], move || {
        name.set_label(&name_of(&cfg2, &id2));
        if let Some(e) = entity(&id2) {
            state.set_label(&model::state_text(&e));
        }
    });
    action::attach(ctx, &o, cfg, Some(id), D::MoreInfo, D::MoreInfo);
    o.upcast()
}

fn picture_glance(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let pic = picture_box(190);
    let main_entity = ent(cfg);
    match (cfg["camera_image"].as_str(), cfg["image"].as_str(), cfg["image_entity"].as_str(), &main_entity) {
        (Some(cam), ..) => crate::ui::camera::keep_fresh(&pic, cam, 10),
        (None, Some(img), ..) => load_image(&pic, img),
        (None, None, Some(ie), _) => entity_picture(&pic, ie),
        (None, None, None, Some(id)) => entity_picture(&pic, id),
        _ => {}
    }
    let o = gtk::Overlay::new();
    o.add_css_class("ha-picture-card");
    o.set_child(Some(&pic));
    let bar = overlay_bar();
    let title = label(cfg["title"].as_str().unwrap_or(""), &["on-dark", "tile-name"]);
    title.set_hexpand(true);
    bar.append(&title);
    for x in cfg["entities"].as_array().into_iter().flatten() {
        let Some(id) = ent(x) else { continue };
        let ecfg = if x.is_object() { x.clone() } else { json!({"entity": id}) };
        let btn = gtk::Button::builder().css_classes(["flat", "on-dark", "ha-glance-icon"]).tooltip_text(name_of(&ecfg, &id)).build();
        let (b2, id2, e2) = (btn.clone(), id.clone(), ecfg.clone());
        follow(&btn, vec![id.clone()], move || {
            if let Some(e) = entity(&id2) {
                b2.set_icon_name(icon_of(&e, &e2));
                if model::is_on(&e) { b2.add_css_class("lit") } else { b2.remove_css_class("lit") }
            }
        });
        let a = action::configured(&ecfg, "tap_action", D::ToggleOrInfo, Some(&id));
        let ctx2 = ctx.clone();
        btn.connect_clicked(move |_| action::run(&ctx2, &a, Some(&id)));
        bar.append(&btn);
    }
    o.add_overlay(&bar);
    let d = if main_entity.is_some() { D::MoreInfo } else { D::None };
    action::attach(ctx, &pic, cfg, main_entity, d, d);
    o.upcast()
}

// ---------------------------------------------------------------- markdown

fn markdown_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    if cfg["text_only"].as_bool() == Some(true) {
        b.remove_css_class("ha-card");
        b.add_css_class("ha-text-only");
    }
    let l = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).use_markup(true).css_classes(["ha-markdown"]).build();
    {
        let ctx = ctx.clone();
        l.connect_activate_link(move |_, uri| {
            action::open_url(&ctx, uri);
            glib::Propagation::Stop
        });
    }
    b.append(&l);
    let content = cfg["content"].as_str().unwrap_or("").to_string();
    if !(content.contains("{{") || content.contains("{%") || content.contains("{#")) {
        l.set_markup(&markdown::to_markup(&content));
        return b.upcast();
    }
    // A template: Home Assistant renders it, and again whenever what it uses changes.
    l.set_markup(&markdown::to_markup(&content.split("{{").next().unwrap_or("")));
    let sub: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let start = {
        let (l, sub, content, entity) = (l.clone(), sub.clone(), content.clone(), cfg["entity_id"].clone());
        move || {
            if sub.get().is_some() {
                return;
            }
            let Some(c) = live::active().filter(|c| c.connected()) else { return };
            let l2 = l.clone();
            let mut msg = json!({"type": "render_template", "template": content, "strict": false, "report_errors": false});
            if !entity.is_null() {
                msg["entity_ids"] = entity.clone();
            }
            if let Some(u) = c.user.borrow()["id"].as_str() {
                msg["variables"] = json!({"user": c.user.borrow()["name"], "user_id": u});
            }
            let id = c.subscribe(msg, move |ev| {
                if let Some(r) = ev["result"].as_str() {
                    l2.set_markup(&markdown::to_markup(r));
                } else if let Some(n) = ev["result"].as_f64() {
                    l2.set_markup(&markdown::to_markup(&model::trim_num(n)));
                } else if let Some(e) = ev["error"].as_str() {
                    l2.set_markup(&markdown::to_markup(e));
                }
            });
            sub.set(id);
        }
    };
    let stop = {
        let sub = sub.clone();
        move || {
            if let (Some(id), Some(c)) = (sub.take(), live::active()) {
                c.unsubscribe(id);
            }
        }
    };
    {
        let start = start.clone();
        l.connect_map(move |_| start());
    }
    {
        let stop = stop.clone();
        l.connect_unmap(move |_| stop());
    }
    // After a reconnection the subscription is gone: again.
    let (sub2, l3) = (sub.clone(), l.clone());
    live::watch(&l, "", move |ch| {
        if let live::Change::Status = ch {
            sub2.set(None);
            if l3.is_mapped() {
                start();
            }
        }
    });
    b.upcast()
}

// ---------------------------------------------------------------- map, web pages, placeholder

/// Maps aren't drawn: a note, and the places' entities as rows.
pub fn map_note(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let head = simple_row("find-location-symbolic", t("Map"), Some(t("HomeCtrl doesn't show maps. Where everyone is:")));
    b.append(&head);
    let mut ids: Vec<String> = cfg["entities"].as_array().into_iter().flatten().filter_map(ent).collect();
    if ids.is_empty() {
        ids = live::active().map(|c| c.entities.borrow().keys().filter(|i| i.starts_with("person.") || i.starts_with("zone.")).cloned().collect()).unwrap_or_default();
        ids.sort();
    }
    for id in ids.iter().filter(|i| !i.starts_with("zone.")) {
        b.append(&entity_row(ctx, id, &json!({"entity": id}), cfg, false));
    }
    b.upcast()
}

/// Web pages (iframe, webpage cards) open in the browser.
pub fn web_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let url = cfg["url"].as_str().unwrap_or("").to_string();
    b.append(&simple_row("web-browser-symbolic", t("Web page"), Some(t("HomeCtrl doesn't show web pages inside the app."))));
    if !url.is_empty() {
        let btn = widgets::icon_label_button("web-browser-symbolic", t("Open in browser"), &["secondary", "small"]);
        btn.set_halign(gtk::Align::Start);
        let ctx = ctx.clone();
        btn.connect_clicked(move |_| action::open_url(&ctx, &url));
        b.append(&btn);
    }
    b.upcast()
}

/// A card HomeCtrl can't draw (custom cards, newer types): what it is, and its entities as rows.
/// Home Assistant's summary cards on its Overview (lights on, climate, security, media playing,
/// maintenance, energy) and the repairs and updates waiting: a tile with a coloured icon.
fn summary_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let kind = match cfg["type"].as_str().unwrap_or("") {
        "home-summary" => cfg["summary"].as_str().unwrap_or("").to_string(),
        other => other.to_string(),
    };
    let (icon, colour, title): (&str, &str, &str) = match kind.as_str() {
        "light" => ("mdi:lamps", "hc-amber", t("Lights")),
        "climate" => ("mdi:home-thermometer", "hc-deep-orange", t("Climate")),
        "security" => ("mdi:security", "hc-blue-grey", t("Security")),
        "media_players" => ("mdi:multimedia", "hc-blue", t("Media players")),
        "maintenance" => ("mdi:wrench", "hc-grey", t("Maintenance")),
        "energy" => ("mdi:lightning-bolt", "hc-amber", t("Energy")),
        "persons" => ("mdi:account-multiple", "hc-green", t("People")),
        "repairs" => ("mdi:wrench", "hc-orange", t("Repairs")),
        "updates" => ("mdi:package-up", "hc-blue", t("Updates")),
        _ => ("mdi:information-outline", "hc-grey", ""),
    };
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    root.add_css_class("ha-tile");
    root.add_css_class("ha-summary");
    let img = gtk::Image::builder().icon_name(look::mdi(cfg["icon"].as_str().unwrap_or(icon)).unwrap_or("mdi-information-outline-symbolic")).pixel_size(24).valign(gtk::Align::Center).css_classes(["ha-tile-icon", "plain", colour]).build();
    root.append(&img);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    text.append(&gtk::Label::builder().label(cfg["name"].as_str().unwrap_or(title)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build());
    let state = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build();
    text.append(&state);
    root.append(&text);
    let fill = {
        let (state, kind) = (state.clone(), kind.clone());
        move || {
            let Some(c) = live::active() else { return };
            let s = match kind.as_str() {
                "repairs" => {
                    let n = crate::ui::home::repairs_count() as i64;
                    crate::i18n::p("{n} issue", "{n} issues", n, &[])
                }
                k => crate::home_strategy::summary_state(&c, k),
            };
            state.set_visible(!s.is_empty());
            state.set_label(&s);
        }
    };
    fill();
    live::watch(&root, "", move |ch| {
        if matches!(ch, live::Change::Entities(_) | live::Change::Registry | live::Change::Status) {
            fill();
        }
    });
    let mut a = cfg.clone();
    if kind == "repairs" && a["tap_action"].is_null() {
        a["tap_action"] = json!({"action": "url", "url_path": "/config/repairs"});
    }
    action::attach(ctx, &root, &a, None, D::None, D::None);
    root.upcast()
}

/// Home Assistant's empty state: a big icon, a title and a line of text.
fn empty_state(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let _ = ctx;
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    b.add_css_class("ha-empty-state");
    b.set_valign(gtk::Align::Center);
    b.set_vexpand(true);
    if let Some(i) = cfg["icon"].as_str().and_then(look::mdi) {
        b.append(&gtk::Image::builder().icon_name(i).pixel_size(64).css_classes(["dim-label"]).build());
    }
    if let Some(tt) = cfg["title"].as_str() {
        b.append(&gtk::Label::builder().label(tt).wrap(true).justify(gtk::Justification::Center).css_classes(["ha-empty-title"]).build());
    }
    if let Some(c) = cfg["content"].as_str() {
        b.append(&gtk::Label::builder().label(c).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build());
    }
    b.upcast()
}

/// The compact area card of Home Assistant's Overview: the area's icon and name (and its
/// temperature), like a tile; vertical when asked.
fn area_compact(ctx: &Rc<Ctx>, cfg: &Value, area_id: &str) -> gtk::Widget {
    let vertical = cfg["vertical"].as_bool() == Some(true);
    let root = gtk::Box::new(if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, if vertical { 6 } else { 10 });
    root.add_css_class("ha-tile");
    if vertical {
        root.add_css_class("vertical");
    }
    let c = live::active();
    let a = c.as_ref().and_then(|c| c.areas.borrow().iter().find(|a| a.id == area_id).cloned()).unwrap_or_default();
    let img = gtk::Image::builder().icon_name(a.icon.as_deref().and_then(look::mdi).unwrap_or("mdi-texture-box-symbolic")).pixel_size(24).css_classes(["ha-tile-icon", "plain", "hc-blue-grey"]).build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let xalign = if vertical { 0.5 } else { 0.0 };
    // Vertical (the Overview's area cards): the name on up to two lines, as Home Assistant wraps it.
    let wrap = vertical;
    text.append(&gtk::Label::builder().label(cfg["name"].as_str().unwrap_or(&a.name)).xalign(xalign).wrap(wrap).wrap_mode(gtk::pango::WrapMode::WordChar).lines(if wrap { 2 } else { -1 }).justify(if wrap { gtk::Justification::Center } else { gtk::Justification::Left }).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build());
    let sensors = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).visible(false).build();
    text.append(&sensors);
    if vertical {
        root.set_valign(gtk::Align::Fill);
        img.set_halign(gtk::Align::Center);
        img.set_vexpand(true);
        img.set_valign(gtk::Align::End);
        text.set_vexpand(true);
        text.set_valign(gtk::Align::Start);
    } else {
        img.set_valign(gtk::Align::Center);
        text.set_valign(gtk::Align::Center);
    }
    root.append(&img);
    root.append(&text);
    let wanted: Vec<String> = cfg["sensor_classes"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect();
    let watch: Vec<String> = [a.temperature.clone(), a.humidity.clone()].into_iter().flatten().collect();
    let a2 = a.clone();
    follow(&root, watch, move || {
        let Some(c) = live::active() else { return };
        let mut parts = vec![];
        for (class, sensor) in [("temperature", &a2.temperature), ("humidity", &a2.humidity)] {
            if wanted.iter().any(|w| w == class) {
                if let Some(e) = sensor.as_ref().and_then(|s| c.entity(s)) {
                    parts.push(model::state_text(&e));
                }
            }
        }
        sensors.set_label(&parts.join(" · "));
        sensors.set_visible(!parts.is_empty());
    });
    action::attach(ctx, &root, cfg, None, D::None, D::None);
    root.upcast()
}

pub(crate) fn placeholder(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = frame();
    b.add_css_class("ha-placeholder");
    let kind = cfg["type"].as_str().unwrap_or("");
    let custom = kind.starts_with("custom:");
    let title = cfg["title"].as_str().or(cfg["name"].as_str()).map(str::to_owned).unwrap_or_else(|| if custom { t("Custom card").to_string() } else { model::capitalise(&kind.replace('-', " ")) });
    let head = simple_row("view-grid-symbolic", &title, Some(&if custom { f("{type}: custom cards aren't shown in HomeCtrl.", &[("type", &kind.trim_start_matches("custom:"))]) } else { f("HomeCtrl can't show this card ({type}).", &[("type", &kind)]) }));
    b.append(&head);
    if custom && live::active().is_some_and(|c| crate::lovelace::has_custom_resources(&c.server_id)) {
        b.append(&note(t("Custom cards come from add-ons to Home Assistant's web interface, which HomeCtrl doesn't run.")));
    }
    for id in mentioned(cfg).iter().take(24) {
        b.append(&entity_row(ctx, id, &json!({"entity": id}), &json!({"type": "entities"}), true));
    }
    // Cards inside (a custom stack): drawn as far as they're known.
    for inner in cfg["cards"].as_array().into_iter().flatten() {
        if inner["type"].as_str().is_some_and(|t| !t.starts_with("custom:")) {
            b.append(&card(ctx, inner));
        }
    }
    b.upcast()
}

// ---------------------------------------------------------------- logbook, to-do, calendar

fn logbook(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let mut ids: Vec<String> = cfg["entities"].as_array().into_iter().flatten().filter_map(ent).collect();
    match &cfg["target"]["entity_id"] {
        Value::String(s) => ids.push(s.clone()),
        Value::Array(a) => ids.extend(a.iter().filter_map(|x| x.as_str().map(str::to_owned))),
        _ => {}
    }
    let hours = cfg["hours_to_show"].as_f64().unwrap_or(24.0);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.append(&list);
    let loaded = Rc::new(Cell::new(false));
    let (ctx2, list2) = (ctx.clone(), list.clone());
    list.connect_map(move |_| {
        if loaded.replace(true) {
            return;
        }
        let Some(c) = live::active() else {
            loaded.set(false);
            return;
        };
        let session = c.session();
        let end = api::now_secs();
        let start = end - (hours * 3600.0) as i64;
        let one = (ids.len() == 1).then(|| ids[0].clone());
        let (ids, list, ctx, loaded) = (ids.clone(), list2.clone(), ctx2.clone(), loaded.clone());
        rt::spawn_local(async move {
            let r = rt::run(async move { api::ha::logbook(&session, start, end, one.as_deref()).await }).await;
            widgets::clear(&list);
            match r {
                Ok(items) => {
                    let items: Vec<Value> = items.into_iter().filter(|e| ids.is_empty() || e["entity_id"].as_str().is_some_and(|i| ids.iter().any(|x| x == i))).take(25).collect();
                    if items.is_empty() {
                        list.append(&note(t("Nothing was logged in this time.")));
                    }
                    let Some(c) = live::active() else { return };
                    for it in items {
                        let id = it["entity_id"].as_str().map(str::to_owned);
                        let name = it["name"].as_str().map(str::to_owned).or_else(|| id.as_ref().map(|i| c.name(i))).unwrap_or_default();
                        let msg = it["message"].as_str().map(str::to_owned).unwrap_or_else(|| {
                            match (it["state"].as_str(), id.as_ref().and_then(|i| c.entity(i))) {
                                (Some(s), Some(mut e)) => {
                                    e.state = s.to_string();
                                    f("changed to {state}", &[("state", &model::state_text(&e).to_lowercase())])
                                }
                                (Some(s), None) => f("changed to {state}", &[("state", &s)]),
                                _ => String::new(),
                            }
                        });
                        let when = it["when"].as_f64().or_else(|| it["when"].as_str().and_then(api::ha::parse_time)).unwrap_or(0.0);
                        let icon = id.as_ref().and_then(|i| c.entity(i)).map(|e| model::icon(&e)).unwrap_or("homectrl-binary-symbolic");
                        let r = simple_row(icon, &name, Some(&msg));
                        r.append(&gtk::Label::builder().label(crate::fmt::relative(when)).css_classes(["meta"]).valign(gtk::Align::Center).build());
                        if let Some(i) = id {
                            action::attach(&ctx, &r, &json!({}), Some(i), D::MoreInfo, D::None);
                        }
                        list.append(&r);
                    }
                }
                Err(e) => {
                    loaded.set(false);
                    list.append(&note(&e.message()));
                }
            }
        });
    });
    b.upcast()
}

fn todo(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let Some(id) = ent(cfg) else { return placeholder(ctx, cfg) };
    let mut cfg2 = cfg.clone();
    if cfg2["title"].is_null() {
        cfg2["title"] = json!(name_of(&json!({}), &id));
    }
    let b = titled(&cfg2);
    if cfg["hide_create"].as_bool() != Some(true) {
        let add_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let entry = gtk::Entry::builder().placeholder_text(t("Add item")).hexpand(true).build();
        let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(t("Add")).css_classes(["flat"]).build();
        add_row.append(&entry);
        add_row.append(&add);
        b.append(&add_row);
        let send = {
            let (ctx, id, entry) = (ctx.clone(), id.clone(), entry.clone());
            move || {
                let text = entry.text().trim().to_string();
                if text.is_empty() {
                    return;
                }
                entry.set_text("");
                let (w, id) = (ctx.win.clone(), id.clone());
                rt::spawn_local(async move {
                    let Some(c) = live::active() else { return };
                    if let Err(e) = c.service("todo", "add_item", Some(&id), json!({"item": text})).await {
                        w.toast(&e.message());
                    }
                });
            }
        };
        {
            let send = send.clone();
            entry.connect_activate(move |_| send());
        }
        add.connect_clicked(move |_| send());
    }
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.append(&list);
    let hide_done = cfg["hide_completed"].as_bool() == Some(true);
    let fill = {
        let (list, ctx, id) = (list.clone(), ctx.clone(), id.clone());
        Rc::new(move |items: &Value| {
            widgets::clear(&list);
            let all: Vec<Value> = items.as_array().cloned().unwrap_or_default();
            let (done, open): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|i| i["status"] == "completed");
            if open.is_empty() && (done.is_empty() || hide_done) {
                list.append(&note(t("Nothing to do.")));
            }
            let add = |it: &Value| {
                let cb = gtk::CheckButton::builder().active(it["status"] == "completed").build();
                let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                let summary = label(it["summary"].as_str().unwrap_or(""), &[]);
                summary.set_ellipsize(gtk::pango::EllipsizeMode::None);
                summary.set_wrap(true);
                text.append(&summary);
                if let Some(due) = it["due"].as_str() {
                    text.append(&label(due, &["meta"]));
                }
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                r.add_css_class("ha-todo-item");
                r.append(&cb);
                r.append(&text);
                if it["status"] == "completed" {
                    r.add_css_class("dim-label");
                }
                let (ctx, id, uid) = (ctx.clone(), id.clone(), it["uid"].as_str().or(it["summary"].as_str()).unwrap_or("").to_string());
                cb.connect_toggled(move |cb| {
                    let status = if cb.is_active() { "completed" } else { "needs_action" };
                    let (w, id, uid) = (ctx.win.clone(), id.clone(), uid.clone());
                    crate::app::haptic("button-pressed");
                    rt::spawn_local(async move {
                        let Some(c) = live::active() else { return };
                        if let Err(e) = c.service("todo", "update_item", Some(&id), json!({"item": uid, "status": status})).await {
                            w.toast(&e.message());
                        }
                    });
                });
                list.append(&r);
            };
            for it in &open {
                add(it);
            }
            if !hide_done && !done.is_empty() {
                list.append(&label(t("Completed"), &["ha-row-section"]));
                for it in &done {
                    add(it);
                }
            }
        })
    };
    // Followed live (todo/item/subscribe) while on screen.
    let sub: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let start = {
        let (sub, id, fill) = (sub.clone(), id.clone(), fill.clone());
        move || {
            if sub.get().is_some() {
                return;
            }
            let Some(c) = live::active().filter(|c| c.connected()) else { return };
            let fill = fill.clone();
            let s = c.subscribe(json!({"type": "todo/item/subscribe", "entity_id": id}), move |ev| fill(&ev["items"]));
            sub.set(s);
        }
    };
    {
        let start = start.clone();
        list.connect_map(move |_| start());
    }
    {
        let sub = sub.clone();
        list.connect_unmap(move |_| {
            if let (Some(s), Some(c)) = (sub.take(), live::active()) {
                c.unsubscribe(s);
            }
        });
    }
    let (sub2, l2) = (sub.clone(), list.clone());
    live::watch(&list, "", move |ch| {
        if let live::Change::Status = ch {
            sub2.set(None);
            if l2.is_mapped() {
                start();
            }
        }
    });
    b.upcast()
}

fn calendar(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let b = titled(cfg);
    let ids: Vec<String> = cfg["entities"].as_array().into_iter().flatten().filter_map(ent).collect();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.append(&list);
    let loaded = Rc::new(Cell::new(false));
    let (ctx2, list2) = (ctx.clone(), list.clone());
    list.connect_map(move |_| {
        if loaded.replace(true) {
            return;
        }
        let Some(c) = live::active() else {
            loaded.set(false);
            return;
        };
        let session = c.session();
        let now = api::now_secs();
        // From the start of today, a week.
        let start = now - now.rem_euclid(86400) - 86400;
        let end = now + 7 * 86400;
        let (ids, list, ctx) = (ids.clone(), list2.clone(), ctx2.clone());
        rt::spawn_local(async move {
            let ids2 = ids.clone();
            let r = rt::run(async move {
                let mut all = vec![];
                for id in &ids2 {
                    let path = format!("api/calendars/{id}?start={}&end={}", api::ha::enc(&api::ha::iso(start)), api::ha::enc(&api::ha::iso(end)));
                    let v = session.get_json(&path).await?;
                    for e in v.as_array().into_iter().flatten() {
                        all.push((id.clone(), e.clone()));
                    }
                }
                Ok::<_, api::ApiError>(all)
            })
            .await;
            widgets::clear(&list);
            match r {
                Ok(mut events) => {
                    let when = |e: &Value, k: &str| e[k]["dateTime"].as_str().and_then(api::ha::parse_time).or_else(|| e[k]["date"].as_str().and_then(|d| glib::DateTime::from_iso8601(&format!("{d}T00:00:00"), Some(&glib::TimeZone::local())).ok()).map(|d| d.to_unix() as f64));
                    events.retain(|(_, e)| when(e, "end").is_none_or(|t| t >= now as f64));
                    events.sort_by(|a, b| when(&a.1, "start").unwrap_or(0.0).total_cmp(&when(&b.1, "start").unwrap_or(0.0)));
                    if events.is_empty() {
                        list.append(&note(t("No events in the coming week.")));
                    }
                    let mut day = String::new();
                    for (cal, e) in events.iter().take(20) {
                        let s = when(e, "start").unwrap_or(0.0);
                        let d = crate::fmt::day(s);
                        if d != day {
                            day = d.clone();
                            list.append(&label(&d, &["ha-row-section"]));
                        }
                        let all_day = e["start"]["date"].is_string();
                        let time = if all_day { t("All day").to_string() } else { format!("{} – {}", crate::fmt::clock(s), when(e, "end").map(crate::fmt::clock).unwrap_or_default()) };
                        let mut sub = time;
                        if let Some(loc) = e["location"].as_str().filter(|l| !l.is_empty()) {
                            sub = format!("{sub} · {loc}");
                        }
                        let r = simple_row("x-office-calendar-symbolic", e["summary"].as_str().unwrap_or(""), Some(&sub));
                        action::attach(&ctx, &r, &json!({}), Some(cal.clone()), D::MoreInfo, D::None);
                        list.append(&r);
                    }
                }
                Err(e) => list.append(&note(&e.message())),
            }
        });
    });
    b.upcast()
}

// ---------------------------------------------------------------- layout cards

fn grid(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let cards: Vec<Value> = cfg["cards"].as_array().cloned().unwrap_or_default();
    let cols = cfg["columns"].as_u64().unwrap_or(3).clamp(1, 6) as i32;
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(t) = cfg["title"].as_str() {
        root.append(&label(t, &["card-title", "ha-stack-title"]));
    }
    // Home Assistant's grid card: equal columns; with `square` (its default) every cell is as tall
    // as it's wide, cards that have their own height (tiles) keeping it at the top of the cell.
    let square = cfg["square"].as_bool() != Some(false);
    let g = gtk::Grid::builder().column_homogeneous(true).column_spacing(8).row_spacing(8).build();
    for (i, c) in cards.iter().enumerate() {
        let w = card(ctx, c);
        // Cards that are a list keep their own height; the others (tiles, buttons) fill the cell.
        let own_height = matches!(c["type"].as_str(), Some("heading" | "entities" | "glance" | "markdown"));
        w.set_valign(if square && own_height { gtk::Align::Start } else { gtk::Align::Fill });
        g.attach(&Fit::new(&w, 0, square), i as i32 % cols, i as i32 / cols, 1, 1);
    }
    root.append(&g);
    root.upcast()
}

fn stack(ctx: &Rc<Ctx>, cfg: &Value, horizontal: bool) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(t) = cfg["title"].as_str() {
        root.append(&label(t, &["card-title", "ha-stack-title"]));
    }
    let inner = gtk::Box::new(if horizontal { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical }, 8);
    inner.set_homogeneous(horizontal);
    for c in cfg["cards"].as_array().into_iter().flatten() {
        let w = fit(&card(ctx, c));
        w.set_hexpand(true);
        inner.append(&w);
    }
    root.append(&inner);
    root.upcast()
}

fn conditional(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let conds = cfg["conditions"].clone();
    let inner = cfg["card"].clone();
    let shown = Rc::new(Cell::new(None::<bool>));
    let (ctx, h2) = (ctx.clone(), holder.clone());
    follow(&holder, cond::entities(&conds), move || {
        let ok = live::active().is_some_and(|c| cond::all(&c, &conds));
        if shown.replace(Some(ok)) == Some(ok) {
            return;
        }
        widgets::clear(&h2);
        h2.set_visible(ok);
        if ok {
            h2.append(&card(&ctx, &inner));
        }
    });
    holder.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(grid_size(&json!({"type": "tile"})), (6, Some(1)));
        assert_eq!(grid_size(&json!({"type": "entities"})), (12, None));
        // Smaller than a tile can be: its smallest size.
        assert_eq!(grid_size(&json!({"type": "tile", "grid_options": {"columns": 4}})), (6, Some(1)));
        assert_eq!(grid_size(&json!({"type": "tile", "vertical": true, "grid_options": {"columns": 4, "rows": 2}})), (4, Some(2)));
        assert_eq!(grid_size(&json!({"type": "tile", "grid_options": {"columns": "full"}})), (12, Some(1)));
        assert_eq!(grid_size(&json!({"type": "tile", "features": [{"type": "light-brightness"}]})), (6, Some(2)));
        assert_eq!(grid_size(&json!({"type": "tile", "features": [{"type": "toggle"}], "features_position": "inline"})), (12, Some(1)));
        assert_eq!(grid_size(&json!({"type": "button", "entity": "light.a"})), (6, Some(2)));
        assert_eq!(grid_size(&json!({"type": "thermostat"})), (12, Some(5)));
        assert_eq!(grid_size(&json!({"type": "area", "area": "x"})), (6, Some(3)));
        assert_eq!(grid_size(&json!({"type": "heading", "grid_options": {"columns": 6}})), (6, None));
    }

    #[test]
    fn placing() {
        // Two tiles a row, a two-row tile next to two one-row tiles, three vertical ones.
        assert_eq!(place(&[(12, 1), (6, 1), (6, 1), (6, 2), (6, 1), (6, 1), (4, 2), (4, 2), (4, 2)]), vec![(0, 0), (0, 1), (6, 1), (0, 2), (6, 2), (6, 3), (0, 4), (4, 4), (8, 4)]);
        // A wide card after a half one starts a new row; the next half one doesn't go back.
        assert_eq!(place(&[(6, 1), (12, 1), (6, 1)]), vec![(0, 0), (0, 1), (0, 2)]);
    }

    #[test]
    fn gauge_colours() {
        let sev = json!({"green": 0, "yellow": 50, "red": 80});
        assert_eq!(gauge_colour(10.0, &sev, &Value::Null), Some(rgb_of("hc-green")));
        assert_eq!(gauge_colour(90.0, &sev, &Value::Null), Some(rgb_of("hc-red")));
        let seg = json!([{"from": 0, "color": "blue"}, {"from": 20, "color": "#ff0000"}]);
        assert_eq!(gauge_colour(25.0, &Value::Null, &seg), Some(rgb_of("hc-red")));
    }

    #[test]
    fn entity_refs() {
        assert_eq!(ent(&json!("light.a")), Some("light.a".into()));
        assert_eq!(ent(&json!({"entity": "light.b", "name": "x"})), Some("light.b".into()));
        assert_eq!(ent(&json!({"type": "divider"})), None);
    }
}
