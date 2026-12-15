// SPDX-License-Identifier: GPL-3.0-only
//! TV remotes:
//! - the Chromecast with Google TV remote card (schilea/ccwgtv-remote-card, MIT): the remote's
//!   body with its d-pad, back, Assistant, home, mute, YouTube, Netflix, power, input and volume
//!   buttons where the card draws them (its `scale`), each calling the service the card's
//!   configuration maps to it (`up: {domain, service, service_data}`, …);
//! - the universal remote card (Nerwyn/android-tv-card, Apache-2.0; `custom:android-tv-card` and
//!   `custom:universal-remote-card`): `rows` (and nested columns) of buttons, d-pad, circle pad,
//!   touchpad, volume slider, volume and navigation buttons, number pads and app shortcuts, with
//!   the platform's keys and apps (`platform`, Android TV by default), `custom_actions` to change
//!   or add elements, `remote_id`, `media_player_id`, `keyboard_id`, text and search input, hold
//!   to repeat, and haptics through feedbackd.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use super::super::cards::{frame, label};
use super::super::{Ctx, action, look};
use super::{rounded, service};
use crate::i18n::t;
use crate::live;
use crate::ui::widgets;

// ---------------------------------------------------------------- the Chromecast remote

struct Spot {
    name: &'static str,
    icon: &'static str,
    /// Centre (circles) or top left (volume), and the size, in px of the body.
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    class: &'static str,
}

/// Where the card draws each button for a body `bw` px wide (its canvas geometry).
fn ccw_spots(bw: f64) -> (f64, Vec<Spot>) {
    let bh = bw * 10.0 / 3.0;
    let (cx, cy) = (bw / 2.0, bh / 2.0);
    let mut v = vec![];
    let dy = cy - bh * 7.0 / 20.0;
    let r = bw * 17.0 / 120.0;
    for (name, icon, x, y) in [("up", "mdi:menu-up", cx, dy - bh * 9.0 / 100.0), ("down", "mdi:menu-down", cx, dy + bh * 9.0 / 100.0), ("left", "mdi:menu-left", cx - bw * 3.0 / 10.0, dy), ("right", "mdi:menu-right", cx + bw * 3.0 / 10.0, dy), ("select", "mdi:circle-small", cx, dy)] {
        v.push(Spot { name, icon, x, y, w: r * 2.0, h: r * 2.0, class: "dpad" });
    }
    let r = bw / 6.0;
    let y0 = cy - bh * 5.0 / 40.0;
    for (name, icon, x, y, class) in [
        ("back", "mdi:arrow-left", cx - bw / 4.0, y0, "key"),
        ("assistant", "mdi:google-assistant", cx + bw / 4.0, y0, "assistant"),
        ("home", "mdi:home", cx - bw / 4.0, y0 + bh / 8.0, "key"),
        ("volume_mute", "mdi:volume-off", cx + bw / 4.0, y0 + bh / 8.0, "key"),
        ("youtube", "mdi:youtube", cx - bw / 4.0, y0 + bh / 4.0, "key"),
        ("netflix", "mdi:netflix", cx + bw / 4.0, y0 + bh / 4.0, "key"),
    ] {
        v.push(Spot { name, icon, x, y, w: r * 2.0, h: r * 2.0, class });
    }
    let r = bw / 10.0;
    let yo = cy + bh * 11.0 / 50.0 + bh * 13.0 / 400.0;
    v.push(Spot { name: "power", icon: "mdi:power", x: cx - bw / 4.0, y: yo, w: r * 2.0, h: r * 2.0, class: "key" });
    v.push(Spot { name: "input", icon: "mdi:import", x: cx + bw / 4.0, y: yo, w: r * 2.0, h: r * 2.0, class: "key" });
    let (vw, vh, vy) = (bw / 3.0, bh * 3.0 / 80.0, cy + bh * 15.0 / 40.0);
    v.push(Spot { name: "volume_down", icon: "mdi:volume-minus", x: cx - vw / 2.0 - bw / 144.0, y: vy + vh / 2.0, w: vw, h: vh, class: "vol-left" });
    v.push(Spot { name: "volume_up", icon: "mdi:volume-plus", x: cx + vw / 2.0 + bw / 144.0, y: vy + vh / 2.0, w: vw, h: vh, class: "vol-right" });
    (bh, v)
}

