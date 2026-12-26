// SPDX-License-Identifier: GPL-3.0-only
//! The background part (Android: the companion app's notification and sensor services), all opt-in
//! per server: Home Assistant's persistent notifications and events of chosen types as phone
//! notifications, this phone as a notify target (notify.mobile_app_<name>, pushed over the
//! WebSocket's push channel), and the battery sensors reported through the mobile app webhook.
//! With any of it on, HomeCtrl keeps running with the window closed and starts at login
//! (--background, an XDG autostart entry).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};

use crate::api::{self, ApiError};
use crate::data::{lock, prefs, servers};
use crate::i18n::t;
use crate::live::{self, Change, Conn};
use crate::rt;
use crate::sensors;

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static HELD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    /// Subscriptions made for notifications, per server (to drop when settings change).
    static SUBS: RefCell<HashMap<String, Vec<u64>>> = RefCell::new(HashMap::new());
    static SENSOR_TIMERS: RefCell<HashMap<String, glib::SourceId>> = RefCell::new(HashMap::new());
    static BATTERY: RefCell<Option<(gio::DBusProxy, sensors::Battery, i64)>> = const { RefCell::new(None) };
    static SEEN: RefCell<Option<HashMap<String, HashSet<String>>>> = const { RefCell::new(None) };
    static BUTTONS: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What this process put on screen (a test instance takes it all away when it stops).
    static POSTED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn app() -> Option<adw::Application> {
    APP.with(|a| a.borrow().clone())
}

fn seen_path() -> std::path::PathBuf {
    glib::user_data_dir().join(prefs::folder()).join("notified.json")
}

fn with_seen<T>(f: impl FnOnce(&mut HashMap<String, HashSet<String>>) -> T) -> T {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let map = s.get_or_insert_with(|| crate::intact::load(&seen_path()));
        f(map)
    })
}

fn save_seen() {
    with_seen(|m| {
        if let Ok(j) = serde_json::to_vec(m) {
            let _ = crate::intact::write(&seen_path(), &j);
        }
    });
}

// ---------- The buttons on the notifications that show ----------

/// Any program on the bus can call an action of the app: "push-action" takes only what stands on a button of a
/// notification HomeCtrl showed. Kept in a file, because a notification outlives the program (not a restart of
/// the phone: the list of an earlier one is empty).
type Buttons = Vec<(String, Vec<String>)>;
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Shown {
    boot: String,
    buttons: Buttons,
}
impl Shown {
    fn since(self, boot: String) -> Self {
        let buttons = if self.boot == boot { self.buttons } else { vec![] };
        Shown { boot, buttons }
    }
}
const MAX_KEPT: usize = 100;

fn buttons_path() -> std::path::PathBuf {
    glib::user_data_dir().join(prefs::folder()).join("buttons.json")
}

fn with_buttons<T>(f: impl FnOnce(&mut Shown) -> T) -> T {
    BUTTONS.with(|s| {
        f(s.borrow_mut().get_or_insert_with(|| crate::intact::load::<Shown>(&buttons_path()).since(lock::boot_id())))
    })
}

/// Notification `id` now shows these buttons (none: it's gone). False: nothing changed.
fn set_buttons(all: &mut Buttons, id: &str, targets: Vec<String>) -> bool {
    let before = all.len();
    all.retain(|(k, _)| k != id);
    let changed = all.len() != before || !targets.is_empty();
    if !targets.is_empty() {
        all.push((id.to_string(), targets));
        let over = all.len().saturating_sub(MAX_KEPT);
        all.drain(..over);
    }
    changed
}

/// The notification with this button, and what it says: server, tag and action ("server|tag|action"; a tag can
/// have a "|" of its own, so where it ends is known from the notification).
fn find_button(all: &Buttons, target: &str) -> Option<(String, [String; 3])> {
    let (sid, rest) = target.split_once('|')?;
    all.iter().rev().filter(|(_, t)| t.iter().any(|x| x == target)).find_map(|(id, _)| {
        let tag = id.strip_prefix("push-")?.strip_prefix(sid)?.strip_prefix('-')?;
        let action = rest.strip_prefix(tag)?.strip_prefix('|')?;
        Some((id.clone(), [sid, tag, action].map(String::from)))
    })
}

