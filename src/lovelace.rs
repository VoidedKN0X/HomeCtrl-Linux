// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's dashboards (Lovelace), fetched over the WebSocket API: the list
//! (lovelace/dashboards/list, the default one first, as in the app's sidebar), each dashboard's
//! configuration (lovelace/config; storage and YAML mode alike), and whether custom cards are
//! installed (lovelace/resources). The last answers are kept on disk per server, so Home shows at
//! once, also offline. A dashboard without a configuration (Home Assistant's generated default)
//! is built here from the areas, devices and entities, the way Home Assistant builds it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::ApiError;
use crate::data::prefs;
use crate::i18n::t;
use crate::live::Conn;
use crate::model;

/// The dashboard key of HomeCtrl's own layout ("All entities").
pub const OWN: &str = "#entities";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dash {
    /// Its url_path; "" for the default dashboard.
    pub key: String,
    pub title: String,
    /// "mdi:view-dashboard"
    pub icon: String,
    pub show_in_sidebar: bool,
    /// "storage" or "yaml"
    pub mode: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    dashboards: Vec<Dash>,
    /// Configuration by dashboard key.
    configs: HashMap<String, Value>,
    /// Custom resources (JavaScript modules) installed: custom cards may exist.
    resources: usize,
}

thread_local! {
    static STORES: RefCell<HashMap<String, Store>> = RefCell::new(HashMap::new());
}

fn path(server: &str) -> PathBuf {
    prefs::dir().join("dashboards").join(format!("{}.json", server.replace(['/', '.'], "_")))
}

fn with_store<T>(server: &str, f: impl FnOnce(&mut Store) -> T) -> T {
    STORES.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.entry(server.to_string()).or_insert_with(|| std::fs::read(path(server)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
        f(st)
    })
}

fn save(server: &str) {
    let bytes = with_store(server, |s| serde_json::to_vec(s).unwrap_or_default());
    prefs::write_private(&path(server), &bytes);
}

/// Forgets what was kept for a removed server.
pub fn forget(server: &str) {
    STORES.with(|s| s.borrow_mut().remove(server));
    let _ = std::fs::remove_file(path(server));
}

/// The dashboards last seen on `server` (the default one first).
pub fn dashboards(server: &str) -> Vec<Dash> {
    let list = with_store(server, |s| s.dashboards.clone());
    if list.is_empty() { vec![default_dash(None)] } else { list }
}

/// The configuration last seen of dashboard `key`.
pub fn config(server: &str, key: &str) -> Option<Value> {
    with_store(server, |s| s.configs.get(key).cloned())
}

pub fn has_custom_resources(server: &str) -> bool {
    with_store(server, |s| s.resources > 0)
}

fn default_dash(title: Option<&str>) -> Dash {
    Dash { key: String::new(), title: title.filter(|t| !t.is_empty()).unwrap_or(t("Overview")).to_string(), icon: "mdi:view-dashboard".into(), show_in_sidebar: true, mode: "storage".into() }
}