fn draw_ccw_body(cr: &gtk::cairo::Context, bw: f64, bh: f64, dark: bool) {
    let (body, line) = if dark { ((0.16, 0.165, 0.18), (0.30, 0.31, 0.33)) } else { ((0.933, 0.933, 0.933), (0.80, 0.80, 0.80)) };
    let (cx, cy) = (bw / 2.0, bh / 2.0);
    cr.set_source_rgb(body.0, body.1, body.2);
    rounded(cr, 0.0, 0.0, bw, bh, bw * 11.0 / 24.0);
    let _ = cr.fill();
    cr.set_source_rgb(line.0, line.1, line.2);
    cr.set_line_width(2.0);
    let dy = cy - bh * 7.0 / 20.0;
    let dr = bw * 9.0 / 20.0;
    cr.new_sub_path();
    cr.arc(cx, dy, dr, 0.0, std::f64::consts::TAU);
    let _ = cr.stroke();
    cr.new_sub_path();
    cr.arc(cx, dy, dr / 3.0, 0.0, std::f64::consts::TAU);
    let _ = cr.stroke();
    let yo = cy + bh * 11.0 / 50.0;
    rounded(cr, cx - bw * 43.0 / 120.0, yo, bw * 43.0 / 60.0, bh * 13.0 / 200.0, bw / 6.0);
    let _ = cr.stroke();
}

/// The configured service for a button: `{domain, service, service_data}`.
fn ccw_press(ctx: &Rc<Ctx>, a: &Value) {
    let (Some(d), Some(s)) = (a["domain"].as_str(), a["service"].as_str()) else { return };
    let data = if a["service_data"].is_object() { a["service_data"].clone() } else { json!({}) };
    service(ctx, &format!("{d}.{s}"), data);
}

pub fn ccwgtv(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("ccw-card");
    if let Some(title) = cfg["title"].as_str().filter(|s| !s.is_empty()) {
        let l = gtk::Label::new(Some(title));
        l.add_css_class("ccw-title");
        l.set_halign(gtk::Align::Center);
        root.append(&l);
    }
    let scale = cfg["scale"].as_f64().unwrap_or(0.87).clamp(0.5, 1.5);
    let bw = 216.0 * scale;
    let (bh, spots) = ccw_spots(bw);
    let da = gtk::DrawingArea::builder().content_width(bw.round() as i32).content_height(bh.round() as i32).build();
    da.set_draw_func(move |_, cr, w, h| draw_ccw_body(cr, w as f64, h as f64, adw::StyleManager::default().is_dark()));
    let ov = gtk::Overlay::new();
    ov.set_child(Some(&da));
    ov.set_halign(gtk::Align::Center);
    ov.add_css_class("ccw-remote");
    // The body and buttons follow the theme (light: the card's own greys).
    let sm = adw::StyleManager::default();
    if sm.is_dark() {
        ov.add_css_class("dark");
    }
    {
        let ov2 = ov.downgrade();
        let da2 = da.downgrade();
        sm.connect_dark_notify(move |sm| {
            if let (Some(ov), Some(da)) = (ov2.upgrade(), da2.upgrade()) {
                if sm.is_dark() { ov.add_css_class("dark") } else { ov.remove_css_class("dark") }
                da.queue_draw();
            }
        });
    }
    for s in spots {
        let b = gtk::Button::builder().css_classes(["ccw-button", s.class]).build();
        if let Some(i) = look::mdi(s.icon) {
            let img = gtk::Image::builder().icon_name(i).pixel_size((s.h.min(s.w) * if s.class == "dpad" { 0.75 } else { 0.5 }).round() as i32).build();
            b.set_child(Some(&img));
        }
        b.update_property(&[gtk::accessible::Property::Label(&s.name.replace('_', " "))]);
        b.set_tooltip_text(Some(&s.name.replace('_', " ")));
        b.set_widget_name(&format!("{},{},{},{}", s.x - s.w / 2.0, s.y - s.h / 2.0, s.w, s.h));
        let a = cfg[s.name].clone();
        if a.is_object() {
            let ctx = ctx.clone();
            b.connect_clicked(move |_| ccw_press(&ctx, &a));
        } else {
            // Not mapped in the card's configuration: does nothing, as on Home Assistant.
            b.add_css_class("unmapped");
        }
        ov.add_overlay(&b);
    }
    ov.connect_get_child_position(|_, w| {
        let p: Vec<f64> = w.widget_name().split(',').filter_map(|x| x.parse().ok()).collect();
        let [x, y, ww, hh] = p[..] else { return None };
        Some(gtk::gdk::Rectangle::new(x.round() as i32, y.round() as i32, ww.round() as i32, hh.round() as i32))
    });
    root.append(&ov);
    root.upcast()
}

