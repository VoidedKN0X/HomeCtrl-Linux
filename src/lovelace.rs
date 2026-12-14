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

/// A page of Home Assistant's sidebar (get_panels), as the app's navigation drawer lists them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Panel {
    /// "lovelace", "home", "energy", "my-dashboard", …
    pub url_path: String,
    /// "lovelace", "home", "logbook", "custom", "iframe", …
    pub component: String,
    /// Its title as Home Assistant has it (a translation key like "logbook" for built-in panels).
    pub title: String,
    pub icon: String,
    pub show_in_sidebar: bool,
    pub default_visible: bool,
    /// A dashboard's mode ("storage" or "yaml"); for "lovelace", whether the old Overview exists.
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
    panels: Vec<Panel>,
    /// The sidebar's order and hidden pages (frontend user data "sidebar").
    order: Vec<String>,
    hidden: Vec<String>,
    /// The page Home Assistant opens first.
    default_panel: String,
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

/// The dashboards last seen on `server`, in the sidebar's order (the default one first).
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

/// The dashboard key of the default page: "home" (Home Assistant's Overview since 2025.12), ""
/// (the old Overview dashboard) or another dashboard's url_path.
pub fn default_key(server: &str) -> String {
    let (panel, panels) = with_store(server, |s| (s.default_panel.clone(), s.panels.clone()));
    key_of_panel(&panel, &panels)
}

fn key_of_panel(panel: &str, panels: &[Panel]) -> String {
    let legacy = panels.iter().any(|p| p.url_path == "lovelace" && !p.mode.is_empty());
    let has_home = panels.iter().any(|p| p.url_path == "home");
    match panel {
        "lovelace" if legacy || !has_home => String::new(),
        "lovelace" | "" => if has_home { "home".into() } else { String::new() },
        p if panels.iter().any(|x| x.url_path == p && x.component == "lovelace") => p.into(),
        _ => if has_home { "home".into() } else { String::new() },
    }
}

/// The page a dashboard key is (the inverse of key_of_panel).
pub fn panel_of_key(key: &str) -> &str {
    if key.is_empty() { "lovelace" } else { key }
}

fn default_dash(title: Option<&str>) -> Dash {
    Dash { key: String::new(), title: title.filter(|t| !t.is_empty()).unwrap_or(t("Overview")).to_string(), icon: "mdi:view-dashboard".into(), show_in_sidebar: true, mode: "storage".into() }
}

/// A built-in page's title in the app's language (Home Assistant's "panel.<title>").
pub fn panel_title(p: &Panel) -> String {
    match p.title.as_str() {
        "home" => t("Overview").into(),
        "energy" => t("Energy").into(),
        "map" => t("Map").into(),
        "logbook" => t("Activity").into(),
        "history" => t("History").into(),
        "media_browser" => t("Media").into(),
        "todo" => t("To-do lists").into(),
        "calendar" => t("Calendar").into(),
        "config" => t("Settings").into(),
        "light" => t("Lights").into(),
        "climate" => t("Climate").into(),
        "security" => t("Security").into(),
        "maintenance" => t("Maintenance").into(),
        "" if p.url_path == "lovelace" => t("Overview").into(),
        "" => p.url_path.clone(),
        other => other.into(),
    }
}

/// The sidebar as Home Assistant's app shows it (computePanels): the default page first, then the
/// dashboards by title, then Energy, Map, Activity and History, then the rest by title; the order
/// and hidden pages you set in Home Assistant win.
pub fn sidebar(server: &str) -> Vec<Panel> {
    let (panels, order, hidden, default) = with_store(server, |s| (s.panels.clone(), s.order.clone(), s.hidden.clone(), s.default_panel.clone()));
    sort_sidebar(panels, &order, &hidden, &default)
}

