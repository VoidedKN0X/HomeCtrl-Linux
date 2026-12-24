// SPDX-License-Identifier: GPL-3.0-only
//! Your Home Assistant servers: addresses (local and remote), trusted certificates, favourites and
//! notification choices in ~/.config/homectrl/servers.json; access and refresh tokens and the
//! mobile app registration in the same file, sealed:
//! - with the keyring's credentials key (keys.rs), or
//! - with the app lock's vault key (lock.rs) when the app lock is on and nothing for that server has
//!   to run in the background, so a locked HomeCtrl can't read its own tokens.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::data::{keys, lock, prefs};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Server {
    pub id: String,
    /// Home Assistant's location name, or what you called it.
    pub name: String,
    /// Address at home (e.g. http://homeassistant.local:8123); tried first.
    pub internal_url: String,
    /// Address from anywhere (e.g. https://ha.example.com or a Nabu Casa address).
    pub external_url: String,
    /// "host:port" → SHA-256 of a self-signed certificate you trusted.
    pub pins: BTreeMap<String, String>,
    /// "oauth" (signed in through the browser) or "token" (long-lived access token).
    pub auth: String,
    /// The OAuth client id the refresh token belongs to.
    pub client_id: String,
    /// Who signed in (shown on the You page).
    pub user_name: String,
    pub ha_version: String,
    /// Sealed [Tokens].
    pub secret: String,
    /// Entity ids on the Home tab's favourites, in order.
    pub favourites: Vec<String>,
    /// Show Home Assistant's persistent notifications as phone notifications.
    pub notify_persistent: bool,
    /// Event types shown as notifications (their data as text).
    pub notify_events: Vec<String>,
    /// Registered as a mobile app device, so notify.mobile_app_<name> reaches this phone.
    pub notify_target: bool,
    /// Report the phone's sensors (battery) to Home Assistant.
    pub report_sensors: bool,
    /// Minutes between sensor reports (also sent when the battery changes).
    pub sensor_interval_min: u32,
    /// The name this phone has in Home Assistant.
    pub device_name: String,
    /// Sealed [Registration] (empty when not registered).
    pub registration: String,
}

impl Server {
    /// Something for this server runs in the background.
    pub fn background(&self) -> bool {
        self.notify_persistent || !self.notify_events.is_empty() || self.notify_target || self.report_sensors
    }
    pub fn signed_in(&self) -> bool {
        !self.secret.is_empty()
    }
    /// The addresses to try, local first.
    pub fn urls(&self) -> Vec<String> {
        let mut v = vec![];
        for u in [&self.internal_url, &self.external_url] {
            let u = u.trim().trim_end_matches('/');
            if !u.is_empty() && !v.iter().any(|x: &String| x == u) {
                v.push(u.to_string());
            }
        }
        v
    }
    pub fn title(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        self.urls().first().and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "Home Assistant".into())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds; 0 = doesn't expire (long-lived token).
    pub expires_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Registration {
    pub webhook_id: String,
    pub secret: String,
    pub cloudhook_url: String,
    pub remote_ui_url: String,
    pub device_id: String,
    /// Sensors already registered (unique ids).
    pub sensors: Vec<String>,
}

/// HomeCtrl is locked and the tokens are sealed with the app lock.
#[derive(Debug)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::t("HomeCtrl is locked. Unlock it and try again."))
    }
}
impl std::error::Error for Locked {}

/// The keyring didn't answer, so the sign-in can't be read now: not signed out, and asked again.
#[derive(Debug)]
pub struct Silent;
impl std::fmt::Display for Silent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::t("This phone's keyring isn't answering, so your sign-in can't be read now."))
    }
}
impl std::error::Error for Silent {}

static LIST: Mutex<Option<Vec<Server>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    prefs::dir().join("servers.json")
}

fn read() -> Vec<Server> {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn with<T>(f: impl FnOnce(&mut Vec<Server>) -> T) -> T {
    let mut g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let list = g.get_or_insert_with(read);
    f(list)
}

fn write(list: &[Server]) {
    if let Ok(j) = serde_json::to_vec_pretty(list) {
        prefs::write_private(&path(), &j);
    }
}

/// Reads the file again (the background process may have changed it).
pub fn reload() {
    let mut g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(read());
}

pub fn list() -> Vec<Server> {
    with(|l| l.clone())
}

pub fn is_empty() -> bool {
    with(|l| l.is_empty())
}

pub fn get(id: &str) -> Option<Server> {
    with(|l| l.iter().find(|s| s.id == id).cloned())
}

/// The server the window shows: the chosen one, or the first.
pub fn active() -> Option<Server> {
    let want = prefs::load().active_server;
    with(|l| l.iter().find(|s| s.id == want).or(l.first()).cloned())
}

pub fn set_active(id: &str) {
    prefs::update(|p| p.active_server = id.to_string());
    changed();
}

/// Saves `s` (new or changed), keeping its sealed parts as they are.
pub fn save(s: &Server) {
    with(|l| {
        match l.iter_mut().find(|x| x.id == s.id) {
            Some(x) => *x = s.clone(),
            None => l.push(s.clone()),
        }
        write(l);
    });
    changed();
}

/// Changes the server `id` with `f` and saves it.
pub fn update(id: &str, f: impl FnOnce(&mut Server)) -> Option<Server> {
    let out = with(|l| {
        let s = l.iter_mut().find(|x| x.id == id)?;
        f(s);
        let out = s.clone();
        write(l);
        Some(out)
    });
    changed();
    out
}

pub fn remove(id: &str) {
    with(|l| {
        l.retain(|s| s.id != id);
        write(l);
    });
    if prefs::load().active_server == id {
        prefs::update(|p| p.active_server.clear());
    }
    changed();
}

// ---------------------------------------------------------------- sealing

fn seal_for(s: &Server, plain: &str) -> anyhow::Result<String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    if lock::enabled() && !s.background() {
        return lock::seal(plain).ok_or_else(|| anyhow::Error::new(Locked));
    }
    keys::encrypt_secret(plain)
}