// ---------------------------------------------------------------- the universal remote

/// Android TV's keys (the card's defaultKeys): name, key, icon, repeats when held.
const ANDROID_KEYS: &[(&str, &str, &str, bool)] = &[
    ("power", "POWER", "mdi:power", false), ("home", "HOME", "mdi:home", false), ("back", "BACK", "mdi:keyboard-backspace", false), ("menu", "MENU", "mdi:menu", false),
    ("top_menu", "MEDIA_TOP_MENU", "mdi:backburger", false), ("settings", "SETTINGS", "mdi:cog", false), ("volume_up", "VOLUME_UP", "mdi:volume-high", true),
    ("volume_down", "VOLUME_DOWN", "mdi:volume-medium", true), ("volume_mute", "MUTE", "mdi:volume-low", false), ("up", "DPAD_UP", "mdi:chevron-up", true),
    ("down", "DPAD_DOWN", "mdi:chevron-down", true), ("left", "DPAD_LEFT", "mdi:chevron-left", true), ("right", "DPAD_RIGHT", "mdi:chevron-right", true),
    ("center", "DPAD_CENTER", "mdi:checkbox-blank-circle", false), ("play_pause", "MEDIA_PLAY_PAUSE", "mdi:play-pause", false), ("play", "MEDIA_PLAY", "mdi:play", false),
    ("pause", "MEDIA_PAUSE", "mdi:pause", false), ("rewind", "MEDIA_REWIND", "mdi:rewind", false), ("fast_forward", "MEDIA_FAST_FORWARD", "mdi:fast-forward", false),
    ("previous", "MEDIA_PREVIOUS", "mdi:skip-previous", false), ("next", "MEDIA_NEXT", "mdi:skip-next", false), ("stop", "MEDIA_STOP", "mdi:stop", false),
    ("record", "MEDIA_RECORD", "mdi:record", false), ("page_up", "PAGE_UP", "mdi:arrow-collapse-up", true), ("page_down", "PAGE_DOWN", "mdi:arrow-collapse-down", true),
    ("delete", "DEL", "mdi:backspace-outline", true), ("forward_delete", "FORWARD_DEL", "mdi:backspace-reverse-outline", true), ("enter", "ENTER", "mdi:keyboard-return", false),
    ("move_home", "MOVE_HOME", "mdi:page-first", false), ("move_end", "MOVE_END", "mdi:page-last", false), ("channel_up", "CHANNEL_UP", "mdi:arrow-up-circle", true),
    ("channel_down", "CHANNEL_DOWN", "mdi:arrow-down-circle", true), ("info", "INFO", "mdi:information-outline", false), ("guide", "GUIDE", "mdi:television-guide", false),
    ("captions", "CAPTIONS", "mdi:closed-caption", false), ("tv", "TV", "mdi:television-box", false), ("source", "TV_INPUT", "mdi:swap-horizontal", false),
("red", "PROG_RED", "", false), ("green", "PROG_GREEN", "", false), ("yellow", "PROG_YELLOW", "", false), ("blue", "PROG_BLUE", "", false),
    ("n0", "0", "", false), ("n1", "1", "", false), ("n2", "2", "", false), ("n3", "3", "", false), ("n4", "4", "", false), ("n5", "5", "", false), ("n6", "6", "", false), ("n7", "7", "", false), ("n8", "8", "", false), ("n9", "9", "", false),
];

