// SPDX-License-Identifier: GPL-3.0-only
//! Your Home Assistant servers: addresses (local and remote), trusted certificates, favourites and
//! notification choices in ~/.config/homectrl/servers.json; access and refresh tokens and the
//! mobile app registration in the same file, sealed:
//! - with the keyring's credentials key (keys.rs), or
//! - with the app lock's vault key (lock.rs) when the app lock is on and nothing for that server has
//!   to run in the background, so a locked HomeCtrl can't read its own tokens.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

/// There is a saved sign-in, but nothing opens it any more: only a new one helps.
#[derive(Debug)]
pub struct Unreadable(&'static str);
/// The same with the server's name, where it isn't on the screen.
#[derive(Debug)]
pub struct UnreadableOf(String);
impl std::fmt::Display for UnreadableOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for UnreadableOf {}
impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::t(self.0))
    }
}
impl std::error::Error for Unreadable {}

/// The servers, for every thread of the one HomeCtrl that runs (a second start only wakes the first). What was
/// found out over the network goes in with [swap].
static LIST: Mutex<Option<Vec<Server>>> = Mutex::new(None);
/// Counts signing in, signing out and removing: what began before one of those isn't kept after it.
static SIGN_INS: AtomicU64 = AtomicU64::new(0);

pub fn path() -> std::path::PathBuf {
    prefs::dir().join("servers.json")
}

fn read() -> Vec<Server> {
    let mut list: Vec<Server> = crate::intact::load(&path());
    // (Of a damaged row there may be too little left to be a server.)
    list.retain(|s| !s.id.is_empty() && !(s.internal_url.is_empty() && s.external_url.is_empty()));
    list
}

fn with<T>(f: impl FnOnce(&mut Vec<Server>) -> T) -> T {
    let mut g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let list = g.get_or_insert_with(read);
    f(list)
}

fn write_to(path: &std::path::Path, list: &[Server]) -> bool {
    serde_json::to_vec_pretty(list).is_ok_and(|j| crate::intact::write(path, &j).is_ok())
}

fn write(list: &[Server]) -> bool {
    write_to(&path(), list)
}

/// `f` on the list, only when the result gets on disk; else false, and `list` is as it was.
fn commit(path: &std::path::Path, list: &mut Vec<Server>, f: impl FnOnce(&mut Vec<Server>)) -> bool {
    let mut next = list.clone();
    f(&mut next);
    let ok = write_to(path, &next);
    if ok {
        *list = next;
    }
    ok
}

/// `f` on the server `from.id`, only while its sealed parts are still those of `from`: a sign-out or another
/// sign-in since then stays as it is. False: nothing was written.
fn swap(path: &std::path::Path, list: &mut Vec<Server>, from: &Server, f: impl FnOnce(&mut Server)) -> bool {
    let Some(i) = list.iter().position(|s| s.id == from.id && s.secret == from.secret && s.registration == from.registration) else { return false };
    commit(path, list, |l| f(&mut l[i]))
}

/// Reads the file again.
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

/// When no other server than `id` is signed in, what was kept of a damaged list goes first: it holds sign-ins.
/// False: some of it can't go.
fn last_may_go(path: &std::path::Path, list: &[Server], id: &str) -> bool {
    list.iter().any(|s| s.id != id && !s.secret.is_empty()) || super::kept_copies::delete(path)
}

/// Forgets server `id`. False: not on disk (full), so the server is still here.
pub fn remove(id: &str) -> bool {
    // (The last sign-in takes what was kept of a damaged list along.)
    if !with(|l| last_may_go(&path(), l, id) && commit(&path(), l, |l| l.retain(|s| s.id != id))) {
        return false;
    }
    SIGN_INS.fetch_add(1, Ordering::SeqCst);
    if prefs::load().active_server == id {
        prefs::update(|p| p.active_server.clear());
    }
    changed();
    true
}

