// SPDX-License-Identifier: GPL-3.0-only
//! What HomeCtrl knows about each kind of entity: its icon, whether it's "on", how its state reads
//! in your language, and what a tap on its icon does.

use crate::i18n::t;
use crate::live::Entity;

/// Domains with a tile on the dashboard (in this order on "All").
pub const DOMAINS: &[&str] = &[
    "light", "switch", "fan", "cover", "climate", "water_heater", "humidifier", "media_player", "lock", "alarm_control_panel", "vacuum", "valve", "siren", "camera", "weather", "scene",
    "script", "automation", "button", "input_boolean", "input_number", "input_select", "input_text", "input_datetime", "input_button", "number", "select", "text", "counter", "timer", "sensor",
    "binary_sensor", "person", "device_tracker", "sun", "update", "event", "lawn_mower",
];

pub fn domain_name(d: &str) -> &'static str {
    match d {
        "light" => t("Lights"),
        "switch" => t("Switches"),
        "fan" => t("Fans"),
        "cover" => t("Covers"),
        "climate" => t("Climate"),
        "water_heater" => t("Water heaters"),
        "humidifier" => t("Humidifiers"),
        "media_player" => t("Media players"),
        "lock" => t("Locks"),
        "alarm_control_panel" => t("Alarm panels"),
        "vacuum" => t("Vacuums"),
        "lawn_mower" => t("Lawn mowers"),
        "valve" => t("Valves"),
        "siren" => t("Sirens"),
        "camera" => t("Cameras"),
        "weather" => t("Weather"),
        "scene" => t("Scenes"),
        "script" => t("Scripts"),
        "automation" => t("Automations"),
        "button" | "input_button" => t("Buttons"),
        "input_boolean" => t("Toggles"),
        "input_number" | "number" => t("Numbers"),
        "input_select" | "select" => t("Choices"),
        "input_text" | "text" => t("Texts"),
        "input_datetime" => t("Dates and times"),
        "counter" => t("Counters"),
        "timer" => t("Timers"),
        "sensor" => t("Sensors"),
        "binary_sensor" => t("Binary sensors"),
        "person" => t("People"),
        "device_tracker" => t("Devices"),
        "sun" => t("Sun"),
        "update" => t("Updates"),
        "event" => t("Events"),
        "air_quality" => t("Air quality"),
        "calendar" => t("Calendars"),
        "remote" => t("Remotes"),
        "todo" => t("To-do lists"),
        "zone" => t("Zones"),
        "image" | "image_processing" => t("Images"),
        "date" | "time" | "datetime" => t("Dates and times"),
        "tts" => t("Text to speech"),
        "stt" => t("Speech to text"),
        "conversation" => t("Conversation agents"),
        "notify" => t("Notify services"),
        "group" => t("Groups"),
        _ => t("Other"),
    }
}