/// App shortcuts (the card's defaultSources for Android TV): name, deep link or package, icon.
const ANDROID_SOURCES: &[(&str, &str, &str)] = &[
    ("youtube", "https://www.youtube.com", "mdi:youtube"), ("youtubetv", "https://tv.youtube.com", "mdi:youtube-tv"), ("netflix", "com.netflix.ninja", "mdi:netflix"),
    ("spotify", "spotify://", "mdi:spotify"), ("plex", "plex://", "mdi:plex"), ("twitch", "twitch://home", "mdi:twitch"), ("kodi", "org.xbmc.kodi", "mdi:kodi"),
    ("disney", "https://www.disneyplus.com", ""), ("primevideo", "https://app.primevideo.com", ""), ("max", "https://play.max.com", ""), ("hulu", "hulu://", ""),
    ("appletv", "https://tv.apple.com", "mdi:apple"), ("jellyfin", "org.jellyfin.androidtv", ""), ("vlc", "vlc://", ""), ("crunchyroll", "crunchyroll://", ""),
    ("paramount", "pplus://", ""), ("peacock", "https://www.peacocktv.com", ""), ("tubi", "tubitv://", ""), ("steam", "steam://", ""), ("viaplay", "viaplay://", ""),
    ("videoland", "videoland://", ""), ("npostart", "nl.uitzendinggemist", ""), ("skyshowtime", "skyshowtime://", ""), ("dazn", "https://open.dazn.com/", ""),
];

#[derive(Clone)]
struct Remote {
    ctx: Rc<Ctx>,
    platform: String,
    remote_id: Option<String>,
    media_player_id: Option<String>,
    keyboard_id: Option<String>,
    custom: Vec<Value>,
    haptics: bool,
    repeat_delay: u64,
    hold_time: u64,
}

impl Remote {
    fn tick(&self) {
        if self.haptics {
            crate::app::haptic("button-pressed");
        }
    }

    /// An element's configuration: the card's custom action of that name over the platform's.
    fn element(&self, name: &str) -> Value {
        let custom = self.custom.iter().find(|c| c["name"].as_str() == Some(name)).cloned();
        let default = ANDROID_KEYS.iter().find(|k| k.0 == name).map(|(n, k, i, rep)| {
            let mut v = json!({"name": n, "icon": i, "tap_action": {"action": "key", "key": k}});
            if *rep {
                v["hold_action"] = json!({"action": "repeat"});
            }
            if i.is_empty() {
                v["label"] = json!(n.trim_start_matches('n').to_uppercase());
            }
            v
        }).or_else(|| ANDROID_SOURCES.iter().find(|s| s.0 == name).map(|(n, src, i)| {
            let mut v = json!({"name": n, "icon": i, "tap_action": {"action": "source", "source": src}});
            if i.is_empty() {
                v["label"] = json!(n);
            }
            v
        })).or_else(|| match name {
            "slider" => Some(json!({"type": "slider", "name": "slider", "range": [0, 1], "step": 0.01, "value_attribute": "volume_level"})),
            "touchpad" => Some(json!({"type": "touchpad", "name": "touchpad", "tap_action": {"action": "key", "key": "DPAD_CENTER"}})),
            "circlepad" => Some(json!({"type": "circlepad", "name": "circlepad", "tap_action": {"action": "key", "key": "DPAD_CENTER"}})),
            "keyboard" => Some(json!({"name": "keyboard", "icon": "mdi:keyboard", "tap_action": {"action": "keyboard"}})),
            "textbox" => Some(json!({"name": "textbox", "icon": "mdi:text-box-outline", "tap_action": {"action": "textbox"}})),
            "search" => Some(json!({"name": "search", "icon": "mdi:magnify", "tap_action": {"action": "search"}})),
            _ => None,
        });
        match (custom, default) {
            (Some(mut c), Some(d)) => {
                // A custom action of a known name keeps what it doesn't say.
                if let (Some(co), Some(dobj)) = (c.as_object_mut(), d.as_object()) {
                    for (k, v) in dobj {
                        co.entry(k.clone()).or_insert(v.clone());
                    }
                }
                c
            }
            (Some(c), None) => c,
            (None, Some(d)) => d,
            (None, None) => json!({"name": name, "label": name}),
        }
    }

    fn key(&self, key: &str, held: bool) {
        let Some(remote) = self.remote_id.clone().or(self.media_player_id.clone()) else { return };
        match self.platform.as_str() {
            "Kodi" => service(&self.ctx, "kodi.call_method", json!({"entity_id": remote, "method": "Input.ExecuteAction", "action": key})),
            "LG webOS" => service(&self.ctx, "webostv.button", json!({"entity_id": self.media_player_id.clone().unwrap_or(remote), "button": key})),
            _ => {
                let mut data = json!({"entity_id": remote, "command": key});
                if held {
                    data["hold_secs"] = json!(1);
                }
                service(&self.ctx, "remote.send_command", data);
            }
        }
    }

