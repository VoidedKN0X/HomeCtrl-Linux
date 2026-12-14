// SPDX-License-Identifier: GPL-3.0-only
//! Taps on dashboard cards, as Home Assistant does them: tap_action, hold_action and
//! double_tap_action with toggle, more-info (HomeCtrl's details sheet), perform-action (and the
//! older call-service), navigate, url, assist and none; with a confirmation when asked for.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::i18n::{f, t};
use crate::live;
use crate::model;
use crate::rt;
use crate::ui::lovelace::Ctx;

/// What a gesture does when the card doesn't say.
#[derive(Clone, Copy, PartialEq)]
pub enum Default {
    None,
    MoreInfo,
    Toggle,
    /// Toggle when the entity can be toggled, else more-info (button card).
    ToggleOrInfo,
}

/// Domains a tap can toggle (HA's DOMAINS_TOGGLE plus what HomeCtrl's icon taps do).
pub fn can_toggle(id: &str) -> bool {
    matches!(id.split('.').next().unwrap_or(""), "light" | "switch" | "fan" | "input_boolean" | "automation" | "siren" | "humidifier" | "cover" | "lock" | "scene" | "script" | "button" | "input_button" | "media_player" | "valve" | "group" | "climate" | "water_heater" | "vacuum" | "lawn_mower")
}

/// The action configured under `key`, or the default one.
pub fn configured(cfg: &Value, key: &str, default: Default, entity: Option<&str>) -> Value {
    match &cfg[key] {
        Value::Object(_) => cfg[key].clone(),
        // `tap_action: toggle` (a bare word) appears in older configurations.
        Value::String(s) => json!({"action": s}),
        _ => match default {
            Default::None => json!({"action": "none"}),
            Default::MoreInfo => json!({"action": "more-info"}),
            Default::Toggle => json!({"action": "toggle"}),
            Default::ToggleOrInfo => json!({"action": if entity.is_some_and(can_toggle) { "toggle" } else { "more-info" }}),
        },
    }
}

fn kind(a: &Value) -> &str {
    a["action"].as_str().unwrap_or("none")
}

pub fn is_none(a: &Value) -> bool {
    kind(a) == "none"
}

/// Turns an entity on or off the way the dashboard's toggle does.
pub fn toggle(ctx: &Rc<Ctx>, id: &str) {
    let Some(e) = live::active().and_then(|c| c.entity(id)) else { return };
    match e.domain() {
        "climate" | "water_heater" | "vacuum" | "lawn_mower" | "group" => {
            let svc = if model::is_on(&e) || e.state == "on" { "turn_off" } else { "turn_on" };
            let d = if e.domain() == "group" { "homeassistant".to_string() } else { e.domain().to_string() };
            crate::ui::tile::act(&ctx.win, &e, &d, svc, json!({}));
        }
        _ if model::has_quick_action(&e) => crate::ui::tile::quick(&ctx.win, &e),
        _ => crate::ui::tile::act(&ctx.win, &e, "homeassistant", "toggle", json!({})),
    }
}

/// Opens a link: on the server for a path, else in the browser.
pub fn open_url(ctx: &Rc<Ctx>, url: &str) {
    open_link(&ctx.win, url);
}

/// Opens a link in the browser; a path is on the server.
pub fn open_link(win: &crate::ui::window::Window, url: &str) {
    let full = if url.starts_with('/') {
        match live::active().and_then(|c| c.session().current_base()) {
            Some(b) => b.join(url.trim_start_matches('/')).map(|u| u.to_string()).unwrap_or_default(),
            None => return,
        }
    } else {
        url.to_string()
    };
    if full.is_empty() {
        return;
    }
    let w = win.clone();
    gtk::UriLauncher::new(&full).launch(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        if r.is_err() {
            w.toast(t("Couldn't open the link"));
        }
    });
}

/// Performs a service call from an action (perform_action / service, data, target).
fn perform(ctx: &Rc<Ctx>, a: &Value, entity: Option<&str>) {
    let svc = a["perform_action"].as_str().or(a["service"].as_str()).unwrap_or("");
    let Some((domain, service)) = svc.split_once('.') else { return };
    let mut data = a["data"].clone();
    if data.is_null() {
        data = a["service_data"].clone();
    }
    if data.is_null() {
        data = json!({});
    }
    let mut target = a["target"].clone();
    // "entity_id: entity" means the card's own entity.
    for v in [&mut target, &mut data] {
        if v["entity_id"] == "entity" {
            if let Some(e) = entity {
                v["entity_id"] = json!(e);
            }
        }
    }
    let mut msg = json!({"type": "call_service", "domain": domain, "service": service, "service_data": data});
    if target.is_object() {
        msg["target"] = target;
    }
    let w = ctx.win.clone();
    rt::spawn_local(async move {
        let Some(c) = live::active() else { return };
        match c.call(msg).await {
            Ok(_) => crate::app::haptic("button-pressed"),
            Err(e) => w.toast(&e.message()),
        }
    });
}

