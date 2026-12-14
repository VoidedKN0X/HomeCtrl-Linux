// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's Overview (the "home" page since 2025.12), built the way its frontend builds it
//! (home-dashboard-strategy, home-overview-view-strategy, home-area-view-strategy): a welcome,
//! the favourites (the entities you use most), the summaries (lights, climate, security, media
//! players, maintenance, weather, energy), the floors with their areas and the other areas, a
//! subview per area, and the lists the summaries open.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::i18n::{f, p, t};
use crate::live::Conn;

/// One kind of entity a filter takes: a domain and (optionally) device classes; "none" is an
/// entity without a device class.
struct Kind(&'static str, &'static [&'static str]);

const LIGHT: &[Kind] = &[Kind("light", &[])];
const CLIMATE: &[Kind] = &[
    Kind("climate", &[]),
    Kind("humidifier", &[]),
    Kind("fan", &[]),
    Kind("water_heater", &[]),
    Kind("cover", &["awning", "blind", "curtain", "shade", "shutter", "window", "none"]),
    Kind("binary_sensor", &["window"]),
];
const SECURITY: &[Kind] = &[
    Kind("camera", &[]),
    Kind("alarm_control_panel", &[]),
    Kind("lock", &[]),
    Kind("cover", &["door", "garage", "gate", "window"]),
    Kind("binary_sensor", &["lock", "door", "window", "garage_door", "opening", "motion", "occupancy", "presence", "tamper", "smoke", "gas", "carbon_monoxide", "safety", "sound", "vibration"]),
];
const MEDIA: &[Kind] = &[Kind("media_player", &[])];
const MAINTENANCE: &[Kind] = &[Kind("sensor", &["battery"]), Kind("binary_sensor", &["battery", "problem"])];

/// Domains the other-devices list and the area views leave out.
const HIDDEN: &[&str] = &["automation", "configurator", "conversation", "device_tracker", "event", "geo_location", "image_processing", "notify", "persistent_notification", "script", "stt", "sun", "tag", "todo", "tts", "wake_word", "zone", "assist_satellite", "update", "person", "ai_task"];

struct Home<'a> {
    c: &'a Conn,
    /// Entities with a state that aren't hidden.
    ids: Vec<String>,
}

impl Home<'_> {
    fn primary(&self, id: &str) -> bool {
        self.c.registry.borrow().get(id).is_none_or(|r| !r.category)
    }

    fn is(&self, id: &str, kinds: &[Kind], primary: bool) -> bool {
        let dom = id.split('.').next().unwrap_or("");
        let dc = self.c.entity(id).map(|e| e.device_class().to_string()).unwrap_or_default();
        kinds.iter().any(|Kind(d, classes)| *d == dom && (classes.is_empty() || classes.iter().any(|c| if *c == "none" { dc.is_empty() } else { *c == dc })))
            && (!primary || self.primary(id))
    }

    fn find(&self, kinds: &[Kind], primary: bool) -> Vec<String> {
        self.ids.iter().filter(|i| self.is(i, kinds, primary)).cloned().collect()
    }

    fn in_area(&self, id: &str, area: &str) -> bool {
        self.c.area_of(id).as_deref() == Some(area)
    }

    fn state(&self, id: &str) -> String {
        self.c.entity(id).map(|e| e.state).unwrap_or_default()
    }
}