pub fn icon(e: &Entity) -> &'static str {
    let on = is_on(e);
    match e.domain() {
        "light" => "homectrl-light-symbolic",
        "switch" | "input_boolean" => "homectrl-switch-symbolic",
        "fan" => "homectrl-fan-symbolic",
        "cover" => match e.device_class() {
            "door" | "garage" | "gate" => "homectrl-door-symbolic",
            _ => "homectrl-cover-symbolic",
        },
        "climate" | "water_heater" => "homectrl-thermometer-symbolic",
        "humidifier" | "valve" => "homectrl-drop-symbolic",
        "media_player" => match e.device_class() {
            "tv" => "tv-symbolic",
            "speaker" => "audio-speakers-symbolic",
            _ => "multimedia-player-symbolic",
        },
        "lock" => {
            if e.state == "locked" { "system-lock-screen-symbolic" } else { "homectrl-lock-open-symbolic" }
        }
        "alarm_control_panel" => {
            if e.state == "disarmed" { "security-low-symbolic" } else { "security-high-symbolic" }
        }
        "vacuum" | "lawn_mower" => "homectrl-vacuum-symbolic",
        "siren" => "alarm-symbolic",
        "camera" => "camera-web-symbolic",
        "weather" => weather_icon(&e.state),
        "scene" => "preferences-color-symbolic",
        "script" => "homectrl-script-symbolic",
        "automation" => "homectrl-automation-symbolic",
        "button" | "input_button" => "homectrl-button-symbolic",
        "input_number" | "number" => "homectrl-slider-symbolic",
        "input_select" | "select" => "view-list-bullet-symbolic",
        "input_text" | "text" => "insert-text-symbolic",
        "input_datetime" => {
            if e.attr("has_date").as_bool() == Some(true) { "x-office-calendar-symbolic" } else { "alarm-symbolic" }
        }
        "counter" => "view-list-ordered-symbolic",
        "timer" => "preferences-system-time-symbolic",
        "person" => "avatar-default-symbolic",
        "device_tracker" => "homectrl-pin-symbolic",
        "sun" => {
            if e.state == "above_horizon" { "weather-clear-symbolic" } else { "weather-clear-night-symbolic" }
        }
        "update" => "system-software-install-symbolic",
        "event" => "homectrl-binary-symbolic",
        "sensor" => sensor_icon(e),
        "binary_sensor" => match e.device_class() {
            "door" | "garage_door" | "opening" | "window" => "homectrl-door-symbolic",
            "motion" | "occupancy" | "presence" => "homectrl-motion-symbolic",
            "moisture" => "homectrl-drop-symbolic",
            "smoke" | "gas" | "carbon_monoxide" => "weather-fog-symbolic",
            "battery" | "battery_charging" => "battery-symbolic",
            "connectivity" => "network-wireless-symbolic",
            "lock" => {
                if on { "homectrl-lock-open-symbolic" } else { "system-lock-screen-symbolic" }
            }
            "light" => "homectrl-light-symbolic",
            "power" | "plug" => "homectrl-automation-symbolic",
            "problem" | "safety" | "tamper" => "dialog-warning-symbolic",
            "sound" => "audio-volume-high-symbolic",
            "heat" | "cold" => "homectrl-thermometer-symbolic",
            _ => "homectrl-binary-symbolic",
        },
        _ => "homectrl-binary-symbolic",
    }
}

fn sensor_icon(e: &Entity) -> &'static str {
    match e.device_class() {
        "temperature" => "homectrl-thermometer-symbolic",
        "humidity" | "moisture" | "precipitation" | "precipitation_intensity" | "water" => "homectrl-drop-symbolic",
        "battery" => {
            let v = e.state.parse::<f64>().unwrap_or(100.0);
            if v < 10.0 {
                "battery-level-0-symbolic"
            } else if v < 30.0 {
                "battery-level-20-symbolic"
            } else if v < 60.0 {
                "battery-level-50-symbolic"
            } else if v < 90.0 {
                "battery-level-80-symbolic"
            } else {
                "battery-level-100-symbolic"
            }
        }
        "power" | "energy" | "voltage" | "current" | "apparent_power" | "reactive_power" | "power_factor" => "homectrl-automation-symbolic",
        "illuminance" | "irradiance" => "weather-clear-symbolic",
        "timestamp" | "date" | "duration" => "preferences-system-time-symbolic",
        "wind_speed" => "weather-windy-symbolic",
        "signal_strength" => "network-wireless-signal-good-symbolic",
        "pressure" | "atmospheric_pressure" => "weather-overcast-symbolic",
        "monetary" => "view-list-ordered-symbolic",
        "aqi" | "pm25" | "pm10" | "carbon_dioxide" | "volatile_organic_compounds" => "weather-fog-symbolic",
        _ => "utilities-system-monitor-symbolic",
    }
}

pub fn weather_icon(state: &str) -> &'static str {
    match state {
        "sunny" => "weather-clear-symbolic",
        "clear-night" => "weather-clear-night-symbolic",
        "partlycloudy" => "weather-few-clouds-symbolic",
        "cloudy" => "weather-overcast-symbolic",
        "fog" => "weather-fog-symbolic",
        "rainy" | "pouring" => "weather-showers-symbolic",
        "lightning" | "lightning-rainy" => "weather-storm-symbolic",
        "snowy" | "snowy-rainy" | "hail" => "weather-snow-symbolic",
        "windy" | "windy-variant" => "weather-windy-symbolic",
        "exceptional" => "weather-severe-alert-symbolic",
        _ => "weather-overcast-symbolic",
    }
}