/// Runs an action, asking first when it has a confirmation.
pub fn run(ctx: &Rc<Ctx>, a: &Value, entity: Option<&str>) {
    let entity = a["entity"].as_str().or(entity).map(str::to_owned);
    let conf = &a["confirmation"];
    let me = live::active().map(|c| c.user_id()).unwrap_or_default();
    let exempt = conf["exemptions"].as_array().is_some_and(|l| l.iter().any(|x| x["user"].as_str() == Some(me.as_str())));
    let ask = !is_none(a) && !exempt && (conf.as_bool() == Some(true) || conf.is_object());
    let go = {
        let (ctx, a, entity) = (ctx.clone(), a.clone(), entity.clone());
        move || do_run(&ctx, &a, entity.as_deref())
    };
    if ask {
        let text = conf["text"].as_str().map(str::to_owned).unwrap_or_else(|| match kind(a) {
            "toggle" => f("Toggle {name}?", &[("name", &entity.as_deref().and_then(|e| live::active().map(|c| c.name(e))).unwrap_or_default())]),
            _ => t("Are you sure?").to_string(),
        });
        crate::ui::widgets::confirm(&ctx.win, &text, None, t("Confirm"), false, go);
    } else {
        go();
    }
}

fn do_run(ctx: &Rc<Ctx>, a: &Value, entity: Option<&str>) {
    match kind(a) {
        "more-info" => {
            if let Some(e) = entity {
                if e.starts_with("camera.") {
                    crate::ui::camera::open(&ctx.win, e);
                } else {
                    crate::ui::detail::open(&ctx.win, e);
                }
            }
        }
        "toggle" => {
            if let Some(e) = entity {
                crate::app::haptic("button-pressed");
                toggle(ctx, e);
            }
        }
        "call-service" | "perform-action" => perform(ctx, a, entity),
        "navigate" => {
            if let Some(p) = a["navigation_path"].as_str() {
                (ctx.navigate)(p);
            }
        }
        "url" => {
            if let Some(u) = a["url_path"].as_str() {
                open_url(ctx, u);
            }
        }
        "assist" => ctx.win.select_tab("assist"),
        "none" => {}
        _ => ctx.win.toast(t("HomeCtrl can't do this action.")),
    }
}

/// Makes `w` react like a dashboard card: tap, hold (half a second) and double tap run the
/// configured actions. Returns whether a tap does anything (for the pointer and the feedback).
pub fn attach(ctx: &Rc<Ctx>, w: &impl IsA<gtk::Widget>, cfg: &Value, entity: Option<String>, tap_default: Default, hold_default: Default) -> bool {
    let tap = configured(cfg, "tap_action", tap_default, entity.as_deref());
    let hold = configured(cfg, "hold_action", hold_default, entity.as_deref());
    let double = configured(cfg, "double_tap_action", Default::None, entity.as_deref());
    if is_none(&tap) && is_none(&hold) && is_none(&double) {
        return false;
    }
    let w = w.upcast_ref::<gtk::Widget>();
    w.add_css_class("tappable");
    let held = Rc::new(Cell::new(false));
    if !is_none(&hold) {
        let lp = gtk::GestureLongPress::new();
        lp.set_delay_factor(1.0);
        let (ctx, hold, entity, held) = (ctx.clone(), hold.clone(), entity.clone(), held.clone());
        lp.connect_pressed(move |g, _, _| {
            held.set(true);
            g.set_state(gtk::EventSequenceState::Claimed);
            crate::app::haptic("button-pressed");
            run(&ctx, &hold, entity.as_deref());
        });
        w.add_controller(lp);
    }
    let click = gtk::GestureClick::new();
    let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    {
        let held = held.clone();
        click.connect_pressed(move |_, _, _, _| held.set(false));
    }
    let (ctx2, entity2) = (ctx.clone(), entity.clone());
    click.connect_released(move |g, n, _, _| {
        if held.replace(false) {
            return;
        }
        g.set_state(gtk::EventSequenceState::Claimed);
        if is_none(&double) {
            run(&ctx2, &tap, entity2.as_deref());
            return;
        }
        if n >= 2 {
            if let Some(id) = pending.take() {
                id.remove();
            }
            run(&ctx2, &double, entity2.as_deref());
            return;
        }
        // Wait a moment for a second tap.
        let (ctx3, tap3, e3, p3) = (ctx2.clone(), tap.clone(), entity2.clone(), pending.clone());
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            p3.set(None);
            run(&ctx3, &tap3, e3.as_deref());
        });
        if let Some(old) = pending.replace(Some(id)) {
            old.remove();
        }
    });
    w.add_controller(click);
    w.set_cursor_from_name(Some("pointer"));
    true
}
