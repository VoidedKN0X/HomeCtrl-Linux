// SPDX-License-Identifier: GPL-3.0-only
//! How Home Assistant's dashboards look in HomeCtrl: Material Design Icons ("mdi:sofa") as the
//! nearest icon the phone has, and Home Assistant's state colours (an amber light, a red unlocked
//! lock, a deep orange heating thermostat) as CSS classes (`hc-amber` …, see style.css).

use crate::live::{Conn, Entity};
use crate::model;

/// Home Assistant's named colours that have a CSS class.
pub const COLOURS: &[&str] = &[
    "red", "pink", "purple", "deep-purple", "indigo", "blue", "light-blue", "cyan", "teal", "green", "light-green", "lime", "yellow", "amber", "orange", "deep-orange", "brown", "grey", "blue-grey", "black", "white",
];

/// The CSS class for a colour from a card's configuration: a named colour, "primary"/"accent", or
/// a hex colour (the nearest named one). None for "state", "none" or nothing.
pub fn named(c: &str) -> Option<&'static str> {
    let c = c.trim().to_lowercase();
    match c.as_str() {
        "" | "state" | "none" | "disabled" => None,
        "primary" | "accent" => Some("hc-accent"),
        "light-grey" | "dark-grey" => Some("hc-grey"),
        _ if c.starts_with('#') => hex(&c).map(|(r, g, b)| nearest(r, g, b)),
        _ if c.starts_with("rgb") => {
            let n: Vec<f64> = c.trim_start_matches(|ch: char| !ch.is_ascii_digit()).trim_end_matches(')').split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() >= 3).then(|| nearest(n[0], n[1], n[2]))
        }
        other => COLOURS.iter().position(|x| *x == other).map(|i| CLASSES[i]),
    }
}

const CLASSES: &[&str] = &[
    "hc-red", "hc-pink", "hc-purple", "hc-deep-purple", "hc-indigo", "hc-blue", "hc-light-blue", "hc-cyan", "hc-teal", "hc-green", "hc-light-green", "hc-lime", "hc-yellow", "hc-amber", "hc-orange", "hc-deep-orange", "hc-brown", "hc-grey", "hc-blue-grey", "hc-black", "hc-white",
];

/// Every colour class, for removing the old one.
pub fn all_classes() -> impl Iterator<Item = &'static str> {
    CLASSES.iter().copied().chain(std::iter::once("hc-accent"))
}

fn hex(s: &str) -> Option<(f64, f64, f64)> {
    let h = s.trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.chars().take(6).collect() };
    if h.len() != 6 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some((p(0)?, p(2)?, p(4)?))
}

/// The named colour nearest to an RGB colour (by hue; pale colours are amber, like a white light).
pub fn nearest(r: f64, g: f64, b: f64) -> &'static str {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if max < 0.08 {
        return "hc-black";
    }
    if d / max.max(1e-6) < 0.18 {
        return "hc-amber";
    }
    let h = if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let h = if h < 0.0 { h + 360.0 } else { h };
    match h as u32 {
        0..=14 | 346..=360 => "hc-red",
        15..=24 => "hc-deep-orange",
        25..=39 => "hc-orange",
        40..=49 => "hc-amber",
        50..=64 => "hc-yellow",
        65..=79 => "hc-lime",
        80..=99 => "hc-light-green",
        100..=149 => "hc-green",
        150..=174 => "hc-teal",
        175..=189 => "hc-cyan",
        190..=204 => "hc-light-blue",
        205..=234 => "hc-blue",
        235..=254 => "hc-indigo",
        255..=274 => "hc-deep-purple",
        275..=299 => "hc-purple",
        _ => "hc-pink",
    }
}