/// Forgets the sign-in of server `id`, which stays in the list. False: not on disk (full), so still signed in.
pub fn sign_out(id: &str) -> bool {
    let ok = with(|l| {
        last_may_go(&path(), l, id) && commit(&path(), l, |l| {
            for s in l.iter_mut().filter(|s| s.id == id) {
                s.secret.clear();
                s.registration.clear();
                s.notify_target = false;
                s.report_sensors = false;
            }
        })
    });
    if ok {
        SIGN_INS.fetch_add(1, Ordering::SeqCst);
        changed();
    }
    ok
}

// ---------------------------------------------------------------- sealing

/// The app lock is being turned off: nothing may be sealed with it any more, as its key goes in a moment.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// [LEAVING] for as long as this lives.
struct Leaving;

impl Leaving {
    fn new() -> Leaving {
        LEAVING.store(true, Ordering::SeqCst);
        Leaving
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        LEAVING.store(false, Ordering::SeqCst);
    }
}

/// (A change that came in between is seen by [swap]: every secret is written anew when the lock goes.)
fn seal_for(s: &Server, plain: &str) -> anyhow::Result<String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    if lock::enabled() && !LEAVING.load(Ordering::SeqCst) && !s.background() {
        return lock::seal(plain).ok_or_else(|| anyhow::Error::new(Locked));
    }
    keys::encrypt_secret(plain)
}

fn unseal(v: &str) -> anyhow::Result<String> {
    if v.is_empty() {
        return Ok(String::new());
    }
    if lock::is_sealed(v) {
        let (at, was_open) = (lock::locks(), lock::is_open());
        return lock::open(v).ok_or_else(|| {
            // (A lock that was lost took its key along; and open all the time, its key doesn't open this one: no PIN does.)
            if !lock::enabled() || was_open && lock::is_open() && lock::locks() == at { anyhow::Error::new(Unreadable(BROKEN)) } else { anyhow::Error::new(Locked) }
        });
    }
    match keys::decrypt_secret(v) {
        Ok(Some(p)) if !p.is_empty() => Ok(p),
        Ok(_) => Err(anyhow::Error::new(Unreadable(KEY_GONE))),
        Err(()) => Err(anyhow::Error::new(Silent)),
    }
}

const KEY_GONE: &str = "The key to your sign-in is gone from this phone's keyring. Sign out of this server and sign in again.";
const BROKEN: &str = "What this phone saved of your sign-in can't be read. Sign out of this server and sign in again.";

pub fn tokens(id: &str) -> anyhow::Result<Tokens> {
    let s = get(id).ok_or_else(|| anyhow::anyhow!("no server"))?;
    let plain = unseal(&s.secret)?;
    if plain.is_empty() {
        return Ok(Tokens::default());
    }
    // (Not "signed out".)
    serde_json::from_str(&plain).map_err(|_| anyhow::Error::new(Unreadable(BROKEN)))
}

/// The sign-in `t` sealed for `s`. It asks the keyring, so not on the main thread; nothing is changed yet.
pub fn seal_tokens(s: &Server, t: &Tokens) -> anyhow::Result<String> {
    seal_for(s, &serde_json::to_string(t)?)
}