/// The entity is "on" in the widest sense (its tile shows the accent).
pub fn is_on(e: &Entity) -> bool {
    match e.domain() {
        "cover" | "valve" => matches!(e.state.as_str(), "open" | "opening" | "closing"),
        "lock" => matches!(e.state.as_str(), "unlocked" | "unlocking" | "open" | "opening" | "jammed"),
        "media_player" => matches!(e.state.as_str(), "playing" | "on" | "paused" | "buffering"),
        "climate" => !matches!(e.state.as_str(), "off" | "unavailable" | "unknown"),
        "water_heater" => !matches!(e.state.as_str(), "off" | "unavailable" | "unknown"),
        "vacuum" | "lawn_mower" => matches!(e.state.as_str(), "cleaning" | "returning" | "mowing"),
        "alarm_control_panel" => e.state.starts_with("armed") || e.state == "triggered",
        "person" | "device_tracker" => e.state == "home",
        "timer" => e.state == "active",
        "update" => e.state == "on",
        "sun" => e.state == "above_horizon",
        "script" => e.state == "on",
        _ => e.state == "on",
    }
}

/// A tap on the icon does something straight away (rather than opening the details).
pub fn has_quick_action(e: &Entity) -> bool {
    if e.unavailable() && !matches!(e.domain(), "scene" | "script" | "button" | "input_button") {
        return false;
    }
    matches!(e.domain(), "light" | "switch" | "fan" | "input_boolean" | "automation" | "siren" | "humidifier" | "cover" | "lock" | "scene" | "script" | "button" | "input_button" | "media_player" | "valve")
}

/// (domain, service) for the icon tap.
pub fn quick_action(e: &Entity) -> (String, &'static str) {
    let d = e.domain().to_string();
    let s = match e.domain() {
        "cover" | "valve" => {
            if is_on(e) { "close_cover" } else { "open_cover" }
        }
        "lock" => {
            if e.state == "locked" { "unlock" } else { "lock" }
        }
        "scene" => "turn_on",
        "script" => {
            if e.state == "on" { "turn_off" } else { "turn_on" }
        }
        "button" | "input_button" => "press",
        "media_player" => "media_play_pause",
        _ => "toggle",
    };
    let s = if e.domain() == "valve" { if is_on(e) { "close_valve" } else { "open_valve" } } else { s };
    (d, s)
}

/// A media player's state in words, without what's playing.
pub fn media_state(e: &Entity) -> String {
    match e.state.as_str() {
        "playing" => t("Playing").into(),
        "paused" => t("Paused").into(),
        "idle" => t("Idle").into(),
        "standby" => t("Standby").into(),
        "buffering" => t("Buffering").into(),
        "on" => t("On").into(),
        "off" => t("Off").into(),
        "unavailable" => t("Unavailable").into(),
        _ => t("Unknown").into(),
    }
}