/// Home Assistant's colour for an entity's state (an icon, a tile), None when it's "off".
pub fn state_colour(e: &Entity) -> Option<&'static str> {
    let s = e.state.as_str();
    if e.unavailable() {
        return None;
    }
    Some(match e.domain() {
        "light" if s == "on" => {
            if let Some(rgb) = e.attr("rgb_color").as_array().filter(|a| a.len() == 3) {
                let v: Vec<f64> = rgb.iter().filter_map(|x| x.as_f64()).collect();
                if v.len() == 3 {
                    return Some(nearest(v[0], v[1], v[2]));
                }
            }
            "hc-amber"
        }
        "switch" | "input_boolean" | "automation" | "script" | "sun" | "timer" if model::is_on(e) => "hc-amber",
        "fan" if s == "on" => "hc-cyan",
        "siren" if s == "on" => "hc-red",
        "humidifier" if s == "on" => "hc-blue",
        "cover" if model::is_on(e) => "hc-purple",
        "valve" if model::is_on(e) => "hc-blue",
        "climate" => match s {
            "heat" => "hc-deep-orange",
            "cool" => "hc-blue",
            "heat_cool" => "hc-amber",
            "auto" => "hc-green",
            "dry" => "hc-orange",
            "fan_only" => "hc-cyan",
            _ => return None,
        },
        "water_heater" if s != "off" => "hc-orange",
        "lock" => match s {
            "locked" => "hc-green",
            "unlocked" | "open" | "jammed" => "hc-red",
            "locking" | "unlocking" | "opening" => "hc-orange",
            _ => return None,
        },
        "alarm_control_panel" => match s {
            "disarmed" => return None,
            "triggered" => "hc-red",
            "arming" | "disarming" | "pending" => "hc-orange",
            _ => "hc-green",
        },
        "media_player" if model::is_on(e) => "hc-light-blue",
        "person" | "device_tracker" if s == "home" => "hc-green",
        "vacuum" if model::is_on(e) => "hc-teal",
        "lawn_mower" if model::is_on(e) => "hc-green",
        "update" if s == "on" => "hc-orange",
        "binary_sensor" if s == "on" => match e.device_class() {
            "smoke" | "gas" | "carbon_monoxide" | "problem" | "safety" | "tamper" | "battery" | "heat" => "hc-red",
            "moisture" | "cold" => "hc-light-blue",
            _ => "hc-amber",
        },
        "sensor" if e.device_class() == "battery" => match e.state.parse::<f64>() {
            Ok(v) if v < 20.0 => "hc-red",
            Ok(v) if v < 50.0 => "hc-orange",
            Ok(_) => "hc-green",
            _ => return None,
        },
        _ => return None,
    })
}

/// Sets the colour class on a widget (removing the one before).
pub fn paint(w: &impl gtk::prelude::IsA<gtk::Widget>, class: Option<&str>) {
    use gtk::prelude::*;
    for c in all_classes() {
        if Some(c) != class {
            w.remove_css_class(c);
        }
    }
    if let Some(c) = class {
        w.add_css_class(c);
    }
}

include!(concat!(env!("OUT_DIR"), "/mdi_names.rs"));

/// The bundled Material Design Icon of that name ("mdi:sofa" → "mdi-sofa-symbolic").
pub fn bundled(name: &str) -> Option<&'static str> {
    let n = name.strip_prefix("mdi:").or_else(|| name.strip_prefix("hass:"))?;
    let want = format!("mdi-{n}-symbolic");
    MDI.binary_search(&want.as_str()).ok().map(|i| MDI[i])
}

