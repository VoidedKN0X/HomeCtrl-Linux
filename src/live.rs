// SPDX-License-Identifier: GPL-3.0-only
//! The live connection to Home Assistant (its WebSocket API): authentication, every entity's state
//! as it changes (subscribe_entities), areas, devices and the entity registry, persistent
//! notifications, service calls, and reconnecting with a growing pause when the connection drops.
//!
//! The socket itself runs on Tokio and is a plain pipe (connect, authenticate, pass text through);
//! the protocol (message ids, results, subscriptions) runs here on the GTK main thread. Each server
//! that something needs (the window, or notifications in the background) has one [Conn].

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use serde_json::{Map, Value, json};

use crate::api::{self, ApiError};
use crate::data::servers;
use crate::rt;

// ---------------------------------------------------------------- the model

#[derive(Clone, Debug, Default)]
pub struct Entity {
    pub id: String,
    pub state: String,
    pub attrs: Map<String, Value>,
    pub last_changed: f64,
    pub last_updated: f64,
}

impl Entity {
    pub fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or("")
    }
    pub fn attr(&self, k: &str) -> &Value {
        self.attrs.get(k).unwrap_or(&Value::Null)
    }
    pub fn attr_f64(&self, k: &str) -> Option<f64> {
        self.attrs.get(k).and_then(|v| v.as_f64())
    }
    pub fn attr_str(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).and_then(|v| v.as_str())
    }
    pub fn supported(&self) -> u64 {
        self.attr("supported_features").as_u64().unwrap_or(0)
    }
    pub fn unavailable(&self) -> bool {
        self.state == "unavailable" || self.state == "unknown"
    }
    pub fn device_class(&self) -> &str {
        self.attr_str("device_class").unwrap_or("")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Area {
    pub id: String,
    pub name: String,
    /// "mdi:sofa"
    pub icon: Option<String>,
    /// A picture path on the server ("/api/image/serve/…").
    pub picture: Option<String>,
    pub floor_id: Option<String>,
    /// Its place in Home Assistant's list of areas (the order you gave them).
    pub order: usize,
    /// The sensors chosen for the area's temperature and humidity.
    pub temperature: Option<String>,
    pub humidity: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Floor {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub level: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct RegEntry {
    pub name: Option<String>,
    pub area_id: Option<String>,
    pub device_id: Option<String>,
    pub hidden: bool,
    /// "config" or "diagnostic" entities stay off the dashboard.
    pub category: bool,
    /// Decimals to show (the entity's display precision).
    pub precision: Option<u64>,
    /// The icon set in Home Assistant ("mdi:lamp").
    pub icon: Option<String>,
    /// The integration ("mobile_app", "hue").
    pub platform: Option<String>,
    /// The integration's name for what it is ("print_progress"), whatever the entity is called.
    pub translation_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Connected,
    /// Not reachable; trying again.
    Offline(String),
    /// The sign-in no longer works.
    SignedOut,
    Locked,
}

/// What changed, for watchers.
#[derive(Clone)]
pub enum Change {
    Status,
    /// These entities changed (all of them after a reconnect).
    Entities(Rc<Vec<String>>),
    Registry,
    Notifications,
    /// A dashboard was changed in Home Assistant (its url_path; None = the default one).
    Lovelace(Option<String>),
}

// ---------------------------------------------------------------- the pipe (Tokio side)

enum In {
    Up(u64, String),
    Down(u64, ApiError),
    Msg(u64, String),
}

async fn open(session: &api::Session) -> Result<(api::ws::Reader, api::ws::Writer, String), ApiError> {
    let base = session.connect().await?;
    for attempt in 0..2 {
        let token = session.token().await?;
        let u = base.join("api/websocket").map_err(|_| ApiError::NoAddress)?;
        let (mut r, mut w) = match api::ws::connect(u.clone(), session.pin(&u)).await {
            Ok(x) => x,
            Err(e) => {
                if e.unreachable() {
                    session.reset_base();
                }
                return Err(e);
            }
        };
        let first = tokio::time::timeout(std::time::Duration::from_secs(15), r.next()).await.map_err(|_| ApiError::Timeout)?;
        let api::ws::Message::Text(t) = first else { return Err(ApiError::Network) };
        let v: Value = serde_json::from_str(&t).map_err(|_| ApiError::NotHomeAssistant)?;
        if v["type"] != "auth_required" {
            return Err(ApiError::NotHomeAssistant);
        }
        w.text(&json!({"type": "auth", "access_token": token}).to_string()).await.map_err(|_| ApiError::Network)?;
        let reply = tokio::time::timeout(std::time::Duration::from_secs(15), r.next()).await.map_err(|_| ApiError::Timeout)?;
        let api::ws::Message::Text(t) = reply else { return Err(ApiError::Network) };
        let v: Value = serde_json::from_str(&t).map_err(|_| ApiError::NotHomeAssistant)?;
        match v["type"].as_str() {
            Some("auth_ok") => return Ok((r, w, v["ha_version"].as_str().unwrap_or("").to_string())),
            Some("auth_invalid") if attempt == 0 => {
                w.close().await;
                session.token_refused();
                continue;
            }
            _ => return Err(ApiError::Unauthorized),
        }
    }
    Err(ApiError::Unauthorized)
}

async fn pipe(session: Arc<api::Session>, generation: u64, tx: async_channel::Sender<In>, mut out: tokio::sync::mpsc::UnboundedReceiver<String>) {
    let mut attempt: u32 = 0;
    loop {
        match open(&session).await {
            Ok((mut r, mut w, version)) => {
                attempt = 0;
                // Anything queued for the old connection is dropped (its ids mean nothing now).
                while out.try_recv().is_ok() {}
                if tx.send(In::Up(generation, version)).await.is_err() {
                    return;
                }
                let (rtx, mut rrx) = tokio::sync::mpsc::unbounded_channel::<String>();
                let reader = tokio::spawn(async move {
                    while let api::ws::Message::Text(t) = r.next().await {
                        if rtx.send(t).is_err() {
                            break;
                        }
                    }
                });
                loop {
                    tokio::select! {
                        m = out.recv() => match m {
                            Some(m) => if w.text(&m).await.is_err() { break },
                            None => { w.close().await; reader.abort(); return; }
                        },
                        t = rrx.recv() => match t {
                            Some(t) => if tx.send(In::Msg(generation, t)).await.is_err() { reader.abort(); return },
                            None => break,
                        },
                    }
                }
                reader.abort();
                session.reset_base();
                if tx.send(In::Down(generation, ApiError::Network)).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                let fatal = matches!(e, ApiError::SignedOut | ApiError::Unauthorized | ApiError::Locked | ApiError::Unreadable(_));
                if tx.send(In::Down(generation, e)).await.is_err() || fatal {
                    return;
                }
            }
        }
        attempt += 1;
        // 1, 2, 4 … 60 seconds, with a little jitter.
        let secs = (1u64 << attempt.min(6)).min(60);
        let jitter = rand::random::<u64>() % 1000;
        tokio::time::sleep(std::time::Duration::from_millis(secs * 1000 + jitter)).await;
    }
}

// ---------------------------------------------------------------- one connection (main thread)

type Handler = Rc<dyn Fn(&Value)>;

pub struct Conn {
    pub server_id: String,
    session: RefCell<Arc<api::Session>>,
    status: RefCell<Status>,
    pub entities: RefCell<HashMap<String, Entity>>,
    pub areas: RefCell<Vec<Area>>,
    pub floors: RefCell<Vec<Floor>>,
    /// device id → (name, area id)
    pub devices: RefCell<HashMap<String, (String, Option<String>)>>,
    /// Each device as Home Assistant has it (model, manufacturer, via_device_id, …).
    pub device_info: RefCell<HashMap<String, Value>>,
    pub registry: RefCell<HashMap<String, RegEntry>>,
    pub config: RefCell<Value>,
    /// Persistent notifications by id.
    pub notifications: RefCell<BTreeMap<String, Value>>,
    pub ha_version: RefCell<String>,
    /// The signed-in user (auth/current_user): id, name, is_admin.
    pub user: RefCell<Value>,
    /// Home Assistant's icons per kind of entity (frontend/get_icons, entity_component).
    pub icons: RefCell<Value>,
    loaded: Cell<bool>,
    out: RefCell<Option<tokio::sync::mpsc::UnboundedSender<String>>>,
    guard: RefCell<Option<rt::TaskGuard>>,
    generation: Cell<u64>,
    next_id: Cell<u64>,
    pending: RefCell<HashMap<u64, async_channel::Sender<Result<Value, ApiError>>>>,
    subs: RefCell<HashMap<u64, Handler>>,
    entity_sub: Cell<Option<u64>>,
    users: RefCell<HashSet<&'static str>>,
    last_pong: Cell<i64>,
    reload_planned: Cell<bool>,
}

thread_local! {
    static CONNS: RefCell<HashMap<String, Rc<Conn>>> = RefCell::new(HashMap::new());
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
    static HOOKS: RefCell<Vec<Rc<dyn Fn(&Rc<Conn>)>>> = const { RefCell::new(Vec::new()) };
    static LISTENERS: RefCell<Vec<Rc<dyn Fn(&str, &Change)>>> = const { RefCell::new(Vec::new()) };
}

fn now() -> i64 {
    glib::monotonic_time() / 1_000_000
}

impl Conn {
    fn new(server_id: &str) -> Option<Rc<Conn>> {
        let session = api::session(server_id)?;
        Some(Self::with_session(server_id, session))
    }

    fn with_session(server_id: &str, session: Arc<api::Session>) -> Rc<Conn> {
        Rc::new(Conn {
            server_id: server_id.to_string(),
            session: RefCell::new(session),
            status: RefCell::new(Status::Connecting),
            entities: RefCell::new(HashMap::new()),
            areas: RefCell::new(vec![]),
            floors: RefCell::new(vec![]),
            devices: RefCell::new(HashMap::new()),
            device_info: RefCell::new(HashMap::new()),
            registry: RefCell::new(HashMap::new()),
            config: RefCell::new(Value::Null),
            notifications: RefCell::new(BTreeMap::new()),
            ha_version: RefCell::new(String::new()),
            user: RefCell::new(Value::Null),
            icons: RefCell::new(Value::Null),
            loaded: Cell::new(false),
            out: RefCell::new(None),
            guard: RefCell::new(None),
            generation: Cell::new(0),
            next_id: Cell::new(1),
            pending: RefCell::new(HashMap::new()),
            subs: RefCell::new(HashMap::new()),
            entity_sub: Cell::new(None),
            users: RefCell::new(HashSet::new()),
            last_pong: Cell::new(0),
            reload_planned: Cell::new(false),
        })
    }

    pub fn session(&self) -> Arc<api::Session> {
        self.session.borrow().clone()
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    pub fn connected(&self) -> bool {
        *self.status.borrow() == Status::Connected
    }

    /// The first full list of states has arrived.
    pub fn loaded(&self) -> bool {
        self.loaded.get()
    }

    fn set_status(&self, s: Status) {
        if *self.status.borrow() != s {
            self.status.replace(s);
            emit(&self.server_id, &Change::Status);
        }
    }

    fn start(self: &Rc<Self>) {
        self.stop();
        if let Some(s) = api::session(&self.server_id) {
            self.session.replace(s);
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let (otx, orx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let (tx, rx) = async_channel::unbounded::<In>();
        self.out.replace(Some(otx));
        self.set_status(Status::Connecting);
        let session = self.session();
        let handle = rt::rt().spawn(pipe(session, generation, tx, orx));
        self.guard.replace(Some(rt::TaskGuard::from_handle(handle)));
        let weak = Rc::downgrade(self);
        rt::spawn_local(async move {
            while let Ok(m) = rx.recv().await {
                let Some(c) = weak.upgrade() else { break };
                c.incoming(m);
            }
        });
    }

    fn stop(&self) {
        // A stopped connection is a new generation: the keep-alive timer of the old one ends here.
        // It used to go on, find no pong for 75 s and open the connection again behind a closed
        // window, one more for every time the app was opened.
        self.generation.set(self.generation.get() + 1);
        self.guard.replace(None);
        self.out.replace(None);
        self.fail_pending();
        self.subs.borrow_mut().clear();
        self.entity_sub.set(None);
    }

    fn fail_pending(&self) {
        for (_, tx) in self.pending.borrow_mut().drain() {
            let _ = tx.try_send(Err(ApiError::Network));
        }
    }

    /// Starts over at once (after a network change, or a dead connection).
    pub fn reconnect(self: &Rc<Self>) {
        self.session().reset_base();
        self.start();
    }

    fn incoming(self: &Rc<Self>, m: In) {
        match m {
            In::Up(g, version) if g == self.generation.get() => {
                self.next_id.set(1);
                self.fail_pending();
                self.subs.borrow_mut().clear();
                self.entity_sub.set(None);
                // The first list after subscribing replaces everything (entities may be gone).
                self.loaded.set(false);
                self.ha_version.replace(version.clone());
                self.last_pong.set(now());
                self.set_status(Status::Connected);
                crate::debug("live: connected");
                let id = self.server_id.clone();
                if servers::get(&id).is_some_and(|s| s.ha_version != version) {
                    servers::update(&id, |s| s.ha_version = version);
                }
                self.on_up();
            }
            In::Down(g, e) if g == self.generation.get() => {
                self.fail_pending();
                self.subs.borrow_mut().clear();
                self.entity_sub.set(None);
                crate::debug(&format!("live: down: {e:?}"));
                self.set_status(match e {
                    ApiError::SignedOut | ApiError::Unauthorized | ApiError::Unreadable(_) => Status::SignedOut,
                    ApiError::Locked => Status::Locked,
                    e => Status::Offline(e.message()),
                });
            }
            In::Msg(g, text) if g == self.generation.get() => {
                let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
                match v {
                    Value::Array(list) => list.iter().for_each(|m| self.dispatch(m)),
                    m => self.dispatch(&m),
                }
            }
            _ => {}
        }
    }

    fn dispatch(&self, m: &Value) {
        let id = m["id"].as_u64().unwrap_or(0);
        match m["type"].as_str() {
            Some("result") => {
                if let Some(tx) = self.pending.borrow_mut().remove(&id) {
                    let r = if m["success"].as_bool() == Some(true) {
                        Ok(m["result"].clone())
                    } else {
                        let msg = m["error"]["message"].as_str().unwrap_or("").to_string();
                        Err(ApiError::Ha(m["error"]["code"].as_str().unwrap_or("").to_string(), msg))
                    };
                    let _ = tx.try_send(r);
                }
            }
            Some("pong") => {
                self.last_pong.set(now());
                if let Some(tx) = self.pending.borrow_mut().remove(&id) {
                    let _ = tx.try_send(Ok(Value::Null));
                }
            }
            Some("event") => {
                let h = self.subs.borrow().get(&id).cloned();
                if let Some(h) = h {
                    h(&m["event"]);
                }
            }
            _ => {}
        }
    }

    /// Sends a message with the next id. None when not connected.
    fn send(&self, mut msg: Value) -> Option<u64> {
        if !self.connected() {
            return None;
        }
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        msg["id"] = json!(id);
        let out = self.out.borrow();
        out.as_ref()?.send(msg.to_string()).ok()?;
        Some(id)
    }

    /// Sends a command and waits for its result (30 s at most).
    pub async fn call(&self, msg: Value) -> Result<Value, ApiError> {
        if !self.connected() {
            return Err(match self.status() {
                Status::Locked => ApiError::Locked,
                Status::SignedOut => ApiError::SignedOut,
                _ => ApiError::Message(crate::i18n::t("Not connected to Home Assistant.").into()),
            });
        }
        let (tx, rx) = async_channel::bounded(1);
        let id = self.next_id.get();
        self.pending.borrow_mut().insert(id, tx);
        if self.send(msg).is_none() {
            self.pending.borrow_mut().remove(&id);
            return Err(ApiError::Network);
        }
        match futures_util::future::select(Box::pin(rx.recv()), Box::pin(glib::timeout_future_seconds(30))).await {
            futures_util::future::Either::Left((Ok(r), _)) => r,
            _ => {
                self.pending.borrow_mut().remove(&id);
                Err(ApiError::Timeout)
            }
        }
    }

    /// Subscribes; `f` gets every event. Returns the subscription id.
    pub fn subscribe(&self, msg: Value, f: impl Fn(&Value) + 'static) -> Option<u64> {
        let id = self.next_id.get();
        self.subs.borrow_mut().insert(id, Rc::new(f));
        let r = self.send(msg);
        if r.is_none() {
            self.subs.borrow_mut().remove(&id);
        }
        r
    }

    pub fn unsubscribe(&self, id: u64) {
        if self.subs.borrow_mut().remove(&id).is_some() {
            let _ = self.send(json!({"type": "unsubscribe_events", "subscription": id}));
        }
    }

    /// Calls a service on an entity (target) with `data`.
    pub async fn service(&self, domain: &str, service: &str, entity_id: Option<&str>, data: Value) -> Result<Value, ApiError> {
        let mut msg = json!({"type": "call_service", "domain": domain, "service": service, "service_data": data});
        if let Some(e) = entity_id {
            msg["target"] = json!({"entity_id": e});
        }
        self.call(msg).await
    }

    /// Calls a service that returns data (weather forecasts).
    pub async fn service_response(&self, domain: &str, service: &str, entity_id: &str, data: Value) -> Result<Value, ApiError> {
        let msg = json!({"type": "call_service", "domain": domain, "service": service, "service_data": data, "target": {"entity_id": entity_id}, "return_response": true});
        self.call(msg).await.map(|v| v["response"].clone())
    }

    fn on_up(self: &Rc<Self>) {
        // Registries, config and persistent notifications.
        let me = self.clone();
        rt::spawn_local(async move {
            me.load_registries().await;
            if let Ok(u) = me.call(json!({"type": "auth/current_user"})).await {
                me.user.replace(u);
            }
            if let Ok(c) = me.call(json!({"type": "get_config"})).await {
                // A server added with only an address gets Home Assistant's own name.
                let name = c["location_name"].as_str().unwrap_or("").to_string();
                if !name.is_empty() && servers::get(&me.server_id).is_some_and(|s| s.name.is_empty()) {
                    servers::update(&me.server_id, |s| s.name = name);
                }
                me.config.replace(c);
                emit(&me.server_id, &Change::Registry);
            }
        });
        let me = Rc::downgrade(self);
        for ev in ["area_registry_updated", "floor_registry_updated", "device_registry_updated", "entity_registry_updated"] {
            let me = me.clone();
            self.subscribe(json!({"type": "subscribe_events", "event_type": ev}), move |_| {
                if let Some(c) = me.upgrade() {
                    // Several changes often come at once: one reload shortly after.
                    if !c.reload_planned.get() {
                        c.reload_planned.set(true);
                        let c2 = c.clone();
                        glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                            c2.reload_planned.set(false);
                            let c3 = c2.clone();
                            rt::spawn_local(async move { c3.load_registries().await });
                        });
                    }
                }
            });
        }
        let me = Rc::downgrade(self);
        self.subscribe(json!({"type": "subscribe_events", "event_type": "lovelace_updated"}), move |ev| {
            if let Some(c) = me.upgrade() {
                let path = ev["data"]["url_path"].as_str().map(str::to_owned);
                emit(&c.server_id, &Change::Lovelace(path));
            }
        });
        let me = Rc::downgrade(self);
        self.notifications.borrow_mut().clear();
        self.subscribe(json!({"type": "persistent_notification/subscribe"}), move |ev| {
            let Some(c) = me.upgrade() else { return };
            {
                let mut n = c.notifications.borrow_mut();
                let kind = ev["type"].as_str().unwrap_or("");
                if kind == "current" {
                    n.clear();
                }
                if let Some(map) = ev["notifications"].as_object() {
                    for (id, v) in map {
                        if kind == "removed" {
                            n.remove(id);
                        } else {
                            n.insert(id.clone(), v.clone());
                        }
                    }
                }
            }
            emit(&c.server_id, &Change::Notifications);
        });
        if self.users.borrow().contains("ui") {
            self.subscribe_entities();
        }
        self.keep_alive();
        let hooks: Vec<_> = HOOKS.with(|h| h.borrow().clone());
        for h in hooks {
            h(self);
        }
    }

    async fn load_registries(&self) {
        if let Ok(v) = self.call(json!({"type": "config/area_registry/list"})).await {
            let mut areas: Vec<Area> = v.as_array().into_iter().flatten().enumerate().map(|(order, a)| Area {
                order,
                id: a["area_id"].as_str().unwrap_or("").into(),
                name: a["name"].as_str().unwrap_or("").into(),
                icon: a["icon"].as_str().map(str::to_owned),
                picture: a["picture"].as_str().map(str::to_owned),
                floor_id: a["floor_id"].as_str().map(str::to_owned),
                temperature: a["temperature_entity_id"].as_str().map(str::to_owned),
                humidity: a["humidity_entity_id"].as_str().map(str::to_owned),
            }).collect();
            areas.sort_by_key(|a| a.name.to_lowercase());
            self.areas.replace(areas);
        }
        if let Ok(v) = self.call(json!({"type": "config/floor_registry/list"})).await {
            let floors: Vec<Floor> = v.as_array().into_iter().flatten().map(|f| Floor {
                id: f["floor_id"].as_str().unwrap_or("").into(),
                name: f["name"].as_str().unwrap_or("").into(),
                icon: f["icon"].as_str().map(str::to_owned),
                level: f["level"].as_i64(),
            }).collect();
            self.floors.replace(floors);
        }
        if let Ok(v) = self.call(json!({"type": "config/device_registry/list"})).await {
            let mut map = HashMap::new();
            let mut info = HashMap::new();
            for d in v.as_array().into_iter().flatten() {
                let name = d["name_by_user"].as_str().or(d["name"].as_str()).unwrap_or("").to_string();
                map.insert(d["id"].as_str().unwrap_or("").to_string(), (name, d["area_id"].as_str().map(str::to_owned)));
                info.insert(d["id"].as_str().unwrap_or("").to_string(), json!({"model": d["model"], "manufacturer": d["manufacturer"], "via_device_id": d["via_device_id"], "name": d["name"], "name_by_user": d["name_by_user"], "disabled_by": d["disabled_by"]}));
            }
            self.devices.replace(map);
            self.device_info.replace(info);
        }
        // The compact list made for dashboards; the full one on older servers.
        let mut reg = HashMap::new();
        if let Ok(v) = self.call(json!({"type": "config/entity_registry/list_for_display"})).await {
            for e in v["entities"].as_array().into_iter().flatten() {
                reg.insert(
                    e["ei"].as_str().unwrap_or("").to_string(),
                    RegEntry { name: e["en"].as_str().map(str::to_owned), area_id: e["ai"].as_str().map(str::to_owned), device_id: e["di"].as_str().map(str::to_owned), hidden: e["hb"].as_bool().unwrap_or(false), category: e.get("ec").is_some_and(|c| !c.is_null()), precision: e["dp"].as_u64(), icon: e["ic"].as_str().map(str::to_owned), platform: e["pl"].as_str().map(str::to_owned), translation_key: e["tk"].as_str().map(str::to_owned) },
                );
            }
        } else if let Ok(v) = self.call(json!({"type": "config/entity_registry/list"})).await {
            // Disabled entities have no state and aren't shown anywhere (list_for_display leaves them out too).
            for e in v.as_array().into_iter().flatten().filter(|e| e["disabled_by"].is_null()) {
                reg.insert(
                    e["entity_id"].as_str().unwrap_or("").to_string(),
                    RegEntry {
                        name: e["name"].as_str().map(str::to_owned),
                        area_id: e["area_id"].as_str().map(str::to_owned),
                        device_id: e["device_id"].as_str().map(str::to_owned),
                        hidden: !e["hidden_by"].is_null(),
                        category: !e["entity_category"].is_null(),
                        precision: e["options"]["sensor"]["display_precision"].as_u64().or(e["options"]["sensor"]["suggested_display_precision"].as_u64()),
                        icon: e["icon"].as_str().or(e["original_icon"].as_str()).map(str::to_owned),
                        platform: e["platform"].as_str().map(str::to_owned),
                        translation_key: e["translation_key"].as_str().map(str::to_owned),
                    },
                );
            }
        }
        self.registry.replace(reg);
        if self.icons.borrow().is_null()
            && let Ok(v) = self.call(json!({"type": "frontend/get_icons", "category": "entity_component"})).await {
                self.icons.replace(v["resources"].clone());
            }
        if self.user.borrow().is_null()
            && let Ok(u) = self.call(json!({"type": "auth/current_user"})).await {
                self.user.replace(u);
            }
        emit(&self.server_id, &Change::Registry);
    }

    fn subscribe_entities(self: &Rc<Self>) {
        if self.entity_sub.get().is_some() || !self.connected() {
            return;
        }
        let me = Rc::downgrade(self);
        let id = self.subscribe(json!({"type": "subscribe_entities"}), move |ev| {
            if let Some(c) = me.upgrade() {
                c.apply_entities(ev);
            }
        });
        self.entity_sub.set(id);
    }

    fn unsubscribe_entities(&self) {
        if let Some(id) = self.entity_sub.take() {
            self.unsubscribe(id);
        }
    }

    fn apply_entities(&self, ev: &Value) {
        let mut changed = vec![];
        let mut full = false;
        {
            let mut ents = self.entities.borrow_mut();
            if let Some(add) = ev["a"].as_object() {
                if !self.loaded.get() {
                    full = true;
                    ents.clear();
                }
                for (id, s) in add {
                    let lc = s["lc"].as_f64().unwrap_or(0.0);
                    let e = Entity {
                        id: id.clone(),
                        state: s["s"].as_str().map(str::to_owned).unwrap_or_else(|| s["s"].to_string()),
                        attrs: s["a"].as_object().cloned().unwrap_or_default(),
                        last_changed: lc,
                        last_updated: s["lu"].as_f64().unwrap_or(lc),
                    };
                    ents.insert(id.clone(), e);
                    changed.push(id.clone());
                }
            }
            if let Some(ch) = ev["c"].as_object() {
                for (id, d) in ch {
                    let Some(e) = ents.get_mut(id) else { continue };
                    if let Some(plus) = d.get("+") {
                        if let Some(s) = plus.get("s") {
                            e.state = s.as_str().map(str::to_owned).unwrap_or_else(|| s.to_string());
                        }
                        if let Some(a) = plus["a"].as_object() {
                            for (k, v) in a {
                                e.attrs.insert(k.clone(), v.clone());
                            }
                        }
                        if let Some(lc) = plus["lc"].as_f64() {
                            e.last_changed = lc;
                            e.last_updated = lc;
                        } else if let Some(lu) = plus["lu"].as_f64() {
                            e.last_updated = lu;
                        }
                    }
                    if let Some(minus) = d.get("-") {
                        for k in minus["a"].as_array().into_iter().flatten() {
                            if let Some(k) = k.as_str() {
                                e.attrs.remove(k);
                            }
                        }
                    }
                    changed.push(id.clone());
                }
            }
            if let Some(rm) = ev["r"].as_array() {
                for id in rm.iter().filter_map(|x| x.as_str()) {
                    ents.remove(id);
                    changed.push(id.to_string());
                }
            }
        }
        if full {
            self.loaded.set(true);
            emit(&self.server_id, &Change::Entities(Rc::new(vec![])));
        } else if !changed.is_empty() {
            emit(&self.server_id, &Change::Entities(Rc::new(changed)));
        }
    }

    /// A ping every 30 s; no pong for 75 s means the connection is dead: start over.
    fn keep_alive(self: &Rc<Self>) {
        self.keep_alive_every(30);
    }

    fn keep_alive_every(self: &Rc<Self>, secs: u32) {
        let me = Rc::downgrade(self);
        let generation = self.generation.get();
        glib::timeout_add_seconds_local(secs, move || {
            let Some(c) = me.upgrade() else { return glib::ControlFlow::Break };
            if c.generation.get() != generation || !c.connected() {
                return glib::ControlFlow::Break;
            }
            if now() - c.last_pong.get() > 75 {
                crate::debug("live: no pong, reconnecting");
                c.reconnect();
                return glib::ControlFlow::Break;
            }
            let _ = c.send(json!({"type": "ping"}));
            glib::ControlFlow::Continue
        });
    }

    // ------------------------------------------------------------ lookups

    /// The entity, with its display precision as the attribute "display_precision" when set.
    pub fn entity(&self, id: &str) -> Option<Entity> {
        let mut e = self.entities.borrow().get(id).cloned()?;
        if let Some(p) = self.registry.borrow().get(id).and_then(|r| r.precision) {
            e.attrs.insert("display_precision".into(), Value::from(p));
        }
        Some(e)
    }

    /// The name to show: the registry's, else friendly_name, else the object id.
    pub fn name(&self, id: &str) -> String {
        // friendly_name already joins the device's name and the entity's own, and follows renames.
        if let Some(n) = self.entities.borrow().get(id).and_then(|e| e.attr_str("friendly_name").map(str::to_owned)).filter(|n| !n.is_empty()) {
            return n;
        }
        if let Some(n) = self.registry.borrow().get(id).and_then(|r| r.name.clone()).filter(|n| !n.is_empty()) {
            return n;
        }
        id.split('.').nth(1).unwrap_or(id).replace('_', " ")
    }

    /// The area an entity is in: its own, or its device's.
    pub fn area_of(&self, id: &str) -> Option<String> {
        let reg = self.registry.borrow();
        let r = reg.get(id)?;
        if let Some(a) = &r.area_id {
            return Some(a.clone());
        }
        let d = r.device_id.as_ref()?;
        self.devices.borrow().get(d).and_then(|(_, a)| a.clone())
    }

    pub fn area_name(&self, area_id: &str) -> Option<String> {
        self.areas.borrow().iter().find(|a| a.id == area_id).map(|a| a.name.clone())
    }

    /// Shown on HomeCtrl's own dashboard, as on Home Assistant's generated one: not hidden, not a
    /// configuration or diagnostic entity (unless "Show hidden and diagnostic entities" is on).
    pub fn visible(&self, id: &str) -> bool {
        if crate::data::prefs::load().show_hidden {
            return true;
        }
        self.registry.borrow().get(id).is_none_or(|r| !r.hidden && !r.category)
    }

    /// The device an entity belongs to: (device id, its name).
    pub fn device_of(&self, id: &str) -> Option<(String, String)> {
        let d = self.registry.borrow().get(id)?.device_id.clone()?;
        let name = self.devices.borrow().get(&d).map(|(n, _)| n.clone()).unwrap_or_default();
        Some((d, name))
    }

    /// The signed-in user is an administrator.
    pub fn is_admin(&self) -> bool {
        self.user.borrow()["is_admin"].as_bool().unwrap_or(false)
    }

    pub fn user_id(&self) -> String {
        self.user.borrow()["id"].as_str().unwrap_or("").to_string()
    }

    pub fn location_name(&self) -> String {
        self.config.borrow()["location_name"].as_str().unwrap_or("").to_string()
    }

    /// The server's unit for temperatures ("°C").
    pub fn temperature_unit(&self) -> String {
        self.config.borrow()["unit_system"]["temperature"].as_str().unwrap_or("°C").to_string()
    }
}

// ---------------------------------------------------------------- managing connections

/// The connection to server `id`, if one is running.
pub fn conn(id: &str) -> Option<Rc<Conn>> {
    CONNS.with(|c| c.borrow().get(id).cloned())
}

/// The connection of the server the window shows.
pub fn active() -> Option<Rc<Conn>> {
    active_id().and_then(|id| conn(&id))
}

fn active_id() -> Option<String> {
    #[cfg(test)]
    if let Some(id) = TEST_ACTIVE.with(|t| t.borrow().clone()) {
        return Some(id);
    }
    servers::active().map(|s| s.id)
}

#[cfg(test)]
thread_local! {
    static TEST_ACTIVE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Testing: an unsaved connection stands in for the active server (cards, actions).
#[cfg(test)]
pub fn set_active_for_test(id: Option<&str>) {
    TEST_ACTIVE.with(|t| t.replace(id.map(str::to_owned)));
}

/// Testing: a connection to a server that isn't saved, with the window's subscriptions.
#[cfg(test)]
pub fn connect_unsaved(id: &str, session: Arc<api::Session>) -> Rc<Conn> {
    let c = Conn::with_session(id, session);
    CONNS.with(|m| m.borrow_mut().insert(id.to_string(), c.clone()));
    c.users.borrow_mut().insert("ui");
    c.start();
    c
}

/// `user` ("ui", "notify") needs server `id`: connects when it's the first.
pub fn acquire(id: &str, user: &'static str) {
    if servers::get(id).is_none_or(|s| !s.signed_in()) {
        return;
    }
    let c = match conn(id) {
        Some(c) => c,
        None => {
            let Some(c) = Conn::new(id) else { return };
            CONNS.with(|m| m.borrow_mut().insert(id.to_string(), c.clone()));
            c.start();
            c
        }
    };
    let first_ui = user == "ui" && !c.users.borrow().contains("ui");
    c.users.borrow_mut().insert(user);
    if first_ui {
        c.subscribe_entities();
    }
}

/// `user` no longer needs server `id`: disconnects when nobody does.
pub fn release(id: &str, user: &'static str) {
    let Some(c) = conn(id) else { return };
    c.users.borrow_mut().remove(user);
    if user == "ui" {
        // States aren't followed in the background; they're fetched afresh when the window opens.
        c.unsubscribe_entities();
        c.loaded.set(false);
        c.entities.borrow_mut().clear();
    }
    if c.users.borrow().is_empty() {
        c.stop();
        CONNS.with(|m| m.borrow_mut().remove(id));
    }
}

/// Every connection starts over (unlocked, signed in again, certificate trusted).
pub fn restart_all() {
    api::forget_sessions();
    let all: Vec<_> = CONNS.with(|m| m.borrow().values().cloned().collect());
    for c in all {
        c.loaded.set(false);
        c.entities.borrow_mut().clear();
        c.start();
    }
}

/// Drops the connection to a removed server.
pub fn forget(id: &str) {
    if let Some(c) = conn(id) {
        c.stop();
    }
    CONNS.with(|m| m.borrow_mut().remove(id));
}

/// Runs `f` after every (re)connection of any server (notifications subscribe there).
pub fn on_connected(f: impl Fn(&Rc<Conn>) + 'static) {
    HOOKS.with(|h| h.borrow_mut().push(Rc::new(f)));
}

/// Calls `f` with every change on server `id` while `owner` lives ("" = the active server).
pub fn watch(owner: &impl IsA<gtk::Widget>, id: &str, f: impl Fn(&Change) + 'static) {
    let w = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|l| l.borrow_mut().push(Watcher { owner: w, server: id.to_string(), f: crate::ui::release::tie(owner, Rc::new(f) as Rc<dyn Fn(&Change)>), rooted: Cell::new(false) }));
}

/// Someone who wants changes while its widget lives. Closures often hold their own widget, so a
/// widget that was in the window and has left it (a rebuilt dashboard, a closed screen) also ends it.
struct Watcher {
    owner: glib::WeakRef<gtk::Widget>,
    server: String,
    /// The owner keeps the closure (release::tie): a closed screen lets go of it at once.
    f: std::rc::Weak<dyn Fn(&Change)>,
    rooted: Cell<bool>,
}

impl Watcher {
    fn alive(&self) -> bool {
        let Some(w) = self.owner.upgrade() else { return false };
        if self.f.strong_count() == 0 {
            return false;
        }
        if w.root().is_some() {
            self.rooted.set(true);
            true
        } else {
            !self.rooted.get()
        }
    }
}

/// Like [watch], only for changes to entity `entity_id` (and full reloads).
pub fn watch_entity(owner: &impl IsA<gtk::Widget>, entity_id: &str, f: impl Fn() + 'static) {
    let eid = entity_id.to_string();
    watch(owner, "", move |c| match c {
        Change::Entities(list) if list.is_empty() || list.contains(&eid) => f(),
        Change::Registry => f(),
        _ => {}
    });
}

/// Calls `f` with every change on every server, for as long as HomeCtrl runs (notifications).
pub fn listen(f: impl Fn(&str, &Change) + 'static) {
    LISTENERS.with(|l| l.borrow_mut().push(Rc::new(f)));
}

fn emit(server_id: &str, change: &Change) {
    let all: Vec<_> = LISTENERS.with(|l| l.borrow().clone());
    for f in all {
        f(server_id, change);
    }
    let active = active_id().unwrap_or_default();
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(Watcher::alive);
        w.iter().filter(|x| x.server == server_id || (x.server.is_empty() && server_id == active)).filter_map(|x| x.f.upgrade()).collect()
    });
    for f in list {
        f(change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::servers::{Server, Tokens};

    fn dead_conn(id: &str) -> Rc<Conn> {
        // Nothing listens on port 9: a new connection attempt fails at once, on this machine only.
        let s = Server { id: id.into(), internal_url: "http://127.0.0.1:9".into(), auth: "token".into(), ..Default::default() };
        let session = Arc::new(api::Session::new(s, Some(Tokens { access_token: "t".into(), refresh_token: String::new(), expires_at: 0 }), false));
        let c = Conn::with_session(id, session);
        // As if connected long ago, with no pong since.
        c.status.replace(Status::Connected);
        c
    }

    fn pump(ms: u64) {
        let ctx = glib::MainContext::default();
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            while ctx.iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// A dead connection is opened again; a stopped one stays closed (it used to come back).
    #[test]
    fn keep_alive_ends_with_the_connection() {
        let _ = crate::rt::rt();
        let dead = dead_conn("ka-dead");
        dead.keep_alive_every(1);
        let stopped = dead_conn("ka-stopped");
        stopped.keep_alive_every(1);
        stopped.stop();
        pump(2600);
        assert!(dead.out.borrow().is_some() || dead.status() != Status::Connected, "a dead connection starts over");
        assert!(stopped.out.borrow().is_none(), "a stopped connection must not reopen itself");
        assert_eq!(stopped.status(), Status::Connected, "no new attempt was made");
        dead.stop();
    }
}