fn unseal(v: &str) -> anyhow::Result<String> {
    if v.is_empty() {
        return Ok(String::new());
    }
    if lock::is_sealed(v) {
        return lock::open(v).ok_or_else(|| anyhow::Error::new(Locked));
    }
    match keys::decrypt_secret(v) {
        Ok(Some(p)) if !p.is_empty() => Ok(p),
        Ok(_) => anyhow::bail!("{}", crate::i18n::t("The key to your sign-in is gone from this phone's keyring. Sign out of this server and sign in again.")),
        Err(()) => Err(anyhow::Error::new(Silent)),
    }
}

pub fn tokens(id: &str) -> anyhow::Result<Tokens> {
    let s = get(id).ok_or_else(|| anyhow::anyhow!("no server"))?;
    let plain = unseal(&s.secret)?;
    Ok(serde_json::from_str(&plain).unwrap_or_default())
}

/// The sign-in `t` sealed for `s`. It asks the keyring, so not on the main thread; nothing is changed yet.
pub fn seal_tokens(s: &Server, t: &Tokens) -> anyhow::Result<String> {
    seal_for(s, &serde_json::to_string(t)?)
}

/// Saves a server with its sealed sign-in in one go. false: it isn't on disk (full), and the list is as it was.
pub fn save_signed_in(s: &Server) -> bool {
    let saved = with(|l| {
        let before = l.clone();
        match l.iter_mut().find(|x| x.id == s.id) {
            Some(x) => *x = s.clone(),
            None => l.push(s.clone()),
        }
        write(l);
        let ok = holds(&read(), s);
        if !ok {
            *l = before;
        }
        ok
    });
    if saved {
        changed();
    }
    saved
}

fn holds(on_disk: &[Server], s: &Server) -> bool {
    on_disk.iter().any(|x| x.id == s.id && x.secret == s.secret)
}

pub fn set_tokens(id: &str, t: &Tokens) -> anyhow::Result<()> {
    let s = get(id).ok_or_else(|| anyhow::anyhow!("no server"))?;
    let sealed = seal_for(&s, &serde_json::to_string(t)?)?;
    with(|l| {
        if let Some(x) = l.iter_mut().find(|x| x.id == id) {
            x.secret = sealed;
        }
        write(l);
    });
    Ok(())
}

pub fn registration(id: &str) -> Option<Registration> {
    saved_registration(id).ok().flatten()
}

/// The registration; Ok(None) when there is none. Err: there is one, but it can't be read now.
pub fn saved_registration(id: &str) -> anyhow::Result<Option<Registration>> {
    let Some(s) = get(id).filter(|s| !s.registration.is_empty()) else { return Ok(None) };
    Ok(serde_json::from_str(&unseal(&s.registration)?).ok())
}

pub fn set_registration(id: &str, r: Option<&Registration>) -> anyhow::Result<()> {
    let s = get(id).ok_or_else(|| anyhow::anyhow!("no server"))?;
    let sealed = match r {
        Some(r) => seal_for(&s, &serde_json::to_string(r)?)?,
        None => String::new(),
    };
    with(|l| {
        if let Some(x) = l.iter_mut().find(|x| x.id == id) {
            x.registration = sealed;
        }
        write(l);
    });
    Ok(())
}

/// Seals every server's secrets the way it should be now (after the app lock or a background
/// setting changed). Needs the vault open for secrets sealed with it.
pub fn reseal_all() -> anyhow::Result<()> {
    for s in list() {
        let tok = unseal(&s.secret)?;
        let reg = unseal(&s.registration)?;
        let (tok, reg) = (seal_for(&s, &tok)?, seal_for(&s, &reg)?);
        with(|l| {
            if let Some(x) = l.iter_mut().find(|x| x.id == s.id) {
                x.secret = tok;
                x.registration = reg;
            }
            write(l);
        });
    }
    Ok(())
}

/// Turning the app lock off: everything goes back to the keyring's key.
pub fn unseal_all() -> anyhow::Result<()> {
    for s in list() {
        let tok = unseal(&s.secret)?;
        let reg = unseal(&s.registration)?;
        let (tok, reg) = (keys::encrypt_secret(&tok)?, keys::encrypt_secret(&reg)?);
        with(|l| {
            if let Some(x) = l.iter_mut().find(|x| x.id == s.id) {
                x.secret = tok;
                x.registration = reg;
            }
            write(l);
        });
    }
    // Looked at on disk: not written (disk full), the lock's key is still needed.
    anyhow::ensure!(!read().iter().any(|s| lock::is_sealed(&s.secret) || lock::is_sealed(&s.registration)), "still sealed");
    Ok(())
}

/// Some server's secrets are sealed with the app lock.
pub fn any_sealed() -> bool {
    list().iter().any(|s| lock::is_sealed(&s.secret))
}

// ---------------------------------------------------------------- watching (main thread)

thread_local! {
    static WATCHERS: std::cell::RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Calls `f` whenever the servers change, while `owner` lives.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let w = owner.upcast_ref::<gtk::Widget>().downgrade();
    let _ = WATCHERS.try_with(|l| l.borrow_mut().push((w, crate::ui::release::tie(owner, std::rc::Rc::new(f) as std::rc::Rc<dyn Fn()>))));
}

fn changed() {
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f();
    }
}