/// The notifications with buttons that came from this server.
fn from_server(all: &Buttons, sid: &str) -> Vec<String> {
    let start = format!("push-{sid}-");
    all.iter().filter(|(id, _)| id.starts_with(&start)).map(|(id, _)| id.clone()).collect()
}

fn keep_buttons(id: &str, targets: Vec<String>) {
    if with_buttons(|b| set_buttons(&mut b.buttons, id, targets))
        && let Ok(j) = with_buttons(|b| serde_json::to_vec(b))
    {
        let _ = crate::intact::write(&buttons_path(), &j);
    }
}

/// The only links a notification's button opens.
pub fn is_web(uri: &str) -> bool {
    let u = uri.to_ascii_lowercase();
    u.starts_with("https://") || u.starts_with("http://")
}

/// Names and messages stay off the lock screen while the app lock is on (when chosen).
fn private() -> bool {
    lock::enabled() && prefs::load().private_notifications
}

struct Post {
    id: String,
    title: String,
    body: String,
    high: bool,
    open: String,
    buttons: Vec<(String, String, String)>,
}

fn send(p: &Post) {
    let Some(app) = app() else { return };
    crate::debug(&format!("notify: post {}", p.id));
    let (title, body) = if private() { ("HomeCtrl".to_string(), t("New notification from Home Assistant").to_string()) } else { (p.title.clone(), p.body.clone()) };
    let n = gio::Notification::new(&title);
    if !body.is_empty() {
        n.set_body(Some(&body));
    }
    n.set_priority(if p.high { gio::NotificationPriority::High } else { gio::NotificationPriority::Normal });
    n.set_icon(&gio::ThemedIcon::new(crate::APP_ICON));
    n.set_default_action_and_target_value("app.open", Some(&p.open.to_variant()));
    let mut shown = vec![];
    if !private() {
        for (label, action, target) in &p.buttons {
            n.add_button_with_target_value(label, action, Some(&target.to_variant()));
            if action == "app.push-action" {
                shown.push(target.clone());
            }
        }
    }
    keep_buttons(&p.id, shown);
    app.send_notification(Some(&p.id), &n);
    POSTED.with(|x| x.borrow_mut().insert(p.id.clone()));
}

fn withdraw(id: &str) {
    if let Some(app) = app() {
        app.withdraw_notification(id);
    }
    POSTED.with(|x| x.borrow_mut().remove(id));
    keep_buttons(id, vec![]);
}

// ---------------------------------------------------------------- persistent notifications

fn on_persistent(server_id: &str) {
    let Some(s) = servers::get(server_id) else { return };
    let Some(c) = live::conn(server_id) else { return };
    let current: Vec<(String, Value)> = c.notifications.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let ids: HashSet<String> = current.iter().map(|(k, _)| k.clone()).collect();
    let (new, gone) = with_seen(|m| {
        // The first time: what's there already counts as seen (only new ones become notifications).
        if !m.contains_key(server_id) {
            m.insert(server_id.to_string(), ids.clone());
            return (vec![], vec![]);
        }
        let seen = m.entry(server_id.to_string()).or_default();
        let new: Vec<_> = current.iter().filter(|(k, _)| !seen.contains(k)).cloned().collect();
        let gone: Vec<String> = seen.iter().filter(|k| !ids.contains(*k)).cloned().collect();
        *seen = ids.clone();
        (new, gone)
    });
    save_seen();
    for g in gone {
        withdraw(&format!("pn-{server_id}-{g}"));
    }
    if !s.notify_persistent {
        return;
    }
    for (id, v) in new {
        let title = v["title"].as_str().filter(|x| !x.is_empty()).map(str::to_owned).unwrap_or_else(|| s.title());
        send(&Post {
            id: format!("pn-{server_id}-{id}"),
            title,
            body: v["message"].as_str().unwrap_or("").to_string(),
            high: false,
            open: format!("notifications/{server_id}"),
            buttons: vec![(t("Dismiss").to_string(), "app.dismiss".into(), format!("{server_id}|{id}"))],
        });
    }
}