    fn source(&self, src: &str) {
        match self.platform.as_str() {
            "Fire TV" | "Roku" | "Apple TV" | "Samsung TV" | "LG webOS" => {
                service(&self.ctx, "media_player.select_source", json!({"entity_id": self.media_player_id, "source": src}));
            }
            "Sony BRAVIA" => service(&self.ctx, "media_player.play_media", json!({"entity_id": self.media_player_id, "media_content_id": src, "media_content_type": "app"})),
            "Kodi" => service(&self.ctx, "kodi.call_method", json!({"entity_id": self.media_player_id, "method": "Addons.ExecuteAddon", "addonid": src})),
            _ => service(&self.ctx, "remote.turn_on", json!({"entity_id": self.remote_id, "activity": src})),
        }
    }

    /// Text typed on the phone, sent to the TV (keyboard, textbox) or searched for (search).
    fn type_text(&self, kind: &str) {
        let me = self.clone();
        let kind: &'static str = if kind == "search" { "search" } else { "text" };
        let title = match kind {
            "search" => t("Search"),
            _ => t("Type on the TV"),
        };
        widgets::ask_text(&self.ctx.win, title, None, "", if kind == "search" { t("Search") } else { t("Send") }, move |text| {
            if text.is_empty() {
                return;
            }
            let target = me.keyboard_id.clone().or(me.remote_id.clone());
            let Some(target) = target else { return };
            let adb = me.keyboard_id.as_deref().is_some_and(|k| k.starts_with("media_player."));
            let (svc, cmd) = match (kind, adb) {
                ("search", true) => ("androidtv.adb_command", format!("am start -a \"android.search.action.GLOBAL_SEARCH\" --es query \"{text}\"")),
                (_, true) => ("androidtv.adb_command", format!("input text \"{text}\"")),
                ("search", false) => {
                    me.key("SEARCH", false);
                    ("remote.send_command", format!("text:{text}"))
                }
                _ => ("remote.send_command", format!("text:{text}")),
            };
            let field = if adb { "command" } else { "command" };
            service(&me.ctx, svc, json!({"entity_id": target, field: cmd}));
        });
    }

    /// Runs an element's action ("key", "source", "keyboard", or any dashboard action).
    fn run(&self, a: &Value, held: bool) {
        match a["action"].as_str().unwrap_or("none") {
            "key" => self.key(a["key"].as_str().unwrap_or(""), held),
            "source" => self.source(a["source"].as_str().unwrap_or("")),
            "keyboard" | "textbox" | "search" => self.type_text(a["action"].as_str().unwrap_or("")),
            "repeat" | "none" => {}
            _ => {
                let mut a = a.clone();
                // Elements act on the card's remote or media player when they don't say.
                if a["target"].is_null() && a["data"]["entity_id"].is_null()
                    && let Some(id) = self.remote_id.clone().or(self.media_player_id.clone()) {
                        a["target"] = json!({"entity_id": id});
                    }
                action::run(&self.ctx, &a, self.remote_id.as_deref());
            }
        }
    }