/// Fetches the list of dashboards (and the default panel, and the resources).
pub async fn refresh_list(c: &Conn) -> Result<Vec<Dash>, ApiError> {
    let v = c.call(json!({"type": "lovelace/dashboards/list"})).await?;
    let admin = c.is_admin();
    let items: Vec<&Value> = v.as_array().into_iter().flatten().collect();
    // Since 2026.1 the default dashboard may be an entry with url_path "lovelace".
    let default_title = items.iter().find(|d| d["url_path"] == "lovelace").and_then(|d| d["title"].as_str());
    let mut others: Vec<Dash> = items
        .iter()
        .filter(|d| d["url_path"] != "lovelace")
        .filter(|d| admin || !d["require_admin"].as_bool().unwrap_or(false))
        .filter_map(|d| {
            let key = d["url_path"].as_str()?.to_string();
            Some(Dash { title: d["title"].as_str().unwrap_or(&key).to_string(), key, icon: d["icon"].as_str().unwrap_or("mdi:view-dashboard").to_string(), show_in_sidebar: d["show_in_sidebar"].as_bool().unwrap_or(true), mode: d["mode"].as_str().unwrap_or("storage").to_string() })
        })
        .collect();
    others.sort_by_key(|d| d.title.to_lowercase());
    // The dashboard Home Assistant opens first (per user, else for everyone).
    let mut panel = None;
    for kind in ["frontend/get_user_data", "frontend/get_system_data"] {
        if let Ok(r) = c.call(json!({"type": kind, "key": "core"})).await {
            if let Some(p) = r["value"]["default_panel"].as_str() {
                panel = Some(p.to_string());
                break;
            }
        }
    }
    let mut list = vec![default_dash(default_title)];
    if let Some(p) = panel.filter(|p| p != "lovelace") {
        if let Some(i) = others.iter().position(|d| d.key == p) {
            let d = others.remove(i);
            list.insert(0, d);
        }
    }
    list.extend(others);
    let resources = c.call(json!({"type": "lovelace/resources"})).await.ok().and_then(|r| r.as_array().map(|a| a.len())).unwrap_or(0);
    with_store(&c.server_id, |s| {
        s.dashboards = list.clone();
        s.resources = resources;
    });
    save(&c.server_id);
    Ok(list)
}

/// Fetches dashboard `key`'s configuration. A dashboard Home Assistant generates gets
/// `{"strategy": {"type": "original-states"}}`.
pub async fn fetch_config(c: &Conn, key: &str) -> Result<Value, ApiError> {
    let mut msg = json!({"type": "lovelace/config", "force": false});
    if !key.is_empty() {
        msg["url_path"] = json!(key);
    }
    let cfg = match c.call(msg).await {
        Ok(v) => v,
        Err(ApiError::Ha(code, _)) if code == "config_not_found" => json!({"strategy": {"type": "original-states"}}),
        Err(e) => return Err(e),
    };
    with_store(&c.server_id, |s| {
        s.configs.insert(key.to_string(), cfg.clone());
    });
    save(&c.server_id);
    Ok(cfg)
}

/// The strategy a configuration asks for ("original-states", "map", "iframe", …), if any.
pub fn strategy(cfg: &Value) -> Option<&str> {
    cfg["strategy"]["type"].as_str()
}

/// Domains Home Assistant's generated dashboard leaves out.
const HIDDEN_DOMAINS: &[&str] = &[
    "ai_task", "automation", "configurator", "conversation", "device_tracker", "event", "geo_location", "image_processing", "notify", "persistent_notification", "script", "stt", "sun", "tag", "todo", "tts", "wake_word", "zone", "assist_satellite", "update",
];

/// The card for one entity on the generated dashboard.
fn auto_card(id: &str) -> Value {
    match id.split('.').next().unwrap_or("") {
        "camera" => json!({"type": "picture-entity", "entity": id}),
        "weather" => json!({"type": "weather-forecast", "entity": id, "show_forecast": true}),
        "media_player" => json!({"type": "media-control", "entity": id}),
        _ => json!({"type": "tile", "entity": id}),
    }
}

/// Entities a generated dashboard shows: visible ones of the domains it shows, with a state.
pub fn shown_entities(c: &Conn, all_domains: bool) -> Vec<String> {
    let ents = c.entities.borrow();
    let mut ids: Vec<String> = ents
        .keys()
        .filter(|id| {
            let d = id.split('.').next().unwrap_or("");
            c.visible(id) && if all_domains { model::DOMAINS.contains(&d) } else { !HIDDEN_DOMAINS.contains(&d) && d != "person" }
        })
        .cloned()
        .collect();
    drop(ents);
    let names: HashMap<String, String> = ids.iter().map(|i| (i.clone(), c.name(i).to_lowercase())).collect();
    ids.sort_by(|a, b| names[a].cmp(&names[b]));
    ids
}

