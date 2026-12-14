// SPDX-License-Identifier: GPL-3.0-only
//! The phone's own sensors for Home Assistant's mobile app integration (opt-in per server):
//! battery level, battery state, charging and battery temperature, read from UPower over D-Bus.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};

fn read_trim(p: &str) -> Option<String> {
    std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()).filter(|s| !s.is_empty())
}

/// "Fairphone 6" (device tree model) or the PC's product name.
pub fn model() -> String {
    read_trim("/proc/device-tree/model").or_else(|| read_trim("/sys/devices/virtual/dmi/id/product_name")).unwrap_or_else(|| "Linux phone".into())
}

pub fn manufacturer() -> String {
    if let Some(c) = read_trim("/proc/device-tree/compatible") {
        if let Some(v) = c.split('\0').next().and_then(|x| x.split(',').next()) {
            let mut ch = v.chars();
            if let Some(first) = ch.next() {
                return first.to_uppercase().collect::<String>() + ch.as_str();
            }
        }
    }
    read_trim("/sys/devices/virtual/dmi/id/sys_vendor").unwrap_or_else(|| "Linux".into())
}

pub fn os_version() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "Linux".into())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub present: bool,
    pub percent: f64,
    /// UPower state: 1 charging, 2 discharging, 3 empty, 4 fully charged, 5/6 pending.
    pub state: u32,
    /// °C, 0 when unknown.
    pub temperature: f64,
}

fn upower() -> Option<gio::DBusProxy> {
    gio::DBusProxy::for_bus_sync(gio::BusType::System, gio::DBusProxyFlags::NONE, None, "org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice", "org.freedesktop.UPower.Device", gio::Cancellable::NONE).ok()
}

pub fn battery() -> Battery {
    let Some(p) = upower() else { return Battery::default() };
    let prop = |k: &str| p.cached_property(k).and_then(|v| v.get::<f64>()).unwrap_or(0.0);
    Battery {
        present: p.cached_property("IsPresent").and_then(|v| v.get::<bool>()).unwrap_or(false),
        percent: prop("Percentage"),
        state: p.cached_property("State").and_then(|v| v.get::<u32>()).unwrap_or(0),
        temperature: prop("Temperature"),
    }
}

/// Calls `f` when the battery changes. Keep the returned proxy alive.
pub fn watch_battery(f: impl Fn() + 'static) -> Option<gio::DBusProxy> {
    let p = upower()?;
    p.connect_local("g-properties-changed", false, move |_| {
        f();
        None
    });
    Some(p)
}

fn state_word(s: u32) -> &'static str {
    match s {
        1 => "charging",
        2 | 6 => "discharging",
        4 => "full",
        3 => "empty",
        _ => "not_charging",
    }
}

/// The sensors to register: (unique id suffix, registration data).
pub fn definitions(b: &Battery) -> Vec<(String, Value)> {
    if !b.present {
        return vec![];
    }
    let mut v = vec![
        ("battery_level".to_string(), json!({"type": "sensor", "name": "Battery level", "device_class": "battery", "unit_of_measurement": "%", "state_class": "measurement", "entity_category": "diagnostic", "icon": "mdi:battery", "state": b.percent.round() as i64})),
        ("battery_state".to_string(), json!({"type": "sensor", "name": "Battery state", "device_class": "enum", "entity_category": "diagnostic", "icon": "mdi:battery-charging", "state": state_word(b.state), "attributes": {"options": ["charging", "discharging", "full", "not_charging", "empty"]}})),
        ("is_charging".to_string(), json!({"type": "binary_sensor", "name": "Is charging", "device_class": "battery_charging", "entity_category": "diagnostic", "icon": "mdi:power-plug", "state": b.state == 1 || b.state == 4})),
    ];
    if b.temperature > 0.0 {
        v.push(("battery_temperature".to_string(), json!({"type": "sensor", "name": "Battery temperature", "device_class": "temperature", "unit_of_measurement": "°C", "state_class": "measurement", "entity_category": "diagnostic", "icon": "mdi:thermometer", "state": (b.temperature * 10.0).round() / 10.0})));
    }
    v
}

/// The webhook "update_sensor_states" list for the current readings.
pub fn states(b: &Battery, unique: impl Fn(&str) -> String) -> Value {
    Value::Array(
        definitions(b)
            .into_iter()
            .map(|(id, d)| {
                let mut s = json!({"unique_id": unique(&id), "type": d["type"], "state": d["state"], "icon": d["icon"]});
                if let Some(a) = d.get("attributes") {
                    s["attributes"] = a.clone();
                }
                s
            })
            .collect(),
    )
}

/// The name Home Assistant's notify service gets: notify.mobile_app_<slug>.
pub fn notify_service(device_name: &str) -> String {
    let mut slug = String::new();
    for c in device_name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('_') {
            slug.push('_');
        }
    }
    format!("notify.mobile_app_{}", slug.trim_matches('_'))
}

pub fn default_device_name() -> String {
    let m = model();
    if m.is_empty() { glib::host_name().to_string() } else { m }
}