/// The icon for a Material Design Icons name: the same icon when it's bundled, else the closest
/// icon HomeCtrl has.
pub fn mdi(name: &str) -> Option<&'static str> {
    if let Some(b) = bundled(name) {
        return Some(b);
    }
    let n = name.strip_prefix("mdi:").or_else(|| name.strip_prefix("hass:"))?;
    // Whole words of the name ("cart" isn't a car); words with a dash match as a part.
    let tokens: Vec<&str> = n.split('-').collect();
    let has = |words: &[&str]| words.iter().any(|w| if w.contains('-') { n.contains(w) } else { tokens.contains(w) });
    Some(if has(&["lightning", "flash", "thunder"]) {
        "weather-storm-symbolic"
    } else if has(&["weather-night", "moon", "weather-clear-night"]) {
        "weather-clear-night-symbolic"
    } else if has(&["weather-partly", "sun-cloud"]) {
        "weather-few-clouds-symbolic"
    } else if has(&["weather-rain", "weather-pouring", "umbrella"]) {
        "weather-showers-symbolic"
    } else if has(&["snow"]) {
        "weather-snow-symbolic"
    } else if has(&["fog", "smog", "smoke"]) {
        "weather-fog-symbolic"
    } else if has(&["weather-windy", "weather-tornado", "wind-turbine", "windsock"]) {
        "weather-windy-symbolic"
    } else if has(&["sunny", "white-balance-sunny", "sun"]) {
        "weather-clear-symbolic"
    } else if has(&["cloud", "cloudy", "weather"]) {
        "weather-overcast-symbolic"
    } else if has(&["lightbulb", "lamp", "light", "lights", "track-light", "ceiling-light", "floor-lamp", "desk-lamp", "string-lights", "chandelier", "led-", "bulb", "sconce", "spotlight"]) {
        "homectrl-light-symbolic"
    } else if has(&["thermometer", "thermostat", "temperature", "radiator", "heat", "fire", "home-thermometer", "hvac"]) {
        "homectrl-thermometer-symbolic"
    } else if has(&["water", "drop", "humidity", "shower", "pool", "bathtub", "toilet", "faucet", "valve", "pipe"]) {
        "homectrl-drop-symbolic"
    } else if has(&["fan", "air-conditioner", "air-purifier", "air-filter"]) {
        "homectrl-fan-symbolic"
    } else if has(&["lock-open", "lock-off", "lock-alert"]) {
        "homectrl-lock-open-symbolic"
    } else if has(&["lock", "key"]) {
        "system-lock-screen-symbolic"
    } else if has(&["shield", "security", "alarm-panel", "cctv-off"]) {
        "security-high-symbolic"
    } else if has(&["door", "gate", "garage"]) {
        "homectrl-door-symbolic"
    } else if has(&["window", "blind", "blinds", "curtain", "curtains", "roller-shade", "shutter", "awning"]) {
        "homectrl-cover-symbolic"
    } else if has(&["motion", "walk", "run", "human-greeting"]) {
        "homectrl-motion-symbolic"
    } else if has(&["account-group", "account-multiple", "human-male-female"]) {
        "system-users-symbolic"
    } else if has(&["account", "person", "human", "face", "user", "baby"]) {
        "avatar-default-symbolic"
    } else if has(&["television", "tv", "projector"]) {
        "tv-symbolic"
    } else if has(&["headphones"]) {
        "audio-headphones-symbolic"
    } else if has(&["speaker", "volume", "music", "radio", "amplifier", "sonos"]) {
        "audio-speakers-symbolic"
    } else if has(&["play", "media", "cast", "movie", "filmstrip", "youtube", "spotify", "netflix", "plex"]) {
        "multimedia-player-symbolic"
    } else if has(&["camera", "cctv", "webcam", "doorbell-video"]) {
        "camera-web-symbolic"
    } else if has(&["battery"]) {
        "battery-symbolic"
    } else if has(&["robot", "vacuum", "mower"]) {
        "homectrl-vacuum-symbolic"
    } else if has(&["map-marker", "crosshairs", "pin", "radar"]) {
        "homectrl-pin-symbolic"
    } else if has(&["map", "earth", "globe", "web", "google-maps"]) {
        "web-browser-symbolic"
    } else if has(&["calendar"]) {
        "x-office-calendar-symbolic"
    } else if has(&["clock", "timer", "history", "alarm", "update", "calendar-clock"]) {
        if has(&["alarm", "bell"]) { "alarm-symbolic" } else { "preferences-system-time-symbolic" }
    } else if has(&["bell", "notification", "message", "chat", "email"]) {
        "preferences-system-notifications-symbolic"
    } else if has(&["power-plug", "power-socket", "socket", "flash-outline", "transmission-tower", "solar", "lightning-bolt", "meter-electric", "current", "ev-station", "car-electric", "energy"]) {
        "homectrl-automation-symbolic"
    } else if has(&["power"]) {
        "system-shutdown-symbolic"
    } else if has(&["toggle", "switch"]) {
        "homectrl-switch-symbolic"
    } else if has(&["gauge", "chart", "graph", "counter", "speedometer", "meter", "poll", "finance"]) {
        "utilities-system-monitor-symbolic"
    } else if has(&["home", "house", "sofa", "bed", "desk", "office", "floor-plan", "stairs", "door-sliding", "garage"]) {
        "homectrl-home-symbolic"
    } else if has(&["stove", "fridge", "silverware", "food", "coffee", "kettle", "microwave", "dishwasher", "washing", "pot", "chef", "cup", "glass", "fruit", "cake"]) {
        "emoji-food-symbolic"
    } else if has(&["tree", "flower", "leaf", "sprout", "grass", "nature", "plant", "dog", "cat", "paw", "pine"]) {
        "emoji-nature-symbolic"
    } else if has(&["car", "bike", "bus", "train", "airplane", "truck", "motorbike", "scooter"]) {
        "emoji-travel-symbolic"
    } else if has(&["cellphone", "phone", "tablet"]) {
        "phone-symbolic"
    } else if has(&["wifi", "router", "access-point", "signal"]) {
        "network-wireless-symbolic"
    } else if has(&["lan", "ethernet", "network", "server", "nas", "database"]) {
        "network-wired-symbolic"
    } else if has(&["monitor", "desktop", "computer", "laptop", "console"]) {
        "computer-symbolic"
    } else if has(&["gamepad", "controller", "xbox", "playstation", "nintendo"]) {
        "input-gaming-symbolic"
    } else if has(&["printer", "3d"]) {
        "printer-symbolic"
    } else if has(&["view-dashboard", "view-grid", "view-quilt", "view-module", "apps", "widgets", "dashboard"]) {
        "view-grid-symbolic"
    } else if has(&["format-list", "clipboard", "checkbox", "check-all", "list", "todo", "cart", "shopping"]) {
        "view-list-bullet-symbolic"
    } else if has(&["check"]) {
        "object-select-symbolic"
    } else if has(&["information", "info"]) {
        "dialog-information-symbolic"
    } else if has(&["alert", "warning", "exclamation"]) {
        "dialog-warning-symbolic"
    } else if has(&["cog", "gear", "settings", "tools", "wrench", "hammer", "tune"]) {
        "emblem-system-symbolic"
    } else if has(&["script", "code", "file", "text", "note", "book", "script-text"]) {
        "text-x-generic-symbolic"
    } else if has(&["robot-happy", "auto", "creation", "magic"]) {
        "homectrl-automation-symbolic"
    } else if has(&["star"]) {
        "starred-symbolic"
    } else if has(&["heart"]) {
        "emote-love-symbolic"
    } else if has(&["trash", "delete"]) {
        "user-trash-symbolic"
    } else if has(&["refresh", "sync", "reload", "restart"]) {
        "view-refresh-symbolic"
    } else if has(&["eye"]) {
        "view-reveal-symbolic"
    } else if has(&["gesture", "button", "remote", "hand"]) {
        "homectrl-button-symbolic"
    } else if has(&["help", "question"]) {
        "help-about-symbolic"
    } else if has(&["palette", "brush", "color"]) {
        "preferences-color-symbolic"
    } else if has(&["link", "open-in-new"]) {
        "insert-link-symbolic"
    } else if has(&["plus", "add"]) {
        "list-add-symbolic"
    } else if has(&["minus"]) {
        "list-remove-symbolic"
    } else if has(&["arrow-up", "chevron-up"]) {
        "go-up-symbolic"
    } else if has(&["arrow-down", "chevron-down"]) {
        "go-down-symbolic"
    } else if has(&["arrow-left", "chevron-left"]) {
        "go-previous-symbolic"
    } else if has(&["arrow-right", "chevron-right"]) {
        "go-next-symbolic"
    } else if has(&["magnify", "search"]) {
        "system-search-symbolic"
    } else if has(&["microphone", "voice"]) {
        "audio-input-microphone-symbolic"
    } else if has(&["image", "picture", "photo"]) {
        "image-x-generic-symbolic"
    } else {
        return None;
    })
}