/// "Dismiss" on a notification: dismisses it in Home Assistant too.
pub fn dismiss(target: &str) {
    let Some((sid, nid)) = target.split_once('|') else { return };
    withdraw(&format!("pn-{sid}-{nid}"));
    let Some(c) = live::conn(sid) else { return };
    let nid = nid.to_string();
    rt::spawn_local(async move {
        let _ = c.service("persistent_notification", "dismiss", None, json!({"notification_id": nid})).await;
    });
}

// ---------------------------------------------------------------- events and pushes

fn on_event(server_id: &str, ev: &Value) {
    let kind = ev["event_type"].as_str().unwrap_or("event");
    let data = &ev["data"];
    let title = data["title"].as_str().map(str::to_owned).unwrap_or_else(|| kind.to_string());
    let body = match data["message"].as_str() {
        Some(m) => m.to_string(),
        None => data
            .as_object()
            .map(|o| o.iter().map(|(k, v)| format!("{k}: {}", v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default(),
    };
    let n = glib::random_int();
    send(&Post { id: format!("ev-{server_id}-{n}"), title, body, high: false, open: "home".into(), buttons: vec![] });
}

fn on_push(server_id: &str, webhook_id: &str, c: &Rc<Conn>, ev: &Value) {
    let msg = ev["message"].as_str().unwrap_or("");
    let data = &ev["data"];
    let tag = data["tag"].as_str().map(str::to_owned).unwrap_or_else(|| format!("{}", glib::random_int()));
    let id = format!("push-{server_id}-{tag}");
    if let Some(confirm) = ev["hass_confirm_id"].as_str() {
        let (c, w, confirm) = (c.clone(), webhook_id.to_string(), confirm.to_string());
        rt::spawn_local(async move {
            let _ = c.call(json!({"type": "mobile_app/push_notification_confirm", "webhook_id": w, "confirm_id": confirm})).await;
        });
    }
    match msg {
        "clear_notification" => {
            withdraw(&id);
            return;
        }
        // Commands for Android phones have no meaning here.
        m if m.starts_with("command_") || m == "request_location_update" || m == "remove_channel" => return,
        _ => {}
    }
    let mut buttons = vec![];
    for a in data["actions"].as_array().into_iter().flatten().take(3) {
        let title = a["title"].as_str().unwrap_or("").to_string();
        let action = a["action"].as_str().unwrap_or("").to_string();
        if title.is_empty() || action.is_empty() {
            continue;
        }
        match a["uri"].as_str() {
            Some(u) if is_web(u) => buttons.push((title, "app.open-uri".to_string(), u.to_string())),
            _ => buttons.push((title, "app.push-action".to_string(), format!("{server_id}|{tag}|{action}"))),
        }
    }
    let title = ev["title"].as_str().filter(|x| !x.is_empty()).map(str::to_owned).unwrap_or_else(|| servers::get(server_id).map(|s| s.title()).unwrap_or_else(|| "Home Assistant".into()));
    let high = data["priority"].as_str() == Some("high") || data["ttl"].as_i64() == Some(0) || data["push"]["interruption-level"].as_str() == Some("critical");
    let open = match data["url"].as_str().or(data["clickAction"].as_str()) {
        Some(u) if u.starts_with("entityId:") => format!("entity/{}", &u[9..]),
        _ => "home".into(),
    };
    send(&Post { id, title, body: msg.to_string(), high, open, buttons });
}

/// A button on a pushed notification: Home Assistant gets a mobile_app_notification_action event.
pub fn push_action(target: &str) {
    let Some((id, [sid, tag, action])) = with_buttons(|b| find_button(&b.buttons, target)) else { return };
    withdraw(&id);
    rt::spawn_local(async move {
        let Some(reg) = servers::registration(&sid) else { return };
        let Some(session) = api::session(&sid) else { return };
        let data = json!({"event_type": "mobile_app_notification_action", "event_data": {"action": action, "tag": tag}});
        let _ = rt::run(async move { api::ha::webhook(&session, &reg, "fire_event", data).await }).await;
    });
}

fn on_connected(c: &Rc<Conn>) {
    let id = c.server_id.clone();
    let Some(s) = servers::get(&id) else { return };
    let mut subs = vec![];
    for et in s.notify_events.iter().filter(|e| !e.trim().is_empty()) {
        let sid = id.clone();
        if let Some(n) = c.subscribe(json!({"type": "subscribe_events", "event_type": et.trim()}), move |ev| on_event(&sid, ev)) {
            subs.push(n);
        }
    }
    if s.notify_target
        && let Some(reg) = servers::registration(&id) {
            let (sid, w, cw) = (id.clone(), reg.webhook_id.clone(), Rc::downgrade(c));
            if let Some(n) = c.subscribe(json!({"type": "mobile_app/push_notification_channel", "webhook_id": reg.webhook_id, "support_confirm": true}), move |ev| {
                if let Some(c) = cw.upgrade() {
                    on_push(&sid, &w, &c, ev);
                }
            }) {
                subs.push(n);
            }
        }
    SUBS.with(|m| m.borrow_mut().insert(id.clone(), subs));
    if s.report_sensors {
        report(&id, true);
    }
}

/// Drops and makes again the subscriptions of server `id` (its settings changed).
fn resubscribe(id: &str) {
    let Some(c) = live::conn(id) else { return };
    for n in SUBS.with(|m| m.borrow_mut().remove(id)).unwrap_or_default() {
        c.unsubscribe(n);
    }
    if c.connected() {
        on_connected(&c);
    }
}

// ---------------------------------------------------------------- the mobile app registration

/// Registers this phone with server `id` when it isn't yet.
pub async fn ensure_registration(id: &str) -> Result<servers::Registration, ApiError> {
    // (One that can't be read now isn't replaced by a new one.)
    if let Some(r) = servers::saved_registration(id).map_err(ApiError::from)? {
        return Ok(r);
    }
    let s = servers::get(id).ok_or(ApiError::NoAddress)?;
    let mut began = servers::began(id).ok_or(ApiError::SignedOut)?;
    let session = api::session(id).ok_or(ApiError::NoAddress)?;
    let name = if s.device_name.is_empty() { sensors::default_device_name() } else { s.device_name.clone() };
    let device_id = uuid::Uuid::new_v4().to_string();
    let n2 = name.clone();
    let reg = rt::run(async move { api::ha::register(&session, &device_id, &n2).await }).await?;
    servers::set_registration(&mut began, Some(&reg)).map_err(ApiError::from)?;
    servers::update(id, |s| s.device_name = name);
    Ok(reg)
}

/// Sends the battery readings (registering the sensors first when needed). `force` sends even
/// when nothing changed.
fn report(id: &str, force: bool) {
    let id = id.to_string();
    rt::spawn_local(async move {
        let Some(s) = servers::get(&id) else { return };
        if !s.report_sensors {
            return;
        }
        let Some(mut began) = servers::began(&id) else { return };
        let Some(mut reg) = servers::registration(&id) else { return };
        let Some(session) = api::session(&id) else { return };
        let b = sensors::battery();
        let _ = force;
        let prefix = reg.device_id.clone();
        let unique = move |k: &str| format!("{prefix}_{k}");
        let defs = sensors::definitions(&b);
        let mut added = false;
        for (k, d) in defs {
            let uid = unique(&k);
            if reg.sensors.contains(&uid) {
                continue;
            }
            let mut data = d.clone();
            data["unique_id"] = json!(uid);
            let (session, r2) = (session.clone(), reg.clone());
            if rt::run(async move { api::ha::webhook(&session, &r2, "register_sensor", data).await }).await.is_ok() {
                reg.sensors.push(uid);
                added = true;
            }
        }
        if added {
            let _ = servers::set_registration(&mut began, Some(&reg));
        }
        let states = sensors::states(&b, unique);
        let r2 = reg.clone();
        let res = rt::run(async move { api::ha::webhook(&session, &r2, "update_sensor_states", states).await }).await;
        if let Err(ApiError::Status(410, _)) = res {
            // The device was deleted in Home Assistant: forget the registration.
            if servers::set_registration(&mut began, None).is_err() {
                return;
            }
            servers::update(&id, |s| {
                s.notify_target = false;
                s.report_sensors = false;
            });
            apply();
        }
    });
}

fn plan_sensors() {
    let want: Vec<(String, u32)> = servers::list().into_iter().filter(|s| s.report_sensors && s.signed_in()).map(|s| (s.id.clone(), s.sensor_interval_min.clamp(1, 240))).collect();
    SENSOR_TIMERS.with(|t| {
        for (_, src) in t.borrow_mut().drain() {
            src.remove();
        }
        for (id, mins) in &want {
            let id2 = id.clone();
            let src = glib::timeout_add_seconds_local(mins * 60, move || {
                report(&id2, true);
                glib::ControlFlow::Continue
            });
            t.borrow_mut().insert(id.clone(), src);
        }
    });
    if want.is_empty() {
        BATTERY.with(|b| b.replace(None));
    } else if BATTERY.with(|b| b.borrow().is_none()) {
        // Changes are sent as they happen (a percent or the charging state), at most once a minute.
        if let Some(proxy) = sensors::watch_battery(|| {
            let now = sensors::battery();
            let send = BATTERY.with(|b| {
                let mut b = b.borrow_mut();
                let Some((_, last, at)) = b.as_mut() else { return false };
                let t = glib::monotonic_time() / 1_000_000;
                if (now.percent - last.percent).abs() >= 1.0 && t - *at >= 60 || now.state != last.state {
                    *last = now.clone();
                    *at = t;
                    true
                } else {
                    false
                }
            });
            if send {
                for s in servers::list().into_iter().filter(|s| s.report_sensors) {
                    report(&s.id, false);
                }
            }
        }) {
            BATTERY.with(|b| b.replace(Some((proxy, sensors::battery(), 0))));
        }
    }
}

// ---------------------------------------------------------------- applying the settings

/// Something runs in the background for some server.
pub fn keeps_running() -> bool {
    crate::data::prefs::load().run_in_background && servers::list().iter().any(|s| s.background() && s.signed_in())
}

/// The desktop entry that starts HomeCtrl in the background with the phone.
pub fn autostart_file() -> std::path::PathBuf {
    glib::user_config_dir().join("autostart").join(format!("{}.Background.desktop", crate::app_id()))
}

fn set_autostart(on: bool) {
    let dir = glib::user_config_dir().join("autostart");
    let file = autostart_file();
    if !on || crate::test_mode() && crate::hook!("HOMECTRL_TEST_AUTOSTART").ok().is_none() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let exe = crate::exe_path();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        file,
        format!(
            "[Desktop Entry]\nType=Application\nName=HomeCtrl (background)\nComment=Home Assistant notifications and phone sensors\nExec={exe} --background\nIcon={}\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            crate::APP_ICON
        ),
    );
}

/// Applies the background settings of every server: connections, subscriptions, sensor reports,
/// staying alive with the window closed and starting at login.
pub fn apply() {
    let Some(app) = app() else { return };
    for s in servers::list() {
        if s.background() && s.signed_in() {
            live::acquire(&s.id, "notify");
            resubscribe(&s.id);
        } else {
            if let Some(c) = live::conn(&s.id) {
                for n in SUBS.with(|m| m.borrow_mut().remove(&s.id)).unwrap_or_default() {
                    c.unsubscribe(n);
                }
            }
            live::release(&s.id, "notify");
        }
    }
    let on = keeps_running();
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if on && h.is_none() {
            *h = Some(app.hold());
        } else if !on {
            *h = None;
        }
    });
    set_autostart(on);
    plan_sensors();
}