    /// Tap, double tap and hold (with repeat) on a widget, as the card's buttons do them.
    fn attach(&self, w: &impl IsA<gtk::Widget>, el: &Value) {
        let tap = el["tap_action"].clone();
        let hold = el["hold_action"].clone();
        let double = el["double_tap_action"].clone();
        let me = self.clone();
        let held = Rc::new(Cell::new(false));
        let repeat: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
        let lp = gtk::GestureLongPress::new();
        lp.set_delay_factor(self.hold_time as f64 / 500.0);
        {
            let (me, hold, tap, held, repeat) = (me.clone(), hold.clone(), tap.clone(), held.clone(), repeat.clone());
            lp.connect_pressed(move |g, _, _| {
                held.set(true);
                g.set_state(gtk::EventSequenceState::Claimed);
                me.tick();
                if hold["action"] == "repeat" {
                    // The tap again and again while held.
                    me.run(&tap, false);
                    let (me2, tap2) = (me.clone(), tap.clone());
                    let id = glib::timeout_add_local(std::time::Duration::from_millis(me.repeat_delay.max(50)), move || {
                        me2.run(&tap2, false);
                        glib::ControlFlow::Continue
                    });
                    repeat.replace(Some(id));
                } else if hold.is_object() {
                    me.run(&hold, true);
                } else if tap["action"] == "key" {
                    // Held without a hold action: the key held (Android TV's long press).
                    me.run(&tap, true);
                }
            });
        }
        {
            let repeat = repeat.clone();
            lp.connect_end(move |_, _| {
                if let Some(id) = repeat.take() {
                    id.remove();
                }
            });
        }
        let stop = repeat.clone();
        lp.connect_cancelled(move |_| {
            if let Some(id) = stop.take() {
                id.remove();
            }
        });
        w.add_controller(lp);
        let click = gtk::GestureClick::new();
        {
            let held = held.clone();
            click.connect_pressed(move |_, _, _, _| held.set(false));
        }
        let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
        click.connect_released(move |g, n, _, _| {
            if held.replace(false) {
                return;
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            if !double.is_object() {
                me.tick();
                me.run(&tap, false);
                return;
            }
            if n >= 2 {
                if let Some(id) = pending.take() {
                    id.remove();
                }
                me.tick();
                me.run(&double, false);
                return;
            }
            let (me2, tap2, p2) = (me.clone(), tap.clone(), pending.clone());
            pending.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                p2.set(None);
                me2.tick();
                me2.run(&tap2, false);
            })));
        });
        w.add_controller(click);
        w.set_cursor_from_name(Some("pointer"));
    }

    fn button(&self, name: &str) -> gtk::Widget {
        let el = self.element(name);
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.add_css_class("remote-button");
        b.set_halign(gtk::Align::Center);
        b.set_valign(gtk::Align::Center);
        let icon = el["icon"].as_str().and_then(look::mdi);
        match icon {
            Some(i) => b.append(&gtk::Image::builder().icon_name(i).pixel_size(24).halign(gtk::Align::Center).valign(gtk::Align::Center).vexpand(true).build()),
            None => {
                let text = el["label"].as_str().unwrap_or(name).to_string();
                let l = gtk::Label::builder().label(&text).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(6).vexpand(true).build();
                if ["red", "green", "yellow", "blue"].contains(&name) {
                    b.add_css_class(&format!("colour-{name}"));
                    l.set_label("");
                }
                b.append(&l);
            }
        }
        let tip = el["label"].as_str().unwrap_or(name).replace('_', " ");
        b.set_tooltip_text(Some(&tip));
        b.set_accessible_role(gtk::AccessibleRole::Button);
        b.update_property(&[gtk::accessible::Property::Label(&tip)]);
        self.attach(&b, &el);
        b.upcast()
    }

    fn pad(&self, names: [&str; 9]) -> gtk::Widget {
        let g = gtk::Grid::builder().row_spacing(4).column_spacing(4).halign(gtk::Align::Center).build();
        g.add_css_class("remote-pad");
        for (i, n) in names.iter().enumerate() {
            let w: gtk::Widget = if n.is_empty() { gtk::Box::new(gtk::Orientation::Horizontal, 0).upcast() } else { self.button(n) };
            w.set_size_request(48, 48);
            g.attach(&w, (i % 3) as i32, (i / 3) as i32, 1, 1);
        }
        g.upcast()
    }

    /// The touchpad: a swipe sends the direction, a tap the centre (and holds repeat).
    fn touchpad(&self, name: &str) -> gtk::Widget {
        let el = self.element(name);
        let pad = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pad.add_css_class("remote-touchpad");
        pad.set_hexpand(true);
        pad.set_size_request(-1, 200);
        let hint = label(t("Swipe to move, tap to select"), &["meta"]);
        hint.set_halign(gtk::Align::Center);
        hint.set_valign(gtk::Align::Center);
        hint.set_vexpand(true);
        pad.append(&hint);
        let me = self.clone();
        let drag = gtk::GestureDrag::new();
        let moved = Rc::new(Cell::new(false));
        {
            let moved = moved.clone();
            drag.connect_drag_begin(move |_, _, _| moved.set(false));
        }
        {
            let (me, el, moved) = (me.clone(), el.clone(), moved.clone());
            drag.connect_drag_update(move |g, dx, dy| {
                if moved.get() || dx.abs().max(dy.abs()) < 16.0 {
                    return;
                }
                moved.set(true);
                let dir = if dx.abs() > dy.abs() { if dx > 0.0 { "right" } else { "left" } } else if dy > 0.0 { "down" } else { "up" };
                let a = if el[dir]["tap_action"].is_object() { el[dir]["tap_action"].clone() } else { me.element(dir)["tap_action"].clone() };
                me.tick();
                me.run(&a, false);
                g.set_state(gtk::EventSequenceState::Claimed);
            });
        }
        {
            let (me, el, moved) = (me.clone(), el.clone(), moved.clone());
            drag.connect_drag_end(move |_, dx, dy| {
                if !moved.get() && dx.abs() < 8.0 && dy.abs() < 8.0 {
                    me.tick();
                    me.run(&el["tap_action"], false);
                }
            });
        }
        pad.add_controller(drag);
        pad.upcast()
    }

    /// The circle pad: four directions around a centre button.
    fn circlepad(&self, name: &str) -> gtk::Widget {
        let el = self.element(name);
        let g = gtk::Grid::builder().row_spacing(0).column_spacing(0).halign(gtk::Align::Center).build();
        g.add_css_class("remote-circlepad");
        for (dir, x, y, icon) in [("up", 1, 0, "mdi:chevron-up"), ("left", 0, 1, "mdi:chevron-left"), ("right", 2, 1, "mdi:chevron-right"), ("down", 1, 2, "mdi:chevron-down")] {
            let mut d = self.element(dir);
            if el[dir].is_object() {
                d = el[dir].clone();
            }
            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            b.add_css_class("remote-button");
            b.add_css_class("flat");
            if let Some(i) = look::mdi(d["icon"].as_str().unwrap_or(icon)) {
                b.append(&gtk::Image::builder().icon_name(i).pixel_size(28).vexpand(true).build());
            }
            b.set_size_request(64, 64);
            self.attach(&b, &d);
            g.attach(&b, x, y, 1, 1);
        }
        let centre = gtk::Box::new(gtk::Orientation::Vertical, 0);
        centre.add_css_class("remote-button");
        centre.add_css_class("centre");
        centre.set_size_request(64, 64);
        let mut c = el.clone();
        if !c["tap_action"].is_object() {
            c["tap_action"] = json!({"action": "key", "key": "DPAD_CENTER"});
        }
        self.attach(&centre, &c);
        g.attach(&centre, 1, 1, 1, 1);
        g.upcast()
    }

    /// The volume slider of the media player (or another entity and attribute).
    fn slider(&self, name: &str) -> gtk::Widget {
        let el = self.element(name);
        let id = el["entity_id"].as_str().map(str::to_owned).or(self.media_player_id.clone());
        let range = el["range"].as_array().map(|r| (r.first().and_then(Value::as_f64).unwrap_or(0.0), r.get(1).and_then(Value::as_f64).unwrap_or(1.0))).unwrap_or((0.0, 1.0));
        let step = el["step"].as_f64().unwrap_or((range.1 - range.0) / 100.0).max(0.0001);
        let attr = el["value_attribute"].as_str().unwrap_or("volume_level").to_string();
        let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, range.0, range.1, step);
        s.set_hexpand(true);
        s.set_draw_value(false);
        s.add_css_class("ha-slider");
        s.add_css_class("remote-slider");
        let Some(id) = id else { return s.upcast() };
        let touched = Rc::new(Cell::new(0i64));
        {
            let (s2, id2, attr2, touched2) = (s.clone(), id.clone(), attr.clone(), touched.clone());
            super::super::follow(&s, vec![id.clone()], move || {
                if glib::monotonic_time() - touched2.get() < 2_000_000 {
                    return;
                }
                if let Some(e) = live::active().and_then(|c| c.entity(&id2)) {
                    let v = if attr2 == "state" { e.state.parse().ok() } else { e.attr_f64(&attr2) };
                    if let Some(v) = v {
                        s2.set_value(v);
                    }
                }
            });
        }
        let me = self.clone();
        let planned: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
        s.connect_change_value(move |_, _, v| {
            touched.set(glib::monotonic_time());
            if let Some(p) = planned.take() {
                p.remove();
            }
            let (me, el, id, p2) = (me.clone(), el.clone(), id.clone(), planned.clone());
            planned.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                p2.set(None);
                if el["tap_action"].is_object() && el["tap_action"]["action"] != "none" && el["tap_action"]["perform_action"] != "media_player.volume_set" {
                    let text = serde_json::to_string(&el["tap_action"]).unwrap_or_default().replace("{{ value | float }}", &v.to_string()).replace("{{ value }}", &v.to_string());
                    if let Ok(a) = serde_json::from_str::<Value>(&text) {
                        me.run(&a, false);
                    }
                } else {
                    service(&me.ctx, "media_player.volume_set", json!({"entity_id": id, "volume_level": (v * 100.0).round() / 100.0}));
                }
            })));
            glib::Propagation::Proceed
        });
        s.upcast()
    }

    fn element_widget(&self, name: &str) -> Vec<gtk::Widget> {
        match name {
            "volume_buttons" => vec![self.button("volume_down"), self.button("volume_mute"), self.button("volume_up")],
            "navigation_buttons" | "dpad" => vec![self.pad(["", "up", "", "left", "center", "right", "", "down", ""])],
            "numpad" => vec![self.pad(["n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9"])],
            "dialpad" => vec![self.pad(["n7", "n8", "n9", "n4", "n5", "n6", "n1", "n2", "n3"])],
            "xpad" => vec![self.pad(["", "y", "", "x", "", "b", "", "a", ""])],
            "npad" => vec![self.pad(["", "x", "", "y", "", "a", "", "b", ""])],
            _ => {
                let el = self.element(name);
                match el["type"].as_str().unwrap_or("button") {
                    "slider" => vec![self.slider(name)],
                    "touchpad" | "dragpad" => vec![self.touchpad(name)],
                    "circlepad" => vec![self.circlepad(name)],
                    _ => vec![self.button(name)],
                }
            }
        }
    }

    /// A row (or, nested, a column) of elements, spread evenly like the card's flex rows.
    fn build(&self, row: &Value, column: bool) -> gtk::Widget {
        let b = gtk::Box::new(if column { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, 6);
        b.add_css_class(if column { "remote-column" } else { "remote-row" });
        b.set_homogeneous(false);
        let items: Vec<Value> = match row {
            Value::String(_) => vec![row.clone()],
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        for it in items {
            let ws: Vec<gtk::Widget> = match &it {
                Value::Array(_) => vec![self.build(&it, !column)],
                Value::String(n) => {
                    let mut v = self.element_widget(n);
                    if column && n == "volume_buttons" {
                        v.reverse();
                    }
                    v
                }
                _ => vec![],
            };
            for w in ws {
                w.set_hexpand(true);
                b.append(&w);
            }
        }
        b.upcast()
    }
}

pub fn universal(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let root = frame();
    root.add_css_class("remote-card");
    if let Some(title) = cfg["title"].as_str().filter(|s| !s.is_empty()) {
        root.append(&label(title, &["card-title", "ha-card-header-small"]));
    }
    let r = Remote {
        ctx: ctx.clone(),
        platform: cfg["platform"].as_str().unwrap_or("Android TV").to_string(),
        remote_id: cfg["remote_id"].as_str().map(str::to_owned),
        media_player_id: cfg["media_player_id"].as_str().map(str::to_owned),
        keyboard_id: cfg["keyboard_id"].as_str().map(str::to_owned),
        custom: cfg["custom_actions"].as_array().cloned().unwrap_or_default(),
        haptics: cfg["haptics"].as_bool().unwrap_or(true),
        repeat_delay: cfg["repeat_delay"].as_u64().unwrap_or(100),
        hold_time: cfg["hold_time"].as_u64().unwrap_or(500),
    };
    // The card's stub layout when it has no rows.
    let rows = cfg["rows"].as_array().cloned().filter(|r| !r.is_empty()).unwrap_or_else(|| {
        vec![json!(["back", "power", "home", "menu"]), json!(["touchpad", ["volume_buttons"]]), json!(["rewind", "previous", "play_pause", "next", "fast_forward"])]
    });
    for row in &rows {
        root.append(&r.build(row, false));
    }
    root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ccw_geometry() {
        let (h, spots) = ccw_spots(216.0);
        assert!((h - 720.0).abs() < 0.01);
        let up = spots.iter().find(|s| s.name == "up").unwrap();
        assert!((up.x - 108.0).abs() < 0.01 && (up.y - (360.0 - 252.0 - 64.8)).abs() < 0.01);
        assert_eq!(spots.len(), 15);
    }
}