/// The state in words.
pub fn state_text(e: &Entity) -> String {
    let s = e.state.as_str();
    if s == "unavailable" {
        return t("Unavailable").into();
    }
    if s == "unknown" {
        return t("Unknown").into();
    }
    match e.domain() {
        "sensor" | "number" | "input_number" | "counter" => number_with_unit(e),
        "binary_sensor" => binary_text(e.device_class(), s == "on").into(),
        "cover" | "valve" => {
            let base = match s {
                "open" => t("state|Open"),
                "closed" => t("Closed"),
                "opening" => t("state|Opening"),
                "closing" => t("Closing"),
                _ => return s.to_string(),
            };
            match e.attr_f64("current_position") {
                Some(p) if s == "open" && p < 100.0 => format!("{base} · {}", percent(&format!("{p:.0}"))),
                _ => base.into(),
            }
        }
        "lock" => match s {
            "locked" => t("state|Locked").into(),
            "unlocked" => t("Unlocked").into(),
            "locking" => t("Locking").into(),
            "unlocking" => t("Unlocking").into(),
            "jammed" => t("Jammed").into(),
            "open" => t("state|Open").into(),
            "opening" => t("state|Opening").into(),
            _ => s.into(),
        },
        "light" => {
            if s == "on" {
                match e.attr_f64("brightness") {
                    Some(b) => percent(&format!("{}", (b / 255.0 * 100.0).round())),
                    None => t("On").into(),
                }
            } else {
                t("Off").into()
            }
        }
        "fan" => {
            if s == "on" {
                match e.attr_f64("percentage") {
                    Some(p) if p > 0.0 => percent(&format!("{p:.0}")),
                    _ => t("On").into(),
                }
            } else {
                t("Off").into()
            }
        }
        "climate" => {
            let mode = hvac_text(s);
            match e.attr_f64("current_temperature") {
                Some(c) => format!("{mode} · {}", temp(c)),
                None => mode.into(),
            }
        }
        "water_heater" => match e.attr_f64("temperature") {
            Some(c) => format!("{} · {}", mode_text(s), temp(c)),
            None => mode_text(s),
        },
        "media_player" => {
            let base = match s {
                "playing" => t("Playing"),
                "paused" => t("Paused"),
                "idle" => t("Idle"),
                "standby" => t("Standby"),
                "buffering" => t("Buffering"),
                "on" => t("On"),
                "off" => t("Off"),
                _ => return s.into(),
            };
            match e.attr_str("media_title") {
                Some(title) if s == "playing" || s == "paused" => title.to_string(),
                _ => base.into(),
            }
        }
        "weather" => {
            let w = weather_text(s);
            match e.attr_f64("temperature") {
                Some(tp) => format!("{w} · {}{}", trim_num(tp), e.attr_str("temperature_unit").unwrap_or("°")),
                None => w.into(),
            }
        }
        "person" | "device_tracker" => match s {
            "home" => t("Home").into(),
            "not_home" => t("Away").into(),
            other => other.to_string(),
        },
        "sun" => if s == "above_horizon" { t("Above the horizon") } else { t("Below the horizon") }.into(),
        "vacuum" | "lawn_mower" => match s {
            "cleaning" => t("Cleaning").into(),
            "mowing" => t("Mowing").into(),
            "docked" => t("Docked").into(),
            "returning" => t("Returning").into(),
            "idle" => t("Idle").into(),
            "paused" => t("Paused").into(),
            "error" => t("Error").into(),
            _ => s.into(),
        },
        "alarm_control_panel" => alarm_text(s).into(),
        "timer" => match s {
            "active" => t("Running").into(),
            "paused" => t("Paused").into(),
            "idle" => t("Idle").into(),
            _ => s.into(),
        },
        "update" => if s == "on" { t("Update available") } else { t("Up to date") }.into(),
        "scene" | "button" | "input_button" | "event" => match crate::api::ha::parse_time(s) {
            Some(ts) => crate::fmt::relative(ts),
            None => t("Never").into(),
        },
        "automation" | "script" => {
            if e.domain() == "script" && s == "on" {
                t("Running").into()
            } else if s == "on" {
                t("On").into()
            } else {
                t("Off").into()
            }
        }
        "input_datetime" => s.to_string(),
        _ => match s {
            "on" => t("On").into(),
            "off" => t("Off").into(),
            _ => s.to_string(),
        },
    }
}

pub fn binary_text(class: &str, on: bool) -> &'static str {
    match (class, on) {
        ("door" | "garage_door" | "opening" | "window", true) => t("state|Open"),
        ("door" | "garage_door" | "opening" | "window", false) => t("Closed"),
        ("motion" | "occupancy" | "presence" | "smoke" | "gas" | "carbon_monoxide" | "sound" | "vibration" | "tamper", true) => t("Detected"),
        ("motion" | "occupancy" | "presence" | "smoke" | "gas" | "carbon_monoxide" | "sound" | "vibration" | "tamper", false) => t("Clear"),
        ("moisture", true) => t("Wet"),
        ("moisture", false) => t("Dry"),
        ("battery", true) => t("Low"),
        ("battery", false) => t("Normal"),
        ("battery_charging", true) => t("Charging"),
        ("battery_charging", false) => t("Not charging"),
        ("connectivity", true) => t("Connected"),
        ("connectivity", false) => t("Disconnected"),
        ("lock", true) => t("Unlocked"),
        ("lock", false) => t("state|Locked"),
        ("plug", true) => t("Plugged in"),
        ("plug", false) => t("Unplugged"),
        ("problem" | "safety", true) => t("Problem"),
        ("problem" | "safety", false) => t("OK"),
        ("running", true) => t("Running"),
        ("running", false) => t("Not running"),
        ("heat", true) => t("Hot"),
        ("cold", true) => t("Cold"),
        ("heat" | "cold", false) => t("Normal"),
        ("update", true) => t("Update available"),
        ("update", false) => t("Up to date"),
        (_, true) => t("On"),
        (_, false) => t("Off"),
    }
}

pub fn hvac_text(m: &str) -> &'static str {
    match m {
        "off" => t("Off"),
        "heat" => t("Heat"),
        "cool" => t("Cool"),
        "heat_cool" => t("Heat/cool"),
        "auto" => t("Auto"),
        "dry" => t("Dry"),
        "fan_only" => t("Fan only"),
        _ => t("Unknown"),
    }
}