/// Groups entities the way Home Assistant's generated dashboard does: by area (in the areas'
/// order), inside an area by device; what has no area by kind. Returns (area id or "", title,
/// [(device name or "", entities)]).
pub fn grouped(c: &Conn, ids: &[String]) -> Vec<(String, String, Vec<(String, Vec<String>)>)> {
    let mut out = vec![];
    let areas = c.areas.borrow().clone();
    let by_device = |list: Vec<String>| -> Vec<(String, Vec<String>)> {
        let mut groups: Vec<(String, Vec<String>)> = vec![(String::new(), vec![])];
        let mut keys: Vec<String> = vec![String::new()];
        for id in list {
            let dev = c.device_of(&id).map(|(d, n)| (d, if n.is_empty() { c.name(&id) } else { n }));
            match dev {
                Some((d, n)) => match keys.iter().position(|k| *k == d) {
                    Some(i) => groups[i].1.push(id),
                    None => {
                        keys.push(d);
                        groups.push((n, vec![id]));
                    }
                },
                None => groups[0].1.push(id),
            }
        }
        // A device with one entity named like the device needs no heading of its own: joined to the area's.
        let (mut plain, rest): (Vec<_>, Vec<_>) = groups.into_iter().partition(|(n, l)| n.is_empty() || l.len() == 1);
        let mut lone: Vec<String> = plain.iter_mut().flat_map(|(_, l)| std::mem::take(l)).collect();
        lone.sort_by_key(|i| c.name(i).to_lowercase());
        let mut rest = rest;
        rest.sort_by_key(|(n, _)| n.to_lowercase());
        let mut v = vec![];
        if !lone.is_empty() {
            v.push((String::new(), lone));
        }
        v.extend(rest);
        v
    };
    for a in &areas {
        let list: Vec<String> = ids.iter().filter(|i| c.area_of(i).as_deref() == Some(a.id.as_str())).cloned().collect();
        if !list.is_empty() {
            out.push((a.id.clone(), a.name.clone(), by_device(list)));
        }
    }
    let rest: Vec<String> = ids.iter().filter(|i| c.area_of(i).is_none_or(|a| !areas.iter().any(|x| x.id == a))).cloned().collect();
    let mut by_domain: Vec<(&str, Vec<String>)> = vec![];
    for d in model::DOMAINS.iter().copied().chain(std::iter::once("")) {
        let list: Vec<String> = rest.iter().filter(|i| if d.is_empty() { !model::DOMAINS.contains(&i.split('.').next().unwrap_or("")) } else { i.split('.').next() == Some(d) }).cloned().collect();
        if !list.is_empty() {
            by_domain.push((d, list));
        }
    }
    for (d, list) in by_domain {
        let title = if d.is_empty() { t("Other").to_string() } else { model::domain_name(d).to_string() };
        out.push((String::new(), title, vec![(String::new(), list)]));
    }
    out
}

/// The dashboard Home Assistant generates when none was made: one sections view with a section
/// per area (devices as sub-headings) and per kind for the rest, people as badges.
pub fn generated(c: &Conn) -> Value {
    let ids = shown_entities(c, false);
    let mut sections = vec![];
    for (area, title, groups) in grouped(c, &ids) {
        let icon = c.areas.borrow().iter().find(|a| a.id == area).and_then(|a| a.icon.clone());
        let mut cards = vec![json!({"type": "heading", "heading": title, "icon": icon, "heading_style": "title"})];
        for (dev, list) in groups {
            if !dev.is_empty() {
                cards.push(json!({"type": "heading", "heading": dev, "heading_style": "subtitle"}));
            }
            cards.extend(list.iter().map(|i| auto_card(i)));
        }
        sections.push(json!({"type": "grid", "cards": cards}));
    }
    let people: Vec<Value> = c.entities.borrow().keys().filter(|i| i.starts_with("person.") && c.visible(i)).map(|i| json!({"type": "entity", "entity": i, "show_name": true})).collect();
    let title = c.location_name();
    json!({"views": [{"title": if title.is_empty() { t("Home").to_string() } else { title }, "path": "home", "type": "sections", "badges": people, "sections": sections, "homectrl_generated": true}]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strategy_of() {
        assert_eq!(strategy(&json!({"strategy": {"type": "map"}})), Some("map"));
        assert_eq!(strategy(&json!({"views": []})), None);
    }
}