/// Saves a server with its sealed sign-in in one go. false: it isn't on disk (full), and the list is as it was.
pub fn save_signed_in(s: &Server) -> bool {
    let saved = with(|l| {
        // Sealed with the app lock, which went off meanwhile: nothing could open it any more. (Sign in again.)
        if lock::is_sealed(&s.secret) && (LEAVING.load(Ordering::SeqCst) || !lock::enabled()) {
            return false;
        }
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
        SIGN_INS.fetch_add(1, Ordering::SeqCst);
        changed();
    }
    saved
}

fn holds(on_disk: &[Server], s: &Server) -> bool {
    on_disk.iter().any(|x| x.id == s.id && x.secret == s.secret)
}

/// What a refresh gave for the sign-in with the sealed secret `was`, which has to be there still: signed out
/// or signed in anew since then, nothing is written. The new sealed secret when it is saved.
pub fn refreshed(id: &str, was: &str, t: &Tokens) -> anyhow::Result<Option<String>> {
    if was.is_empty() {
        return Ok(None);
    }
    let Some(s) = get(id).filter(|s| s.secret == was) else { return Ok(None) };
    let sealed = seal_tokens(&s, t)?;
    Ok(with(|l| swap(&path(), l, &s, |x| x.secret = sealed.clone())).then_some(sealed))
}

pub fn registration(id: &str) -> Option<Registration> {
    saved_registration(id).ok().flatten()
}

/// The registration; Ok(None) when there is none. Err: there is one, but it can't be read now.
pub fn saved_registration(id: &str) -> anyhow::Result<Option<Registration>> {
    let Some(s) = get(id).filter(|s| !s.registration.is_empty()) else { return Ok(None) };
    // (Not "none": Home Assistant would get this phone a second time.)
    serde_json::from_str(&unseal(&s.registration)?).map(Some).map_err(|_| anyhow::Error::new(Unreadable(BROKEN)))
}

/// Which sign-in and registration something over the network began with.
pub struct Began {
    id: String,
    sign_in: u64,
    registration: String,
}

/// None: not signed in.
pub fn began(id: &str) -> Option<Began> {
    let sign_in = SIGN_INS.load(Ordering::SeqCst);
    let s = get(id).filter(Server::signed_in)?;
    Some(Began { id: s.id, sign_in, registration: s.registration })
}

/// Saves the registration, or forgets it (None). Err: it isn't saved, also because you signed out or in since `from`.
pub fn set_registration(from: &mut Began, r: Option<&Registration>) -> anyhow::Result<()> {
    let still = |s: &Server| s.signed_in() && s.registration == from.registration && SIGN_INS.load(Ordering::SeqCst) == from.sign_in;
    // (Again when only the way it is sealed changed meanwhile.)
    for _ in 0..3 {
        let Some(s) = get(&from.id).filter(&still) else { break };
        let sealed = match r {
            Some(r) => seal_for(&s, &serde_json::to_string(r)?)?,
            None => String::new(),
        };
        if with(|l| swap(&path(), l, &s, |x| x.registration = sealed.clone())) {
            from.registration = sealed;
            return Ok(());
        }
    }
    anyhow::bail!("{}", crate::i18n::t("This couldn't be saved. Is this phone's storage full?"))
}

/// Seals the secrets of server `id` anew with `seal`, from what is there now.
fn seal_again(id: &str, seal: impl Fn(&Server, &str) -> anyhow::Result<String>) -> anyhow::Result<()> {
    // (Again when a refresh came in between; what was signed out of meanwhile stays empty.)
    for _ in 0..3 {
        let Some(s) = get(id) else { return Ok(()) };
        let (tok, reg) = (seal(&s, &unseal(&s.secret)?)?, seal(&s, &unseal(&s.registration)?)?);
        if with(|l| swap(&path(), l, &s, |x| (x.secret, x.registration) = (tok, reg))) {
            return Ok(());
        }
    }
    anyhow::bail!("not saved")
}

/// Seals every server's secrets the way it should be now (after the app lock or a background
/// setting changed). Needs the vault open for secrets sealed with it.
pub fn reseal_all() -> anyhow::Result<()> {
    // (One that can't be read stays as it is, and doesn't keep the others from being sealed.)
    let mut first = Ok(());
    for s in list() {
        let r = seal_again(&s.id, seal_for);
        if first.is_ok() {
            first = r;
        }
    }
    first
}

/// Turns the app lock off with `off` (true: it is off), after storing every secret without it. Whoever writes a secret
/// meanwhile, on any thread, does it without the lock too. Still on: they are sealed again, as before.
pub fn without_lock(off: impl FnOnce() -> bool) -> anyhow::Result<bool> {
    let leaving = Leaving::new();
    let off = unseal_all().map(|()| off());
    drop(leaving);
    if !matches!(off, Ok(true)) {
        // (While locked the next unlock does it.)
        let _ = reseal_all();
    }
    off
}

/// Everything goes back to the keyring's key.
fn unseal_all() -> anyhow::Result<()> {
    for s in list() {
        seal_again(&s.id, |_, plain| keys::encrypt_secret(plain)).map_err(|e| if e.is::<Unreadable>() { anyhow::Error::new(UnreadableOf(format!("{}: {e}", s.title()))) } else { e })?;
    }
    // Looked at on disk: not written (disk full), the lock's key is still needed.
    anyhow::ensure!(!read().iter().any(|s| lock::is_sealed(&s.secret) || lock::is_sealed(&s.registration)), "still sealed");
    Ok(())
}

/// Test hook: CTRL_TEST_GAP=30 goes on renewing the sign-in for that many seconds from the PIN on that turns the lock off, and says
/// each time whether it is sealed.
#[cfg(feature = "testhooks")]
pub fn test_gap() {
    let Some(n) = std::env::var("CTRL_TEST_GAP").ok().and_then(|v| v.parse::<u32>().ok()) else { return };
    std::thread::spawn(move || {
        for i in 0..n * 2 {
            let Some(s) = list().into_iter().find(Server::signed_in) else { return };
            let sealed = lock::is_sealed(&s.secret);
            let renewed = tokens(&s.id).and_then(|t| refreshed(&s.id, &s.secret, &t));
            println!("TEST gap {i}: lock on {}, open {}, sign-in sealed {sealed}, renewed {}", lock::enabled(), lock::is_open(), matches!(renewed, Ok(Some(_))));
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// (The build machine is root, whom a folder without write permission doesn't stop: only this thread isn't.)
    #[test]
    fn a_server_that_can_not_be_removed_stays() {
        use std::os::unix::fs::PermissionsExt;
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> i32;
        }
        unsafe { setfsuid(65534) };
        let d = std::env::temp_dir().join(format!("homectrl-servers-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("servers.json");
        let mut l: Vec<Server> = ["a", "b"].iter().map(|i| Server { id: i.to_string(), secret: "x".into(), ..Default::default() }).collect();
        assert!(write_to(&p, &l));
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(std::fs::write(d.join("x"), "x").is_err(), "nothing can be written here");
        assert!(!commit(&p, &mut l, |l| l.retain(|s| s.id != "a")));
        assert_eq!((l.len(), crate::intact::load::<Vec<Server>>(&p).len()), (2, 2), "here and on disk");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(commit(&p, &mut l, |l| l.retain(|s| s.id != "a")));
        assert_eq!((l.len(), crate::intact::load::<Vec<Server>>(&p).len()), (1, 1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_ends_after_a_sign_out_changes_nothing() {
        let d = std::env::temp_dir().join(format!("homectrl-late-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("servers.json");
        let on_disk = || crate::intact::load::<Vec<Server>>(&p);
        let one = |secret: &str| Server { id: "a".into(), internal_url: "http://ha.example.org".into(), secret: secret.into(), registration: "r1".into(), ..Default::default() };
        // The refresh began with this sign-in.
        let from = one("s1");
        let mut l = vec![from.clone()];
        assert!(swap(&p, &mut l, &from, |x| x.secret = "s2".into()));
        assert_eq!((l[0].secret.as_str(), on_disk()[0].secret.as_str()), ("s2", "s2"));
        // Signed out, signed out of the registration only, signed in anew, removed.
        for now in [vec![Server { registration: String::new(), ..one("") }], vec![Server { registration: String::new(), ..one("s1") }], vec![one("s9")], vec![]] {
            let mut l = now.clone();
            assert!(write_to(&p, &l));
            assert!(!swap(&p, &mut l, &from, |x| x.secret = "late".into()));
            assert!(l == now && on_disk() == now, "here and on disk");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