/// The tile Home Assistant puts in an area's view: with its most useful feature.
fn area_tile(c: &Conn, id: &str) -> Value {
    let dom = id.split('.').next().unwrap_or("");
    if dom == "camera" {
        return json!({"type": "picture-entity", "entity": id, "show_state": false, "show_name": false, "grid_options": {"columns": 6, "rows": 2}});
    }
    let e = c.entity(id);
    let sup = e.as_ref().map(|e| e.supported()).unwrap_or(0);
    let modes: Vec<String> = e.as_ref().map(|e| e.attr("supported_color_modes").as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let feature = match dom {
        "light" if modes.iter().any(|m| m != "onoff") => Some("light-brightness"),
        "cover" if sup & 3 != 0 => Some("cover-open-close"),
        "climate" if sup & 3 != 0 => Some("target-temperature"),
        "fan" if sup & 1 != 0 => Some("fan-speed"),
        "alarm_control_panel" => Some("alarm-modes"),
        "lock" => Some("lock-commands"),
        _ => None,
    };
    let mut card = json!({"type": "tile", "entity": id});
    if let Some(f) = feature {
        card["features"] = json!([{"type": f}]);
    }
    card
}

fn favourite_card(id: &str) -> Value {
    if id.starts_with("camera.") {
        json!({"type": "picture-entity", "entity": id, "show_name": false, "show_state": false, "grid_options": {"columns": 6, "rows": 2}})
    } else {
        json!({"type": "tile", "entity": id})
    }
}

fn floor_icon(level: Option<i64>) -> String {
    match level {
        Some(l @ 0..=3) => format!("mdi:home-floor-{l}"),
        Some(-1) => "mdi:home-floor-negative-1".into(),
        _ => "mdi:home".into(),
    }
}

fn heading(text: &str, icon: Option<&str>) -> Value {
    let mut h = json!({"type": "heading", "heading": text, "heading_style": "title"});
    if let Some(i) = icon {
        h["icon"] = json!(i);
    }
    h
}

/// Home Assistant's Overview dashboard: the overview view and its subviews.
pub fn generate(c: &Conn, strategy: &Value) -> Value {
    let ids: Vec<String> = {
        let ents = c.entities.borrow();
        let reg = c.registry.borrow();
        let mut v: Vec<String> = ents.keys().filter(|i| reg.get(*i).is_none_or(|r| !r.hidden)).cloned().collect();
        v.sort_by_key(|i| c.name(i).to_lowercase());
        v
    };
    let h = Home { c, ids };
    let mut areas = c.areas.borrow().clone();
    areas.sort_by_key(|a| a.order);
    let mut views = vec![overview(&h, strategy)];
    for a in &areas {
        views.push(area_view(&h, &a.id, &a.name));
    }
    views.push(list_view(&h, "media-players", t("Media players"), MEDIA, true));
    views.push(other_devices_view(&h));
    views.push(list_view(&h, "light", t("Lights"), LIGHT, true));
    views.push(list_view(&h, "climate", t("Climate"), CLIMATE, true));
    views.push(list_view(&h, "security", t("Security"), SECURITY, true));
    views.push(list_view(&h, "maintenance", t("Maintenance"), MAINTENANCE, false));
    views.push(updates_view(&h));
    json!({"views": views, "homectrl_home": true})
}

fn summary(kind: &str, path: &str) -> Value {
    json!({"type": "home-summary", "summary": kind, "tap_action": {"action": "navigate", "navigation_path": path}, "grid_options": {"columns": 6}})
}

fn overview(h: &Home, strategy: &Value) -> Value {
    let c = h.c;
    let mut sections: Vec<Value> = vec![];
    // Favourites: yours first, then the ones you use most (on a phone without a heading).
    let mut favs: Vec<String> = strategy["favorite_entities"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).filter(|i| c.entity(i).is_some()).collect();
    if strategy["hide_suggested_entities"].as_bool() != Some(true) {
        let limit = 8usize.max(favs.len());
        for i in strategy["homectrl_common"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
            if favs.len() >= limit {
                break;
            }
            let hidden = c.registry.borrow().get(i).is_some_and(|r| r.hidden);
            if c.entity(i).is_some() && !hidden && !favs.iter().any(|f| f == i) {
                favs.push(i.to_string());
            }
        }
    }
    if !favs.is_empty() {
        sections.push(json!({"type": "grid", "cards": favs.iter().map(|i| favourite_card(i)).collect::<Vec<_>>()}));
    }
    // Summaries.
    let mut cards = vec![heading(t("Summaries"), None)];
    if c.is_admin() {
        cards.push(json!({"type": "repairs", "hide_empty": true, "grid_options": {"columns": 6}}));
        cards.push(json!({"type": "updates", "hide_empty": true, "tap_action": {"action": "navigate", "navigation_path": "updates"}, "grid_options": {"columns": 6}}));
    }
    if !h.find(LIGHT, true).is_empty() {
        cards.push(summary("light", "light"));
    }
    if !h.find(&CLIMATE[..4], true).is_empty() {
        cards.push(summary("climate", "climate"));
    }
    if !h.find(SECURITY, true).is_empty() {
        cards.push(summary("security", "security"));
    }
    if !h.find(MEDIA, true).is_empty() {
        cards.push(summary("media_players", "media-players"));
    }
    if !maintenance_entities(h).is_empty() {
        cards.push(summary("maintenance", "maintenance"));
    }
    if let Some(w) = h.ids.iter().filter(|i| i.starts_with("weather.") && h.primary(i)).min() {
        cards.push(json!({"type": "tile", "entity": w, "name": t("Weather"), "state_content": ["temperature", "state"], "grid_options": {"columns": 6}}));
    }
    if strategy["homectrl_energy"].as_bool() == Some(true) {
        cards.push(json!({"type": "home-summary", "summary": "energy", "tap_action": {"action": "navigate", "navigation_path": "/energy"}, "grid_options": {"columns": 6}}));
    }
    if cards.len() > 1 {
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    // Floors and areas, in Home Assistant's order.
    let mut areas = c.areas.borrow().clone();
    areas.sort_by_key(|a| a.order);
    let floors = c.floors.borrow().clone();
    let floored: Vec<&crate::live::Floor> = floors.iter().filter(|fl| areas.iter().any(|a| a.floor_id.as_deref() == Some(fl.id.as_str()))).collect();
    let loose: Vec<&crate::live::Area> = areas.iter().filter(|a| a.floor_id.as_ref().is_none_or(|f| !floors.iter().any(|x| x.id == *f))).collect();
    let floor_count = floored.len() + usize::from(!loose.is_empty());
    let area_card = |a: &crate::live::Area| -> Value {
        let classes: Vec<&str> = if a.temperature.is_some() { vec!["temperature"] } else { vec![] };
        json!({"type": "area", "area": a.id, "display_type": "compact", "sensor_classes": classes, "vertical": true, "tap_action": {"action": "navigate", "navigation_path": format!("areas-{}", a.id)}, "grid_options": {"rows": 2, "columns": 4}})
    };
    for fl in &floored {
        let mut cards = vec![heading(if floor_count > 1 { &fl.name } else { t("Areas") }, Some(&fl.icon.clone().unwrap_or_else(|| floor_icon(fl.level))))];
        cards.extend(areas.iter().filter(|a| a.floor_id.as_deref() == Some(fl.id.as_str())).map(area_card));
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    let has_other = other_device_entities(h).iter().any(|(d, _)| !d.is_empty());
    if !loose.is_empty() || has_other {
        let mut cards: Vec<Value> = vec![];
        let title = match (floored.is_empty(), loose.is_empty()) {
            (true, true) => None,
            (true, false) => Some(t("Areas")),
            (false, true) => Some(t("Devices")),
            (false, false) => Some(t("Other areas")),
        };
        if let Some(tt) = title {
            cards.push(heading(tt, None));
        }
        cards.extend(loose.iter().map(|a| area_card(a)));
        if has_other {
            cards.push(json!({"type": "tile", "entity": "zone.home", "vertical": true, "name": t("Devices"), "icon": "mdi:devices", "hide_state": true, "tap_action": {"action": "navigate", "navigation_path": "other-devices"}, "grid_options": {"rows": 2, "columns": 4}}));
        }
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    let mut view = json!({"icon": "mdi:home", "path": "overview", "type": "sections", "max_columns": 3, "sections": sections});
    if strategy["hide_welcome_message"].as_bool() != Some(true) {
        let name = c.user.borrow()["name"].as_str().unwrap_or("").to_string();
        view["header"] = json!({"layout": "responsive", "card": {"type": "markdown", "text_only": true, "content": format!("## {}", f("Welcome {user}", &[("user", &name)]))}});
    }
    if sections.is_empty() {
        view = json!({"icon": "mdi:home", "path": "overview", "type": "panel", "cards": [{"type": "empty-state", "icon": "mdi:home-assistant", "title": t("Welcome home!"), "content": t("Add devices and areas in Home Assistant to fill your overview.")}]});
    }
    view
}

/// Battery and problem sensors that need attention (Home Assistant's Maintenance page).
fn maintenance_entities(h: &Home) -> Vec<String> {
    h.find(MAINTENANCE, false)
        .into_iter()
        .filter(|i| h.c.registry.borrow().get(i).is_none_or(|r| r.platform.as_deref() != Some("mobile_app")))
        .filter(|i| {
            let s = h.state(i);
            if i.starts_with("sensor.") { s.parse::<f64>().is_ok_and(|v| v <= 20.0) } else { s == "on" }
        })
        .collect()
}

/// Text for a summary card: "3 on", "15.6 – 21.0°", "2 unlocked", "1 playing", "1 low battery".
pub fn summary_state(c: &Conn, kind: &str) -> String {
    let ids: Vec<String> = c.entities.borrow().keys().cloned().collect();
    let h = Home { c, ids };
    match kind {
        "light" => {
            let on = h.find(LIGHT, true).iter().filter(|i| h.state(i) == "on").count() as i64;
            if on > 0 { p("{n} on", "{n} on", on, &[]) } else { t("All off").into() }
        }
        "climate" => {
            let vals: Vec<f64> = c.areas.borrow().iter().filter_map(|a| a.temperature.as_ref()).filter_map(|i| h.state(i).parse::<f64>().ok()).collect();
            if vals.is_empty() {
                return String::new();
            }
            let (lo, hi) = (vals.iter().cloned().fold(f64::MAX, f64::min), vals.iter().cloned().fold(f64::MIN, f64::max));
            let (a, b) = (crate::fmt::number(lo, 1), crate::fmt::number(hi, 1));
            if a == b { format!("{a}°") } else { format!("{a} - {b}°") }
        }
        "security" => {
            let all = h.find(SECURITY, true);
            let locks: Vec<&String> = all.iter().filter(|i| i.starts_with("lock.")).collect();
            let alarms: Vec<&String> = all.iter().filter(|i| i.starts_with("alarm_control_panel.")).collect();
            if locks.is_empty() && alarms.is_empty() {
                return String::new();
            }
            let unlocked = locks.iter().filter(|i| matches!(h.state(i).as_str(), "unlocked" | "jammed" | "open")).count() as i64;
            let disarmed = alarms.iter().filter(|i| h.state(i) == "disarmed").count() as i64;
            if unlocked > 0 {
                p("{n} unlocked", "{n} unlocked", unlocked, &[])
            } else if disarmed > 0 {
                p("{n} disarmed", "{n} disarmed", disarmed, &[])
            } else {
                t("All secure").into()
            }
        }
        "media_players" => {
            let n = h.find(MEDIA, true).iter().filter(|i| h.state(i) == "playing").count() as i64;
            if n > 0 { p("{n} playing", "{n} playing", n, &[]) } else { t("Nothing playing").into() }
        }
        "maintenance" => {
            let list = maintenance_entities(&h);
            let low = list.iter().filter(|i| i.starts_with("sensor.") || h.c.entity(i).is_some_and(|e| e.device_class() == "battery")).count() as i64;
            let problems = list.len() as i64 - low;
            let mut parts = vec![];
            if low > 0 {
                parts.push(p("{n} low battery", "{n} low batteries", low, &[]));
            }
            if problems > 0 {
                parts.push(p("{n} problem", "{n} problems", problems, &[]));
            }
            parts.join(", ")
        }
        "updates" => {
            let n = h.ids.iter().filter(|i| i.starts_with("update.") && h.state(i) == "on").count() as i64;
            if n > 0 { p("{n} update available", "{n} updates available", n, &[]) } else { String::new() }
        }
        _ => String::new(),
    }
}

/// Entities without an area, by device ("" for those without one), as the Devices page lists them.
fn other_device_entities(h: &Home) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for id in &h.ids {
        let dom = id.split('.').next().unwrap_or("");
        if HIDDEN.contains(&dom) || !h.primary(id) || h.c.area_of(id).is_some() || id.starts_with("sensor.") && h.c.entity(id).is_some_and(|e| e.device_class() == "battery") {
            continue;
        }
        let dev = h.c.device_of(id).map(|(d, _)| d).unwrap_or_default();
        match groups.iter_mut().find(|(d, _)| *d == dev) {
            Some((_, l)) => l.push(id.clone()),
            None => groups.push((dev, vec![id.clone()])),
        }
    }
    groups
}

fn device_name(c: &Conn, dev: &str) -> String {
    c.devices.borrow().get(dev).map(|(n, _)| n.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| t("Unnamed device").into())
}

fn other_devices_view(h: &Home) -> Value {
    let mut groups = other_device_entities(h);
    groups.retain(|(d, _)| !d.is_empty());
    groups.sort_by_key(|(d, _)| device_name(h.c, d).to_lowercase());
    let sections: Vec<Value> = groups
        .iter()
        .map(|(d, list)| {
            let mut cards = vec![json!({"type": "heading", "heading": device_name(h.c, d)})];
            cards.extend(list.iter().map(|i| area_tile(h.c, i)));
            json!({"type": "grid", "cards": cards})
        })
        .collect();
    json!({"title": t("Devices"), "path": "other-devices", "subview": true, "icon": "mdi:devices", "type": "sections", "max_columns": 3, "sections": sections})
}

/// A page with the entities of a summary, by area (Lights, Climate, Security, …).
fn list_view(h: &Home, path: &str, title: &str, kinds: &[Kind], primary: bool) -> Value {
    let list = if path == "maintenance" { h.find(kinds, primary) } else { h.find(kinds, primary) };
    let mut sections = vec![];
    let mut done: HashSet<String> = HashSet::new();
    for a in h.c.areas.borrow().iter() {
        let here: Vec<&String> = list.iter().filter(|i| h.in_area(i, &a.id)).collect();
        if here.is_empty() {
            continue;
        }
        let mut cards = vec![json!({"type": "heading", "heading": a.name, "icon": a.icon})];
        for i in here {
            done.insert(i.clone());
            cards.push(if path == "media-players" { json!({"type": "media-control", "entity": i}) } else { area_tile(h.c, i) });
        }
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    let rest: Vec<&String> = list.iter().filter(|i| !done.contains(*i)).collect();
    if !rest.is_empty() {
        let mut cards = vec![json!({"type": "heading", "heading": if sections.is_empty() { title } else { t("Unassigned") }})];
        cards.extend(rest.iter().map(|i| if path == "media-players" { json!({"type": "media-control", "entity": i}) } else { area_tile(h.c, i) }));
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    json!({"title": title, "path": path, "subview": true, "type": "sections", "max_columns": 3, "sections": sections})
}

fn updates_view(h: &Home) -> Value {
    let list: Vec<Value> = h.ids.iter().filter(|i| i.starts_with("update.") && h.state(i) == "on").map(|i| json!({"type": "tile", "entity": i})).collect();
    let mut cards = vec![json!({"type": "heading", "heading": t("Updates")})];
    cards.extend(list);
    json!({"title": t("Updates"), "path": "updates", "subview": true, "type": "sections", "sections": [{"type": "grid", "cards": cards}]})
}

/// An area's page: its temperature and humidity on top, then lights (with a switch for all of
/// them), climate, security, media players, scenes, the other devices, and automations.
fn area_view(h: &Home, area: &str, name: &str) -> Value {
    let c = h.c;
    let a = c.areas.borrow().iter().find(|x| x.id == area).cloned().unwrap_or_default();
    let mut badges = vec![];
    if let Some(tid) = &a.temperature {
        badges.push(json!({"type": "entity", "entity": tid, "color": "red"}));
    }
    if let Some(hid) = &a.humidity {
        badges.push(json!({"type": "entity", "entity": hid, "color": "indigo"}));
    }
    let here: Vec<String> = h.ids.iter().filter(|i| h.in_area(i, area)).cloned().collect();
    let pick = |kinds: &[Kind]| -> Vec<String> { here.iter().filter(|i| h.is(i, kinds, true)).cloned().collect() };
    let mut used: HashSet<String> = HashSet::new();
    let mut sections = vec![];
    let lights = pick(LIGHT);
    if !lights.is_empty() {
        let any_on = json!({"condition": "or", "conditions": lights.iter().map(|i| json!({"condition": "state", "entity": i, "state": "on"})).collect::<Vec<_>>()});
        let mut cards = vec![json!({"type": "heading", "heading": t("Lights"), "icon": "mdi:lamps", "tap_action": {"action": "navigate", "navigation_path": "light"}, "badges": [
            {"type": "button", "icon": "mdi:power", "text": t("Off"), "tap_action": {"action": "perform-action", "perform_action": "light.turn_on", "target": {"area_id": area}}, "visibility": [{"condition": "not", "conditions": [any_on.clone()]}]},
            {"type": "button", "icon": "mdi:power", "color": "orange", "text": t("On"), "tap_action": {"action": "perform-action", "perform_action": "light.turn_off", "target": {"area_id": area}}, "visibility": [any_on]}
        ]})];
        cards.extend(lights.iter().map(|i| area_tile(c, i)));
        used.extend(lights);
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    for (kinds, title, icon, path) in [(CLIMATE, t("Climate"), "mdi:home-thermometer", "climate"), (SECURITY, t("Security"), "mdi:security", "security"), (MEDIA, t("Media players"), "mdi:multimedia", "media-players")] {
        let list: Vec<String> = pick(kinds).into_iter().filter(|i| !used.contains(i)).collect();
        if list.is_empty() {
            continue;
        }
        let mut cards = vec![json!({"type": "heading", "heading": title, "icon": icon, "tap_action": {"action": "navigate", "navigation_path": path}})];
        cards.extend(list.iter().map(|i| area_tile(c, i)));
        used.extend(list);
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    let scenes: Vec<String> = here.iter().filter(|i| i.starts_with("scene.") && h.primary(i)).cloned().collect();
    if !scenes.is_empty() {
        let mut cards = vec![json!({"type": "heading", "heading": t("Scenes"), "icon": "mdi:palette"})];
        cards.extend(scenes.iter().map(|i| area_tile(c, i)));
        used.extend(scenes);
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    // The other devices, each with its battery level as a badge.
    let mut devices: Vec<(String, Vec<String>, Option<String>)> = vec![];
    for id in &here {
        let dom = id.split('.').next().unwrap_or("");
        if used.contains(id) || HIDDEN.contains(&dom) || dom == "scene" {
            continue;
        }
        let dev = c.device_of(id).map(|(d, _)| d).unwrap_or_default();
        let battery = id.starts_with("sensor.") && c.entity(id).is_some_and(|e| e.device_class() == "battery");
        let slot = match devices.iter().position(|(d, _, _)| *d == dev) {
            Some(i) => i,
            None => {
                devices.push((dev.clone(), vec![], None));
                devices.len() - 1
            }
        };
        if battery {
            devices[slot].2.get_or_insert(id.clone());
        } else if h.primary(id) {
            devices[slot].1.push(id.clone());
        }
    }
    let mut dev_sections = vec![];
    for (dev, list, battery) in devices.into_iter().filter(|(_, l, _)| !l.is_empty()) {
        let title = if dev.is_empty() { t("Others").to_string() } else { device_name(c, &dev) };
        let mut head = json!({"type": "heading", "heading": title});
        if let Some(b) = battery {
            head["badges"] = json!([{"type": "entity", "entity": b, "tap_action": {"action": "more-info"}}]);
        }
        let mut cards = vec![head];
        cards.extend(list.iter().map(|i| {
            let mut t = area_tile(c, i);
            t["name"] = json!({"type": "entity"});
            t
        }));
        dev_sections.push(json!({"type": "grid", "cards": cards}));
    }
    if !dev_sections.is_empty() {
        sections.extend(dev_sections);
    }
    let autos: Vec<String> = here.iter().filter(|i| i.starts_with("automation.")).cloned().collect();
    if !autos.is_empty() {
        let mut cards = vec![json!({"type": "heading", "heading": t("Automations"), "icon": "mdi:robot"})];
        cards.extend(autos.iter().map(|i| area_tile(c, i)));
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    if sections.is_empty() {
        return json!({"title": name, "path": format!("areas-{area}"), "subview": true, "type": "panel", "cards": [{"type": "empty-state", "icon": a.icon.clone().unwrap_or_else(|| "mdi:texture-box".into()), "title": t("This is a blank canvas"), "content": t("Add your smart lights, switches, or sensors to this area to get started.")}]});
    }
    json!({"title": name, "path": format!("areas-{area}"), "subview": true, "type": "sections", "max_columns": 3, "badges": badges, "sections": sections})
}