fn mode_text(m: &str) -> String {
    match m {
        "off" => t("Off").into(),
        "eco" => t("Eco").into(),
        "electric" => t("Electric").into(),
        "gas" => t("Gas").into(),
        "heat_pump" => t("Heat pump").into(),
        "high_demand" => t("High demand").into(),
        "performance" => t("Performance").into(),
        other => capitalise(other),
    }
}

pub fn alarm_text(s: &str) -> &'static str {
    match s {
        "disarmed" => t("Disarmed"),
        "armed_home" => t("Armed home"),
        "armed_away" => t("Armed away"),
        "armed_night" => t("Armed night"),
        "armed_vacation" => t("Armed vacation"),
        "armed_custom_bypass" => t("Armed custom bypass"),
        "pending" => t("Pending"),
        "arming" => t("Arming"),
        "disarming" => t("Disarming"),
        "triggered" => t("Triggered"),
        _ => t("Unknown"),
    }
}

pub fn weather_text(s: &str) -> &'static str {
    match s {
        "clear-night" => t("Clear night"),
        "cloudy" => t("Cloudy"),
        "exceptional" => t("Exceptional"),
        "fog" => t("Fog"),
        "hail" => t("Hail"),
        "lightning" => t("Lightning"),
        "lightning-rainy" => t("Thunderstorms"),
        "partlycloudy" => t("Partly cloudy"),
        "pouring" => t("Pouring"),
        "rainy" => t("Rainy"),
        "snowy" => t("Snowy"),
        "snowy-rainy" => t("Sleet"),
        "sunny" => t("Sunny"),
        "windy" | "windy-variant" => t("Windy"),
        _ => t("Unknown"),
    }
}

pub fn capitalise(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A number without needless decimals: 21.333 → "21.3", 3.0 → "3".
pub fn trim_num(v: f64) -> String {
    let decimals = if v.abs() >= 100.0 { 0 } else if v.abs() >= 10.0 { 1 } else { 2 };
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if crate::i18n::language() == "en" { s } else { s.replace('.', ",") }
}

fn temp(v: f64) -> String {
    format!("{} °", trim_num(v))
}

/// A sensor's value with its unit, its timestamp as a time, or its text.
/// A percentage as Home Assistant writes it in the app's language: "54%" in English and Dutch,
/// "54 %" in French and German.
pub fn percent(n: &str) -> String {
    if matches!(crate::i18n::language(), "fr" | "de") { format!("{n} %") } else { format!("{n}%") }
}

pub fn number_with_unit(e: &Entity) -> String {
    if e.device_class() == "timestamp" {
        if let Some(ts) = crate::api::ha::parse_time(&e.state) {
            return crate::fmt::relative(ts);
        }
    }
    let unit = e.attr_str("unit_of_measurement").unwrap_or("");
    match e.state.parse::<f64>() {
        Ok(v) if e.state.chars().any(|c| c.is_ascii_digit()) => {
            if let Some(p) = e.attr("display_precision").as_u64() {
                let mut s = format!("{v:.*}", p as usize);
                if crate::i18n::language() != "en" {
                    s = s.replace('.', ",");
                }
                return if unit.is_empty() { s } else if unit == "%" { percent(&s) } else { format!("{s} {unit}") };
            }
            if unit.is_empty() {
                trim_num(v)
            } else if unit == "%" {
                percent(&trim_num(v))
            } else {
                format!("{} {unit}", trim_num(v))
            }
        }
        _ => {
            if e.attr("options").is_array() {
                capitalise(&e.state)
            } else {
                e.state.clone()
            }
        }
    }
}

/// The entity's history makes a line graph (numbers), else a timeline.
pub fn is_numeric(e: &Entity) -> bool {
    match e.domain() {
        "sensor" | "number" | "input_number" | "counter" => e.attr("unit_of_measurement").is_string() || e.attr("state_class").is_string() || e.state.parse::<f64>().is_ok(),
        _ => false,
    }
}

/// Changing it needs a confirmation (unlocking, opening a lock, disarming).
pub fn needs_confirm(e: &Entity, service: &str) -> bool {
    (e.domain() == "lock" && (service == "unlock" || service == "open")) || (e.domain() == "alarm_control_panel" && service.starts_with("alarm_disarm"))
}