/// The icon to show for an entity: the card's, else the one set in Home Assistant, else its
/// kind's (by state).
pub fn entity_icon(c: &Conn, e: &Entity, configured: Option<&str>) -> &'static str {
    if let Some(i) = configured.and_then(mdi) {
        return i;
    }
    // As Home Assistant picks it: the entity's own icon, else the icon its kind has for this state
    // (the server's icon translations), when that icon is bundled.
    let reg = c.registry.borrow().get(&e.id).and_then(|r| r.icon.clone());
    if let Some(i) = e.attr_str("icon").or(reg.as_deref()).and_then(bundled) {
        return i;
    }
    if let Some(i) = ha_icon(c, e).and_then(|n| bundled(&n)) {
        return i;
    }
    // The state matters more than a fixed icon for these (open/closed, locked/unlocked).
    if !matches!(e.domain(), "lock" | "cover" | "binary_sensor" | "alarm_control_panel" | "weather" | "sun") {
        let reg = c.registry.borrow().get(&e.id).and_then(|r| r.icon.clone());
        if let Some(i) = reg.as_deref().or(e.attr_str("icon")).and_then(mdi) {
            return i;
        }
    }
    model::icon(e)
}

/// The icon Home Assistant's icon translations give an entity's kind (and device class) for its
/// state: `state`, a numeric `range` (battery levels), else `default`.
pub fn ha_icon(c: &Conn, e: &Entity) -> Option<String> {
    let icons = c.icons.borrow();
    let dom = &icons[e.domain()];
    if dom.is_null() {
        return None;
    }
    let dc = e.device_class();
    let entry = if !dc.is_empty() && dom[dc].is_object() { &dom[dc] } else { &dom["_"] };
    let state = match e.domain() {
        // Climate shows its HVAC mode; people and trackers home or away.
        _ => e.state.as_str(),
    };
    if let Some(i) = entry["state"][state].as_str() {
        return Some(i.to_string());
    }
    if let (Some(r), Ok(v)) = (entry["range"].as_object(), e.state.parse::<f64>()) {
        let mut steps: Vec<(f64, &str)> = r.iter().filter_map(|(k, i)| Some((k.parse::<f64>().ok()?, i.as_str()?))).collect();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = steps.iter().rev().find(|(k, _)| v >= *k).or(steps.first()) {
            return Some(i.to_string());
        }
    }
    entry["default"].as_str().or(dom["_"]["default"].as_str()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(named("red"), Some("hc-red"));
        assert_eq!(named("#ff0000"), Some("hc-red"));
        assert_eq!(named("#2196F3"), Some("hc-blue"));
        assert_eq!(named("state"), None);
        assert_eq!(nearest(255.0, 255.0, 250.0), "hc-amber");
    }

    #[test]
    fn icons() {
        // Bundled Material Design Icons are used as they are.
        assert_eq!(mdi("mdi:sofa"), Some("mdi-sofa-symbolic"));
        assert_eq!(mdi("mdi:lock-open-variant"), Some("mdi-lock-open-variant-symbolic"));
        // Others get the closest icon HomeCtrl has.
        assert_eq!(mdi("mdi:ceiling-light-zz"), Some("homectrl-light-symbolic"));
        assert_eq!(mdi("mdi:weather-lightning-zz"), Some("weather-storm-symbolic"));
        assert_eq!(mdi("mdi:zzzz"), None);
        assert_eq!(mdi("sofa"), None);
    }

    /// Every icon the code, the custom cards and the bundled data name (mdi:name or
    /// mdi-name-symbolic) is in the bundled set, so none falls back to a generic icon.
    #[test]
    fn referenced_icons_are_bundled() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).expect("dir").flatten() {
                let p = e.path();
                if p.is_dir() {
                    files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs" || x == "json") {
                    out.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut list = vec![];
        files(&root.join("src"), &mut list);
        list.push(root.join("data/vacuum-platforms.json"));
        // Names the tests use on purpose for icons that don't exist.
        let fake = |n: &str| n == "x" || n == "zzzz" || n.ends_with("-zz");
        let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let mut missing = std::collections::BTreeSet::new();
        let mut seen = 0;
        for f in &list {
            let txt = std::fs::read_to_string(f).expect("read");
            for (i, _) in txt.match_indices("mdi:") {
                let rest = &txt[i + 4..];
                let end = rest.find(|c: char| !word(c)).unwrap_or(rest.len());
                // Only whole quoted names ("mdi:home-floor-{l}" is built at run time).
                if end == 0 || !rest[end..].starts_with(['"', '\\']) || fake(&rest[..end]) {
                    continue;
                }
                seen += 1;
                if bundled(&format!("mdi:{}", &rest[..end])).is_none() {
                    missing.insert(format!("{}: {}", f.display(), &rest[..end]));
                }
            }
            for (i, _) in txt.match_indices("\"mdi-") {
                let rest = &txt[i + 1..];
                let Some(end) = rest.find('"') else { continue };
                let name = &rest[..end];
                if name.ends_with("-symbolic") && name.chars().all(word) {
                    seen += 1;
                    if MDI.binary_search(&name).is_err() {
                        missing.insert(format!("{}: {name}", f.display()));
                    }
                }
            }
        }
        for l in [0, 1, 2, 3] {
            assert!(bundled(&format!("mdi:home-floor-{l}")).is_some());
        }
        for n in include_str!("../../../data/mdi-extra.txt").lines().filter(|l| !l.is_empty() && l.chars().all(word)) {
            assert!(bundled(&format!("mdi:{n}")).is_some(), "data/mdi-extra.txt: {n}");
        }
        assert!(seen > 100, "only {seen} icon names found");
        assert!(missing.is_empty(), "not bundled: {missing:?}");
    }
}