fn sort_sidebar(panels: Vec<Panel>, order: &[String], hidden: &[String], default: &str) -> Vec<Panel> {
    let default_path = panel_of_key(&key_of_panel(default, &panels)).to_string();
    let mut list: Vec<Panel> = panels
        .into_iter()
        .filter(|p| !matches!(p.url_path.as_str(), "profile" | "config" | "notfound"))
        .filter(|p| {
            p.url_path == default_path
                || !((p.title.is_empty() && p.url_path != "lovelace" && p.url_path != "home") || (p.url_path == "lovelace" && p.mode.is_empty()) || !p.show_in_sidebar || hidden.contains(&p.url_path) || (!p.default_visible && !order.contains(&p.url_path)))
        })
        .collect();
    let builtin = |u: &str| match u {
        "energy" => Some(1),
        "map" => Some(2),
        "logbook" => Some(3),
        "history" => Some(4),
        _ => None,
    };
    let rank = |p: &Panel| order.iter().position(|o| *o == p.url_path);
    let titles: HashMap<String, String> = list.iter().map(|p| (p.url_path.clone(), panel_title(p).to_lowercase())).collect();
    list.sort_by(|a, b| {
        use std::cmp::Ordering;
        // Pages in the saved order first, in that order.
        match (rank(a), rank(b)) {
            (Some(x), Some(y)) if x != y => return x.cmp(&y),
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            _ => {}
        }
        if a.url_path == default_path {
            return Ordering::Less;
        }
        if b.url_path == default_path {
            return Ordering::Greater;
        }
        let (al, bl) = (a.component == "lovelace", b.component == "lovelace");
        match (al, bl) {
            (true, true) => return titles[&a.url_path].cmp(&titles[&b.url_path]),
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        match (builtin(&a.url_path), builtin(&b.url_path)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            _ => titles[&a.url_path].cmp(&titles[&b.url_path]),
        }
    });
    list
}

/// Fetches the pages (get_panels), the dashboards, the sidebar's order and the default page.
pub async fn refresh_list(c: &Conn) -> Result<Vec<Dash>, ApiError> {
    let pv = c.call(json!({"type": "get_panels"})).await?;
    let mut panels: Vec<Panel> = pv
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, p)| Panel {
            url_path: p["url_path"].as_str().unwrap_or(k).to_string(),
            component: p["component_name"].as_str().unwrap_or("").to_string(),
            title: p["title"].as_str().unwrap_or("").to_string(),
            icon: p["icon"].as_str().unwrap_or("").to_string(),
            show_in_sidebar: p["show_in_sidebar"].as_bool().unwrap_or(true),
            default_visible: p["default_visible"].as_bool().unwrap_or(true),
            mode: p["config"]["mode"].as_str().unwrap_or("").to_string(),
        })
        .collect();
    panels.sort_by(|a, b| a.url_path.cmp(&b.url_path));
    // Dashboards' titles and icons as set (get_panels has them too), and require_admin.
    let list = c.call(json!({"type": "lovelace/dashboards/list"})).await.unwrap_or(Value::Null);
    let items: Vec<&Value> = list.as_array().into_iter().flatten().collect();
    let default_title = items.iter().find(|d| d["url_path"] == "lovelace").and_then(|d| d["title"].as_str());
    // The page Home Assistant opens first (per user, else for everyone), and the sidebar's order.
    let mut default_panel = String::new();
    for kind in ["frontend/get_user_data", "frontend/get_system_data"] {
        if let Ok(r) = c.call(json!({"type": kind, "key": "core"})).await {
            if let Some(p) = r["value"]["default_panel"].as_str().filter(|p| !p.is_empty()) {
                default_panel = p.to_string();
                break;
            }
        }
    }
    let side = c.call(json!({"type": "frontend/get_user_data", "key": "sidebar"})).await.unwrap_or(Value::Null);
    let strs = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect() };
    let order = strs(&side["value"]["panelOrder"]);
    let hidden = strs(&side["value"]["hiddenPanels"]);
    // The dashboards, in the sidebar's order (hidden ones last: they can still be opened).
    let shown = sort_sidebar(panels.clone(), &order, &hidden, &default_panel);
    // Every dashboard can be opened (a link, a navigation), also those the sidebar leaves out
    // (Home Assistant's Overview while another dashboard is the default).
    let all = panels.clone();
    let mut dashes: Vec<Dash> = vec![];
    let mut seen = std::collections::HashSet::new();
    for (p, visible) in shown.iter().map(|p| (p, true)).chain(all.iter().map(|p| (p, false))) {
        if !(p.component == "lovelace" || p.url_path == "home") || !seen.insert(p.url_path.clone()) {
            continue;
        }
        if p.url_path == "lovelace" {
            if p.mode.is_empty() {
                continue;
            }
            let mut d = default_dash(default_title);
            d.show_in_sidebar = visible;
            dashes.push(d);
            continue;
        }
        let item = items.iter().find(|d| d["url_path"].as_str() == Some(p.url_path.as_str()));
        let key = p.url_path.clone();
        let title = if p.url_path == "home" { panel_title(p) } else { item.and_then(|d| d["title"].as_str()).map(str::to_owned).unwrap_or_else(|| panel_title(p)) };
        let icon = item.and_then(|d| d["icon"].as_str()).map(str::to_owned).unwrap_or_else(|| if p.icon.is_empty() { "mdi:view-dashboard".into() } else { p.icon.clone() });
        let mode = if p.url_path == "home" { "home".to_string() } else { p.mode.clone() };
        dashes.push(Dash { key, title, icon, show_in_sidebar: visible, mode });
    }
    if dashes.is_empty() {
        dashes.push(default_dash(default_title));
    }
    let resources = c.call(json!({"type": "lovelace/resources"})).await.ok().and_then(|r| r.as_array().map(|a| a.len())).unwrap_or(0);
    with_store(&c.server_id, |s| {
        s.dashboards = dashes.clone();
        s.resources = resources;
        s.panels = panels;
        s.order = order;
        s.hidden = hidden;
        s.default_panel = default_panel;
    });
    save(&c.server_id);
    Ok(dashes)
}

/// Fetches dashboard `key`'s configuration. A dashboard Home Assistant generates gets
/// `{"strategy": {"type": "original-states"}}`.
pub async fn fetch_config(c: &Conn, key: &str) -> Result<Value, ApiError> {
    if key == "home" {
        // Home Assistant's Overview: generated, with the settings made in its editor.
        let mut strategy = c.call(json!({"type": "frontend/get_system_data", "key": "home"})).await.ok().map(|r| r["value"].clone()).filter(|v| v.is_object()).unwrap_or_else(|| json!({}));
        strategy["type"] = json!("home");
        // The entities you use most (Home Assistant's usage prediction), for the favourites.
        if let Ok(r) = c.call(json!({"type": "usage_prediction/common_control"})).await {
            strategy["homectrl_common"] = r["entities"].clone();
        }
        if let Ok(r) = c.call(json!({"type": "energy/get_prefs"})).await {
            let grid = r["energy_sources"].as_array().into_iter().flatten().any(|s| s["type"] == "grid" && (s["stat_energy_from"].is_string() || s["flow_from"].as_array().is_some_and(|f| !f.is_empty())));
            strategy["homectrl_energy"] = json!(grid);
        }
        let cfg = json!({"strategy": strategy});
        with_store(&c.server_id, |s| {
            s.configs.insert(key.to_string(), cfg.clone());
        });
        save(&c.server_id);
        return Ok(cfg);
    }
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