/// Called once at start-up.
pub fn start(app: &adw::Application) {
    APP.with(|a| a.replace(Some(app.clone())));
    if crate::test_mode() {
        // A test instance leaves nothing behind: when it quits (app.quit), its notifications go.
        app.connect_shutdown(|app| {
            for id in POSTED.with(|x| x.take()) {
                app.withdraw_notification(&id);
            }
        });
    }
    if !LISTENING.with(|l| l.replace(true)) {
        live::on_connected(on_connected);
        live::listen(|sid, ch| {
            if let Change::Notifications = ch {
                on_persistent(sid);
            }
        });
    }
    apply();
}

/// Sends a test notification to this phone through Home Assistant's notify service.
pub async fn send_test(id: &str) -> Result<(), ApiError> {
    let s = servers::get(id).ok_or(ApiError::NoAddress)?;
    let c = live::conn(id).ok_or(ApiError::Network)?;
    let service = sensors::notify_service(&s.device_name);
    let name = service.trim_start_matches("notify.").to_string();
    c.service("notify", &name, None, json!({"title": "HomeCtrl", "message": t("Notifications from Home Assistant reach this phone.")})).await.map(|_| ())
}

/// Forgets what was kept for a removed server (its notifications on screen, what was seen).
pub fn forget_server(id: &str) {
    let ids: Vec<String> = with_seen(|m| m.remove(id).map(|s| s.into_iter().collect()).unwrap_or_default());
    save_seen();
    for n in ids {
        withdraw(&format!("pn-{id}-{n}"));
    }
    for n in with_buttons(|b| from_server(&b.buttons, id)) {
        withdraw(&n);
    }
    SUBS.with(|m| m.borrow_mut().remove(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(b: &Buttons, target: &str) -> Option<String> {
        find_button(b, target).map(|(id, says)| format!("{id} {}", says.join(" ")))
    }

    #[test]
    fn only_a_button_that_shows_is_taken() {
        let mut b = Buttons::new();
        assert!(set_buttons(&mut b, "push-s1-door", vec!["s1|door|OPEN".into(), "s1|door|NO".into()]));
        assert_eq!(found(&b, "s1|door|OPEN").as_deref(), Some("push-s1-door s1 door OPEN"));
        for other in ["s1|door|ALARM_OFF", "s1|window|OPEN", "s2|door|OPEN", "s1|door", "", "|"] {
            assert_eq!(found(&b, other), None, "{other}");
        }
        // The same notification with other buttons, then gone.
        set_buttons(&mut b, "push-s1-door", vec!["s1|door|CLOSE".into()]);
        assert_eq!(found(&b, "s1|door|OPEN"), None);
        assert!(set_buttons(&mut b, "push-s1-door", vec![]));
        assert!(b.is_empty() && !set_buttons(&mut b, "push-s1-door", vec![]));
        for n in 0..MAX_KEPT + 5 {
            set_buttons(&mut b, &format!("push-s1-n{n}"), vec![format!("s1|n{n}|x")]);
        }
        assert_eq!(b.len(), MAX_KEPT);
        assert!(found(&b, "s1|n4|x").is_none() && found(&b, "s1|n5|x").is_some());
    }

    #[test]
    fn a_tag_or_action_with_a_line_in_it() {
        let mut b = Buttons::new();
        set_buttons(&mut b, "push-s1-a|b", vec!["s1|a|b|OPEN|NOW".into()]);
        set_buttons(&mut b, "push-s1-", vec!["s1||NO".into()]);
        assert_eq!(found(&b, "s1|a|b|OPEN|NOW").as_deref(), Some("push-s1-a|b s1 a|b OPEN|NOW"));
        assert_eq!(found(&b, "s1||NO").as_deref(), Some("push-s1- s1  NO"));
    }

    #[test]
    fn a_removed_server_keeps_none() {
        let mut b = Buttons::new();
        for id in ["push-s1-door", "push-s2-door", "push-s1-", "push-s10-door"] {
            set_buttons(&mut b, id, vec!["x".into()]);
        }
        assert_eq!(from_server(&b, "s1"), ["push-s1-door", "push-s1-"]);
    }

    #[test]
    fn a_restart_of_the_phone_empties_the_list() {
        let was = Shown { boot: "one".into(), buttons: vec![("push-s1-door".into(), vec!["s1|door|OPEN".into()])] };
        let file = serde_json::to_vec(&was).unwrap();
        let read = |boot: &str| serde_json::from_slice::<Shown>(&file).unwrap().since(boot.into());
        assert!(found(&read("one").buttons, "s1|door|OPEN").is_some());
        assert!(read("two").buttons.is_empty() && read("two").boot == "two");
        assert!(Shown::default().since("two".into()).buttons.is_empty());
    }

    #[test]
    fn only_web_links() {
        assert!(is_web("https://ha.example.com/x") && is_web("HTTP://ha.example.com"));
        assert!(!is_web("httpfoo://x") && !is_web("file:///etc/passwd") && !is_web("tel:112"));
    }
}
