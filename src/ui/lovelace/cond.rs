// SPDX-License-Identifier: GPL-3.0-only
//! Conditions of conditional cards and rows, and of the visibility of cards, sections, badges and
//! views: state, numeric_state, screen, user, time, and/or/not (and the older
//! `{entity, state, state_not}` form).

use gtk::prelude::WidgetExt;
use serde_json::Value;

use crate::live::Conn;

/// The screen width media queries are checked against (the window's).
fn screen_width() -> i32 {
    crate::ui::window::Window::current().map(|w| w.widget().width()).filter(|w| *w > 0).unwrap_or(360)
}

/// A state to compare with: an entity id stands for that entity's state.
fn resolve(c: &Conn, v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    if s.contains('.') && !s.contains(' ') && s.split('.').next().is_some_and(|d| d.chars().all(|c| c.is_ascii_lowercase() || c == '_')) {
        if let Some(e) = c.entity(&s) {
            return Some(e.state);
        }
    }
    Some(s)
}

fn list(c: &Conn, v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| resolve(c, x)).collect(),
        Value::Null => vec![],
        other => resolve(c, other).into_iter().collect(),
    }
}

fn number(c: &Conn, v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| resolve(c, v)?.parse().ok())
}

/// "(min-width: 768px) and (max-width: 1023px)" for this width.
fn media_matches(q: &str, width: i32) -> bool {
    q.split(" and ").all(|part| {
        let p = part.trim().trim_matches(|c| c == '(' || c == ')');
        let Some((k, v)) = p.split_once(':') else { return true };
        let px: i32 = v.trim().trim_end_matches("px").trim().parse().unwrap_or(0);
        match k.trim() {
            "min-width" => width >= px,
            "max-width" => width <= px,
            _ => true,
        }
    })
}

fn time_matches(cond: &Value) -> bool {
    let now = gtk::glib::DateTime::now_local().ok();
    let Some(now) = now else { return true };
    let minutes = now.hour() * 60 + now.minute();
    let parse = |v: &Value| -> Option<i32> {
        let s = v.as_str()?;
        let mut it = s.split(':');
        Some(it.next()?.parse::<i32>().ok()? * 60 + it.next().unwrap_or("0").parse::<i32>().ok()?)
    };
    let after = parse(&cond["after"]);
    let before = parse(&cond["before"]);
    let in_time = match (after, before) {
        (Some(a), Some(b)) if a <= b => minutes >= a && minutes < b,
        (Some(a), Some(b)) => minutes >= a || minutes < b,
        (Some(a), None) => minutes >= a,
        (None, Some(b)) => minutes < b,
        _ => true,
    };
    let days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let today = days[(now.day_of_week() - 1).clamp(0, 6) as usize];
    let weekday_ok = match &cond["weekdays"] {
        Value::Array(a) => a.iter().any(|d| d.as_str() == Some(today)),
        Value::String(s) => s == today,
        _ => true,
    };
    in_time && weekday_ok
}

/// One condition.
pub fn one(c: &Conn, cond: &Value) -> bool {
    let kind = cond["condition"].as_str().unwrap_or(if cond.get("entity").is_some() { "state" } else { "" });
    match kind {
        "state" => {
            let Some(id) = cond["entity"].as_str() else { return true };
            let st = c.entity(id).map(|e| e.state).unwrap_or_else(|| "unavailable".into());
            let yes = list(c, &cond["state"]);
            let no = list(c, &cond["state_not"]);
            (yes.is_empty() || yes.contains(&st)) && !no.contains(&st)
        }
        "numeric_state" => {
            let Some(v) = cond["entity"].as_str().and_then(|id| c.entity(id)).and_then(|e| e.state.parse::<f64>().ok()) else { return false };
            number(c, &cond["above"]).is_none_or(|a| v > a) && number(c, &cond["below"]).is_none_or(|b| v < b)
        }
        "screen" => cond["media_query"].as_str().is_none_or(|q| media_matches(q, screen_width())),
        "user" => {
            let me = c.user_id();
            cond["users"].as_array().is_none_or(|u| u.iter().any(|x| x.as_str() == Some(me.as_str())))
        }
        "time" => time_matches(cond),
        "and" => all(c, &cond["conditions"]),
        "or" => cond["conditions"].as_array().is_none_or(|a| a.iter().any(|x| one(c, x))),
        "not" => cond["conditions"].as_array().is_none_or(|a| !a.iter().any(|x| one(c, x))),
        // Location (needs the phone's place) and anything newer: shown.
        _ => true,
    }
}

/// Every condition of a list holds (an empty or missing list holds).
pub fn all(c: &Conn, conds: &Value) -> bool {
    conds.as_array().is_none_or(|a| a.iter().all(|x| one(c, x)))
}

/// The entities a list of conditions looks at (to check again when they change).
pub fn entities(conds: &Value) -> Vec<String> {
    let mut out = vec![];
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => {
                if let Some(e) = o.get("entity").and_then(|e| e.as_str()) {
                    out.push(e.to_string());
                }
                for k in ["state", "state_not", "above", "below"] {
                    match o.get(k) {
                        Some(Value::String(s)) if s.contains('.') && !s.contains(' ') => out.push(s.clone()),
                        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str()).filter(|s| s.contains('.') && !s.contains(' ')).for_each(|s| out.push(s.to_string())),
                        _ => {}
                    }
                }
                if let Some(c) = o.get("conditions") {
                    walk(c, out);
                }
            }
            _ => {}
        }
    }
    walk(conds, &mut out);
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media() {
        assert!(media_matches("(max-width: 767px)", 360));
        assert!(!media_matches("(min-width: 768px)", 360));
        assert!(media_matches("(min-width: 0px) and (max-width: 767px)", 360));
    }

    #[test]
    fn referenced() {
        let v = serde_json::json!([{"condition": "state", "entity": "light.a", "state": "on"}, {"condition": "or", "conditions": [{"entity": "sensor.b", "state_not": "input_select.c"}]}]);
        assert_eq!(entities(&v), vec!["input_select.c", "light.a", "sensor.b"]);
    }
}
