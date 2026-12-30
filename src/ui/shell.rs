// SPDX-License-Identifier: GPL-3.0-only
//! The main screen: Home Assistant's own pages, from your server, in a web view (WebKitGTK), with
//! HomeCtrl around it: a start screen in the page's colours, HomeCtrl's own page when the server
//! can't be reached, and the rules that keep the web view to your server.
//!
//! Only the active server's two addresses may fill the page, talk to HomeCtrl or get an access
//! token; other websites open in the browser; what a dashboard embeds from elsewhere loads
//! without any of that. Each server keeps its cookies, storage and cache in a folder of its own
//! under HomeCtrl's private folder, deleted when you sign out.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};
use webkit6::prelude::*;

use crate::api::ApiError;
use crate::data::{prefs, servers};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::web::{self, Main, Msg, Target};

/// How long the window may be out of sight before the page is told to close its connection.
const FREEZE_AFTER_SECS: u32 = 15;

#[derive(Clone, PartialEq)]
enum State {
    Loading,
    Ready,
    Failed { text: String, signed_out: bool, address: Option<String> },
    /// The keyring doesn't answer: the page waits for its token, and it is asked for again.
    Silent,
}

struct Shell {
    win: Window,
    stack: gtk::Stack,
    holder: gtk::Box,
    splash: gtk::Box,
    failed_title: gtk::Label,
    failed_text: gtk::Label,
    failed_server: gtk::Label,
    retry: gtk::Button,
    sign_in: gtk::Button,
    browser: gtk::Button,
    view: RefCell<Option<webkit6::WebView>>,
    session: RefCell<Option<webkit6::NetworkSession>>,
    server: RefCell<Option<String>>,
    origins: RefCell<Vec<String>>,
    pins: RefCell<std::collections::BTreeMap<String, String>>,
    secret: RefCell<String>,
    base: RefCell<Option<String>>,
    state: RefCell<State>,
    connected: Cell<bool>,
    /// While [Self::set_state] shows that the saved sign-in can't be opened any more.
    unreadable: Cell<bool>,
    on_local: Cell<bool>,
    pending: RefCell<Option<Target>>,
    locked_auth: Cell<bool>,
    /// The page waits for its token.
    asking: Cell<bool>,
    frozen: Cell<bool>,
    held: Cell<bool>,
    freeze_timer: RefCell<Option<glib::SourceId>>,
    ready_timer: RefCell<Option<glib::SourceId>>,
    command_id: Cell<i64>,
    generation: Cell<u64>,
    started: std::time::Instant,
    timed: Cell<bool>,
}

thread_local! {
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
}

fn shell() -> Option<Rc<Shell>> {
    SHELL.with(|s| s.borrow().clone())
}

/// Whether Home Assistant's page says it is connected, and over the local address.
pub fn status() -> Option<(bool, bool, bool, bool)> {
    let s = shell()?;
    let st = s.state.borrow().clone();
    Some((s.connected.get(), s.on_local.get(), matches!(st, State::Failed { signed_out: false, .. }), matches!(st, State::Failed { signed_out: true, .. })))
}

fn safe_id(id: &str) -> String {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    if safe.is_empty() { "server".into() } else { safe }
}

/// The folder where the pages of server `id` keep their data. Its name is made anew after every
/// sign-out (kept in `<id>.name` beside it), so a new sign-in never meets the old one's data, also
/// when the web view's processes of the old one are still closing.
fn web_dir(id: &str) -> PathBuf {
    let root = prefs::dir().join("web");
    let pointer = root.join(format!("{}.name", safe_id(id)));
    let name = std::fs::read_to_string(&pointer).ok().map(|s| s.trim().to_string()).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let name = name.unwrap_or_else(|| {
        let n = format!("{}-{}", safe_id(id), hex::encode(rand::random::<[u8; 6]>()));
        let _ = crate::data::guard::private_dir(&root);
        let _ = crate::data::guard::write_private(&pointer, n.as_bytes());
        n
    });
    root.join(name)
}

/// Deletes everything the pages of server `id` stored, now and once more a moment later (the web
/// view's processes may still be writing while they close).
fn wipe(id: &str) {
    let root = prefs::dir().join("web");
    let pointer = root.join(format!("{}.name", safe_id(id)));
    if !pointer.exists() {
        return;
    }
    let dir = web_dir(id);
    let _ = std::fs::remove_file(&pointer);
    let _ = std::fs::remove_dir_all(&dir);
    glib::timeout_add_seconds_local_once(3, move || {
        let _ = std::fs::remove_dir_all(&dir);
    });
}

fn look_file(id: &str) -> PathBuf {
    web_dir(id).join("look")
}

/// The page's background colour as last seen, for a start screen that already looks like it.
fn saved_look(id: &str) -> Option<gtk::gdk::RGBA> {
    let s = std::fs::read_to_string(look_file(id)).ok()?;
    let (r, g, b) = web::css_colour(s.lines().next()?)?;
    Some(gtk::gdk::RGBA::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0))
}

fn last_base(id: &str) -> Option<String> {
    std::fs::read_to_string(web_dir(id).join("base")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn save_base(id: &str, base: &str) {
    let d = web_dir(id);
    let _ = crate::data::guard::private_dir(&d);
    let _ = crate::data::guard::write_private(&d.join("base"), base.as_bytes());
}

/// The main page ("home"): the web view, the start screen over it, and HomeCtrl's own page for
/// when Home Assistant's can't be shown.
pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(160);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add_named(&holder, Some("web"));

    let splash = gtk::Box::new(gtk::Orientation::Vertical, 18);
    splash.set_valign(gtk::Align::Fill);
    splash.add_css_class("shell-splash");
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 18);
    inner.set_valign(gtk::Align::Center);
    inner.set_vexpand(true);
    let name = gtk::Label::new(Some("HomeCtrl"));
    name.add_css_class("title-3");
    let spin = adw::Spinner::new();
    spin.set_size_request(28, 28);
    spin.set_halign(gtk::Align::Center);
    inner.append(&name);
    inner.append(&spin);
    splash.append(&inner);
    stack.add_named(&splash, Some("splash"));

    let failed = gtk::Box::new(gtk::Orientation::Vertical, 12);
    failed.set_valign(gtk::Align::Center);
    failed.set_margin_start(28);
    failed.set_margin_end(28);
    let icon = gtk::Image::from_icon_name("network-offline-symbolic");
    icon.set_pixel_size(56);
    icon.add_css_class("dim-label");
    let failed_title = widgets::label("", &["title-2"]);
    failed_title.set_justify(gtk::Justification::Center);
    failed_title.set_halign(gtk::Align::Center);
    let failed_text = widgets::label("", &["body"]);
    failed_text.set_justify(gtk::Justification::Center);
    failed_text.set_halign(gtk::Align::Center);
    failed_text.add_css_class("dim-label");
    let failed_server = widgets::label("", &["meta"]);
    failed_server.set_halign(gtk::Align::Center);
    let retry = widgets::strong_button(t("Try again"));
    let sign_in = widgets::strong_button(t("Sign in again"));
    let browser = widgets::secondary_button(t("Open in browser"));
    let more = widgets::secondary_button(t("Servers and settings"));
    failed.append(&icon);
    failed.append(&failed_title);
    failed.append(&failed_text);
    failed.append(&failed_server);
    failed.append(&retry);
    failed.append(&sign_in);
    failed.append(&browser);
    failed.append(&more);
    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(420);
    clamp.set_child(Some(&failed));
    stack.add_named(&widgets::scroll(&clamp), Some("failed"));
    stack.set_visible_child_name("splash");

    let s = Rc::new(Shell {
        win: win.clone(),
        stack: stack.clone(),
        holder,
        splash,
        failed_title,
        failed_text,
        failed_server,
        retry: retry.clone(),
        sign_in: sign_in.clone(),
        browser: browser.clone(),
        view: RefCell::new(None),
        session: RefCell::new(None),
        server: RefCell::new(None),
        origins: RefCell::new(Vec::new()),
        pins: RefCell::new(Default::default()),
        secret: RefCell::new(String::new()),
        base: RefCell::new(None),
        state: RefCell::new(State::Loading),
        connected: Cell::new(false),
        unreadable: Cell::new(false),
        on_local: Cell::new(false),
        pending: RefCell::new(None),
        locked_auth: Cell::new(false),
        asking: Cell::new(false),
        frozen: Cell::new(false),
        held: Cell::new(false),
        freeze_timer: RefCell::new(None),
        ready_timer: RefCell::new(None),
        command_id: Cell::new(1000),
        generation: Cell::new(0),
        started: std::time::Instant::now(),
        timed: Cell::new(false),
    });
    // A window made again (after it was closed with HomeCtrl still running) starts a new page.
    if let Some(old) = SHELL.with(|c| c.replace(Some(s.clone()))) {
        old.destroy_view();
    }
    retry.connect_clicked(|_| {
        // (The keyring's question was refused: it is asked once more.)
        crate::data::guard::ask_again();
        reload();
    });
    // The address that failed, in the browser: to see what the server says there.
    browser.connect_clicked(|_| {
        let Some(s) = shell() else { return };
        let address = match &*s.state.borrow() {
            State::Failed { address: Some(a), .. } => a.lines().next().unwrap_or("").to_string(),
            _ => return,
        };
        if web::origin(&address).is_some() {
            s.open_outside(&address);
        }
    });
    {
        let w = win.clone();
        sign_in.connect_clicked(move |_| {
            let id = shell().and_then(|s| s.server.borrow().clone());
            crate::ui::signin::open(&w, id.as_deref());
        });
    }
    {
        let w = win.clone();
        more.connect_clicked(move |_| crate::ui::you::open(&w));
    }

    let page = adw::NavigationPage::builder().title("HomeCtrl").tag("home").child(&stack).build();
    // Behind another screen of HomeCtrl the page only stops drawing; out of sight altogether it
    // goes quiet (see `set_away`).
    {
        let s2 = Rc::downgrade(&s);
        page.connect_destroy(move |_| {
            if let Some(s) = s2.upgrade() {
                s.destroy_view();
                SHELL.with(|c| {
                    if c.borrow().as_ref().is_some_and(|cur| Rc::ptr_eq(cur, &s)) {
                        c.replace(None);
                    }
                });
            }
        });
    }
    // Alt+Left and the Back key go back through Home Assistant's pages.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|_, key, _, mods| {
        let back = key == gtk::gdk::Key::Back || key == gtk::gdk::Key::Left && mods.contains(gtk::gdk::ModifierType::ALT_MASK);
        if back && go_back() { glib::Propagation::Stop } else { glib::Propagation::Proceed }
    });
    stack.add_controller(keys);

    if let Some(srv) = servers::active() {
        s.show(&srv);
    }
    page
}

/// Shows the active server (after a change of server, address, certificate or sign-in).
pub fn use_active() {
    if let (Some(s), Some(srv)) = (shell(), servers::active()) {
        s.show(&srv);
    }
}

/// Loads the page again (Try again, Reload).
pub fn reload() {
    if let Some(s) = shell() {
        let srv = s.server.borrow().clone().and_then(|id| servers::get(&id)).or_else(servers::active);
        if let Some(srv) = srv {
            s.load(&srv, false);
        }
    }
}

/// Unlocked: a page that waited for its token gets it; a load that stopped at the lock starts.
pub fn on_unlocked() {
    let Some(s) = shell() else { return };
    if s.locked_auth.replace(false) {
        s.answer_auth(false);
    } else if *s.state.borrow() == State::Loading && s.view.borrow().as_ref().is_none_or(|v| v.uri().is_none()) {
        reload();
    }
}

/// The server was signed out of or removed: its page and everything the page stored go.
pub fn forget(id: &str) {
    if let Some(s) = shell()
        && s.server.borrow().as_deref() == Some(id)
    {
        s.destroy_view();
        s.server.replace(None);
        s.set_state(State::Loading);
    }
    wipe(id);
}

/// Opens what a link, a desktop action or a notification points at inside Home Assistant's
/// pages, now or as soon as the page is ready.
pub fn open(target: Target) {
    let Some(s) = shell() else { return };
    if *s.state.borrow() == State::Ready { s.go(target) } else { s.pending.replace(Some(target)); }
}

/// Back inside Home Assistant's pages; false when there is nowhere to go.
pub fn go_back() -> bool {
    let Some(s) = shell() else { return false };
    let Some(v) = s.view.borrow().clone() else { return false };
    if *s.state.borrow() == State::Ready && v.can_go_back() {
        v.go_back();
        return true;
    }
    false
}

/// The window is out of sight (`away`) or back: out of sight, the page is told to close its
/// connection a moment later, so nothing runs until you come back.
pub fn set_away(away: bool) {
    let Some(s) = shell() else { return };
    crate::debug(if away { "shell: out of sight" } else { "shell: in sight" });
    if let Some(id) = s.freeze_timer.take() {
        id.remove();
    }
    s.hold_capture(away);
    if !away {
        if s.frozen.replace(false) {
            s.run("document.dispatchEvent(new Event('resume'));");
        }
        return;
    }
    if s.frozen.get() || s.view.borrow().is_none() {
        return;
    }
    let s2 = Rc::downgrade(&s);
    let id = glib::timeout_add_seconds_local_once(FREEZE_AFTER_SECS, move || {
        if let Some(s) = s2.upgrade() {
            s.freeze_timer.replace(None);
            s.frozen.set(true);
            crate::debug("shell: page told to close its connection");
            s.run("document.dispatchEvent(new Event('freeze'));");
        }
    });
    s.freeze_timer.replace(Some(id));
}

/// Pauses what the page plays (camera pictures, sound), also inside its components, and plays the same again.
const PAUSE_MEDIA: &str = "(function(){const h=window.__homectrlPaused=window.__homectrlPaused||new Set();const w=r=>{r.querySelectorAll('*').forEach(e=>{if(e instanceof HTMLMediaElement&&!e.paused){h.add(e);e.pause();}if(e.shadowRoot)w(e.shadowRoot);});};w(document);})();";
const PLAY_MEDIA: &str = "(function(){const h=window.__homectrlPaused;if(!h)return;h.forEach(e=>{if(e.isConnected)e.play().catch(()=>{});});h.clear();})();";

impl Shell {
    /// Out of sight, a camera or microphone the page may use hears and sees nothing, and what it plays
    /// pauses; both go on when you're back.
    fn hold_capture(&self, away: bool) {
        use webkit6::MediaCaptureState::{Active, Muted};
        if self.held.replace(away) == away {
            return;
        }
        let view = self.view.borrow().clone();
        let Some(v) = view else { return };
        let (from, to) = if away { (Active, Muted) } else { (Muted, Active) };
        if v.microphone_capture_state() == from {
            v.set_microphone_capture_state(to);
        }
        if v.camera_capture_state() == from {
            v.set_camera_capture_state(to);
        }
        self.run(if away { PAUSE_MEDIA } else { PLAY_MEDIA });
    }

    fn set_state(&self, st: State) {
        match &st {
            State::Loading => self.stack.set_visible_child_name("splash"),
            State::Ready => self.stack.set_visible_child_name("web"),
            State::Silent => {
                self.failed_title.set_label(t("Your sign-in can't be read now"));
                self.failed_text.set_label(t("This phone's keyring isn't answering, and it keeps your sign-in. You're not signed out: HomeCtrl goes on by itself when the keyring answers."));
                self.browser.set_visible(false);
                self.failed_server.set_label("");
                self.retry.set_visible(true);
                self.sign_in.set_visible(false);
                self.stack.set_visible_child_name("failed");
            }
            State::Failed { text, signed_out, address } => {
                self.failed_title.set_label(if *signed_out && self.unreadable.get() { t("Your sign-in can't be read now") } else if *signed_out { t("Signed out") } else { t("Can't reach Home Assistant") });
                self.failed_text.set_label(text);
                // Which address was asked: the server's name alone doesn't say whether it was the local or the remote one.
                let name = self.server.borrow().clone().and_then(|id| servers::get(&id)).map(|s| s.title()).unwrap_or_default();
                let shown = address.clone().filter(|_| !signed_out);
                self.browser.set_visible(shown.is_some());
                self.failed_server.set_label(&shown.unwrap_or(name));
                self.retry.set_visible(!signed_out);
                self.sign_in.set_visible(*signed_out);
                self.stack.set_visible_child_name("failed");
            }
        }
        self.state.replace(st);
    }

    fn show(self: &Rc<Self>, srv: &servers::Server) {
        let same = self.server.borrow().as_deref() == Some(srv.id.as_str()) && *self.origins.borrow() == web::origins(srv) && *self.pins.borrow() == srv.pins && self.view.borrow().is_some();
        if same && !matches!(*self.state.borrow(), State::Failed { .. } | State::Silent) {
            return;
        }
        self.load(srv, !same);
    }

    fn destroy_view(&self) {
        if let Some(id) = self.ready_timer.take() {
            id.remove();
        }
        if let Some(id) = self.freeze_timer.take() {
            id.remove();
        }
        if let Some(v) = self.view.take() {
            v.stop_loading();
            self.holder.remove(&v);
            v.try_close();
        }
        self.session.replace(None);
        self.frozen.set(false);
        self.connected.set(false);
    }

    fn load(self: &Rc<Self>, srv: &servers::Server, fresh: bool) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        if fresh || self.server.borrow().as_deref() != Some(srv.id.as_str()) {
            self.destroy_view();
        }
        self.server.replace(Some(srv.id.clone()));
        self.origins.replace(web::origins(srv));
        self.pins.replace(srv.pins.clone());
        self.connected.set(false);
        self.set_state(State::Loading);
        if !srv.signed_in() {
            self.set_state(State::Failed { text: ApiError::SignedOut.message(), signed_out: true, address: None });
            return;
        }
        if crate::data::lock::enabled() && !crate::data::lock::is_open() {
            // Behind the lock nothing loads; `on_unlocked` starts it.
            return;
        }
        if self.view.borrow().is_none() {
            self.create_view(srv);
        }
        let Some(view) = self.view.borrow().clone() else { return };
        // The address that worked last time loads at once; both addresses are asked meanwhile, and
        // the page moves when that one no longer answers.
        let urls = srv.urls();
        let local = srv.internal_url.trim().trim_end_matches('/').to_string();
        let last = last_base(&srv.id).filter(|b| urls.contains(b));
        if let Some(b) = &last {
            self.base.replace(Some(b.clone()));
            self.on_local.set(*b == local);
            view.load_uri(&format!("{b}/?external_auth=1"));
        }
        let me = Rc::downgrade(self);
        let id = srv.id.clone();
        rt::spawn_local(async move {
            let Some(session) = crate::api::session(&id) else { return };
            let s2 = session.clone();
            let found = rt::run(async move {
                s2.reset_base();
                s2.connect_quickly().await
            })
            .await;
            let Some(me) = me.upgrade() else { return };
            if me.generation.get() != generation {
                return;
            }
            match found {
                Ok(u) => {
                    let now = u.as_str().trim_end_matches('/').to_string();
                    save_base(&id, &now);
                    let local_stopped = last.as_ref().is_some_and(|l| *l != now && *l == local);
                    if last.is_none() || local_stopped {
                        me.base.replace(Some(now.clone()));
                        me.on_local.set(session.on_local());
                        if let Some(v) = me.view.borrow().as_ref() {
                            v.load_uri(&format!("{now}/?external_auth=1"));
                        }
                    }
                }
                Err(e) => {
                    // Neither address answers.
                    if let Some(v) = me.view.borrow().as_ref() {
                        v.stop_loading();
                    }
                    me.set_state(State::Failed { text: e.message(), signed_out: false, address: Some(urls.join("\n")) });
                }
            }
        });
    }

    fn create_view(self: &Rc<Self>, srv: &servers::Server) {
        let dir = web_dir(&srv.id);
        let (data, cache) = (dir.join("data"), dir.join("cache"));
        for d in [&dir, &data, &cache] {
            let _ = crate::data::guard::private_dir(d);
        }
        let session = webkit6::NetworkSession::new(data.to_str(), cache.to_str());
        // Tracking prevention on, no cookies for other sites' frames, certificate errors stop the load.
        session.set_itp_enabled(true);
        session.set_tls_errors_policy(webkit6::TLSErrorsPolicy::Fail);
        if let Some(c) = session.cookie_manager() {
            c.set_accept_policy(webkit6::CookieAcceptPolicy::NoThirdParty);
        }
        {
            let me = Rc::downgrade(self);
            session.connect_download_started(move |_, d| {
                if let Some(me) = me.upgrade() {
                    me.download(d);
                }
            });
        }

        let settings = webkit6::Settings::new();
        settings.set_enable_javascript(true);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_allow_file_access_from_file_urls(false);
        settings.set_allow_universal_access_from_file_urls(false);
        settings.set_enable_developer_extras(cfg!(feature = "testhooks"));
        settings.set_media_playback_requires_user_gesture(false);
        settings.set_enable_media_stream(true);
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_enable_smooth_scrolling(true);
        settings.set_hardware_acceleration_policy(webkit6::HardwareAccelerationPolicy::Always);
        // Pages are never fetched ahead of time ("speculation rules", which a service in front of the
        // server such as Cloudflare's Speed Brain adds to every page, and prefetch links): Home
        // Assistant moves between its pages by itself, and Cloudflare answers 503 to such requests.
        if let Some(features) = webkit6::Settings::all_features() {
            for i in 0..features.length() {
                if let Some(feature) = features.get(i)
                    && feature.identifier().is_some_and(|id| web::AHEAD_OF_TIME_FEATURES.contains(&id.as_str()))
                {
                    settings.set_feature_enabled(&feature, false);
                }
            }
        }
        if let Some(ua) = settings.user_agent() {
            settings.set_user_agent(Some(&format!("{ua} HomeCtrl/{}", env!("CARGO_PKG_VERSION"))));
        }

        // Home Assistant's pages talk to HomeCtrl through `externalAppV2`, which this script puts
        // into the top frame of the server's own pages only. Its messages carry a secret made for
        // this web view, so a frame from another site can't pass for the page.
        let secret = hex::encode(rand::random::<[u8; 24]>());
        self.secret.replace(secret.clone());
        let ucm = webkit6::UserContentManager::new();
        let origins = self.origins.borrow().clone();
        // (WebKit's patterns name a scheme and a host, no port; the exact address is checked again for
        // every message, in `on_server_page`.)
        let mut patterns: Vec<String> = origins.iter().filter_map(|o| url::Url::parse(o).ok()).filter_map(|u| Some(format!("{}://{}/*", u.scheme(), u.host_str()?))).collect();
        patterns.dedup();
        let pats: Vec<&str> = patterns.iter().map(String::as_str).collect();
        ucm.add_script(&webkit6::UserScript::new(&web::bridge_js(&secret), webkit6::UserContentInjectedFrames::TopFrame, webkit6::UserScriptInjectionTime::Start, &pats, &[]));
        ucm.register_script_message_handler("homectrl", None);
        {
            let me = Rc::downgrade(self);
            ucm.connect_script_message_received(Some("homectrl"), move |_, value| {
                let Some(me) = me.upgrade() else { return };
                if !value.is_string() {
                    return;
                }
                let text = value.to_str();
                let secret = me.secret.borrow().clone();
                crate::debug(&format!("shell: message ({} bytes, secret {}, server page {})", text.len(), text.starts_with(secret.as_str()), me.on_server_page()));
                // Only while the page itself is the server's, and only with this web view's secret.
                if !me.on_server_page() {
                    return;
                }
                if let Some(m) = web::unwrap(&text, &secret).and_then(web::parse) {
                    me.on_message(m);
                }
            });
        }
        // Plain http from the internet is never fetched by a page (as HomeCtrl's own connections).
        {
            let store_dir = dir.join("filters");
            let _ = crate::data::guard::private_dir(&store_dir);
            if let Some(p) = store_dir.to_str() {
                let store = webkit6::UserContentFilterStore::new(p);
                let rules = glib::Bytes::from_owned(web::content_rules(&origins).into_bytes());
                let ucm2 = ucm.clone();
                store.save("plain-http", &rules, gio::Cancellable::NONE, move |r| {
                    if let Ok(filter) = r {
                        ucm2.add_filter(&filter);
                    }
                });
            }
        }

        let view = webkit6::WebView::builder().network_session(&session).user_content_manager(&ucm).settings(&settings).hexpand(true).vexpand(true).build();
        if let Some(c) = saved_look(&srv.id) {
            view.set_background_color(&c);
            self.paint_splash(Some(&c));
        } else {
            self.paint_splash(None);
        }

        // Only the server fills the page.
        {
            let me = Rc::downgrade(self);
            view.connect_decide_policy(move |_, decision, kind| {
                let Some(me) = me.upgrade() else { return false };
                match kind {
                    webkit6::PolicyDecisionType::NewWindowAction => {
                        // A link that wants a new window: the server's own pages open here, the rest in the browser.
                        if let Some(uri) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()).and_then(|a| a.request()).and_then(|r| r.uri()) {
                            match web::main(&uri, &me.origins.borrow()) {
                                Main::Server => {
                                    if let Some(v) = me.view.borrow().as_ref() {
                                        v.load_uri(&uri);
                                    }
                                }
                                Main::Outside => me.open_outside(&uri),
                                _ => {}
                            }
                        }
                        decision.ignore();
                        true
                    }
                    webkit6::PolicyDecisionType::Response => {
                        let Some(r) = decision.downcast_ref::<webkit6::ResponsePolicyDecision>() else { return false };
                        if !r.is_main_frame_main_resource() {
                            return false;
                        }
                        let uri = r.request().and_then(|q| q.uri()).map(|u| u.to_string()).unwrap_or_default();
                        if web::main(&uri, &me.origins.borrow()) != Main::Server {
                            decision.ignore();
                            return true;
                        }
                        // The server (or a proxy in front of a Home Assistant that is down) answered the
                        // page itself with an error: HomeCtrl's own page says so, with the status and the
                        // address, after the server's other address was tried.
                        let status = r.response().map(|x| x.status_code()).unwrap_or(0);
                        let loading = me.view.borrow().as_ref().and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
                        let ready = *me.state.borrow() == State::Ready;
                        if web::page_failed(status, &uri, &loading, ready) {
                            crate::debug(&format!("shell: the page itself failed with status {status}"));
                            decision.ignore();
                            me.retry_other_address(ApiError::Status(status as u16, None).message());
                            return true;
                        }
                        false
                    }
                    _ => false,
                }
            });
        }
        {
            let me = Rc::downgrade(self);
            view.connect_load_changed(move |v, ev| {
                let Some(me) = me.upgrade() else { return };
                let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
                match ev {
                    webkit6::LoadEvent::Started | webkit6::LoadEvent::Redirected => {
                        // The whole page is on its way somewhere else: stopped before anything is sent there.
                        match web::main(&uri, &me.origins.borrow()) {
                            Main::Server => {}
                            Main::Outside => {
                                v.stop_loading();
                                me.open_outside(&uri);
                            }
                            _ => v.stop_loading(),
                        }
                    }
                    webkit6::LoadEvent::Finished => {
                        // Home Assistant says when its first screen is drawn; a page that never does is
                        // shown after a while, so its own message can be read.
                        if *me.state.borrow() == State::Loading && me.on_server_page() {
                            me.schedule_ready(12);
                        }
                    }
                    _ => {}
                }
            });
        }
        // A self-signed certificate is accepted only when it is exactly the one you confirmed for
        // this address.
        {
            let me = Rc::downgrade(self);
            view.connect_load_failed_with_tls_errors(move |v, uri, cert, _| {
                let Some(me) = me.upgrade() else { return false };
                let Ok(u) = url::Url::parse(uri) else { return true };
                let key = crate::api::pin_key(&u);
                let pin = me.pins.borrow().get(&key).cloned();
                let der = cert.certificate().map(|b| b.to_vec()).unwrap_or_default();
                let matches = pin.as_ref().is_some_and(|p| !der.is_empty() && crate::api::tls::sha256(&der).eq_ignore_ascii_case(p));
                if matches && let (Some(host), Some(sess)) = (u.host_str(), me.session.borrow().as_ref()) {
                    sess.allow_tls_certificate_for_host(cert, host);
                    v.load_uri(uri);
                    return true;
                }
                if web::origin(uri).is_some_and(|o| me.origins.borrow().contains(&o)) {
                    let address = me.base.borrow().clone();
                    me.set_state(State::Failed { text: if pin.is_some() { ApiError::PinMismatch.message() } else { ApiError::UntrustedCertificate.message() }, signed_out: false, address });
                }
                true
            });
        }
        {
            let me = Rc::downgrade(self);
            view.connect_load_failed(move |v, _, uri, err| {
                let Some(me) = me.upgrade() else { return false };
                // Stopped on purpose (another website, the address changed): not a failure.
                if err.matches(webkit6::NetworkError::Cancelled) || err.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange) {
                    return true;
                }
                if v.uri().is_some_and(|cur| cur != uri) && *me.state.borrow() == State::Ready {
                    return true;
                }
                me.retry_other_address(err.message().to_string());
                true
            });
        }
        // The camera and the microphone: only for the server's own pages, and only after you said yes.
        {
            let me = Rc::downgrade(self);
            view.connect_permission_request(move |_, req| {
                let Some(me) = me.upgrade() else {
                    req.deny();
                    return true;
                };
                let Some(media) = req.downcast_ref::<webkit6::UserMediaPermissionRequest>() else {
                    req.deny();
                    return true;
                };
                if !me.on_server_page() {
                    req.deny();
                    return true;
                }
                let (audio, video) = (media.is_for_audio_device(), media.is_for_video_device());
                let what = match (audio, video) {
                    (true, true) => t("Let Home Assistant's page use the camera and the microphone?"),
                    (false, true) => t("Let Home Assistant's page use the camera?"),
                    _ => t("Let Home Assistant's page use the microphone?"),
                };
                let (yes, no) = (req.clone(), req.clone());
                let answered = Rc::new(Cell::new(false));
                let a2 = answered.clone();
                let dialog = adw::AlertDialog::new(Some(what), Some(t("Only this once. Home Assistant asks for it for things like Assist by voice or talking through a camera.")));
                dialog.add_responses(&[("no", t("Don't allow")), ("yes", t("Allow"))]);
                dialog.set_default_response(Some("no"));
                dialog.set_close_response("no");
                dialog.connect_response(None, move |_, r| {
                    if a2.replace(true) {
                        return;
                    }
                    if r == "yes" { yes.allow() } else { no.deny() }
                });
                dialog.present(Some(me.win.widget()));
                true
            });
        }
        {
            let me = Rc::downgrade(self);
            view.connect_web_process_terminated(move |_, _| {
                // The page's process went away (memory): the page is made again.
                if let Some(me) = me.upgrade() {
                    let srv = me.server.borrow().clone().and_then(|id| servers::get(&id));
                    me.destroy_view();
                    if let Some(srv) = srv {
                        me.load(&srv, false);
                    }
                }
            });
        }
        // No context menu with "Open in new window", "Inspect" and the like: this is an app.
        view.connect_context_menu(|_, _, _| true);

        self.holder.append(&view);
        self.view.replace(Some(view));
        self.session.replace(Some(session));
    }

    /// Whether the page showing is one of the server's own.
    fn on_server_page(&self) -> bool {
        let uri = self.view.borrow().as_ref().and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
        web::origin(&uri).is_some_and(|o| self.origins.borrow().contains(&o))
    }

    /// Runs a script in the page, only while the page is the server's own.
    fn run(&self, js: &str) {
        if !self.on_server_page() {
            return;
        }
        if let Some(v) = self.view.borrow().as_ref() {
            v.evaluate_javascript(js, None, None, gio::Cancellable::NONE, |_| {});
        }
    }

    fn paint_splash(&self, c: Option<&gtk::gdk::RGBA>) {
        let css = gtk::CssProvider::new();
        if let Some(c) = c {
            let dark = (0.299 * c.red() + 0.587 * c.green() + 0.114 * c.blue()) < 0.59;
            let fg = if dark { "#e6e6e6" } else { "#1c1c1c" };
            css.load_from_string(&format!(".shell-splash {{ background-color: {}; color: {fg}; }}", c.to_str()));
        }
        // One provider at a time for the splash.
        thread_local!(static CUR: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) });
        if let Some(d) = gtk::gdk::Display::default() {
            CUR.with(|cur| {
                if let Some(old) = cur.replace(Some(css.clone())) {
                    gtk::style_context_remove_provider_for_display(&d, &old);
                }
            });
            gtk::style_context_add_provider_for_display(&d, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        let _ = &self.splash;
    }

    fn on_message(self: &Rc<Self>, m: Msg) {
        crate::debug(&match &m {
            Msg::GetAuth { force } => format!("shell: page asks for a token (force {force})"),
            Msg::Revoke => "shell: page signs out".to_string(),
            Msg::Bus { kind, .. } => format!("shell: bus {kind}"),
        });
        match m {
            Msg::GetAuth { force } => self.answer_auth(force),
            Msg::Revoke => self.sign_out_from_page(),
            Msg::Bus { id, kind, payload } => match kind.as_str() {
                "config/get" => {
                    if let Some(id) = id {
                        self.run(&web::result_js(id, &web::config(env!("CARGO_PKG_VERSION"))));
                    }
                }
                "config_screen/show" => crate::ui::you::open(&self.win),
                "theme-update" => self.read_look(),
                "frontend/loaded" => {
                    self.read_look();
                    self.become_ready();
                }
                "connection-status" => match payload.get("event").and_then(Value::as_str) {
                    Some("connected") => {
                        self.connected.set(true);
                        if *self.state.borrow() == State::Loading {
                            self.schedule_ready(2);
                        }
                    }
                    Some("disconnected") => self.connected.set(false),
                    Some("auth-invalid") => self.set_state(State::Failed { text: ApiError::SignedOut.message(), signed_out: true, address: None }),
                    _ => {}
                },
                "haptic" => crate::app::haptic(match payload.get("hapticType").and_then(Value::as_str) {
                    Some("heavy" | "warning" | "failure") => crate::haptic::FIRM,
                    _ => crate::haptic::TOUCH,
                }),
                _ => {}
            },
        }
    }

    fn become_ready(self: &Rc<Self>) {
        if let Some(id) = self.ready_timer.take() {
            id.remove();
        }
        if *self.state.borrow() == State::Loading {
            self.set_state(State::Ready);
            if !self.timed.replace(true) {
                crate::debug(&format!("shell: ready {} ms after the window", self.started.elapsed().as_millis()));
            }
        }
        if let Some(target) = self.pending.take() {
            // The page's own start-up navigation settles first.
            let me = Rc::downgrade(self);
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                if let Some(me) = me.upgrade() {
                    me.go(target);
                }
            });
        }
    }

    fn schedule_ready(self: &Rc<Self>, secs: u32) {
        if let Some(id) = self.ready_timer.take() {
            id.remove();
        }
        let me = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local_once(secs, move || {
            if let Some(me) = me.upgrade() {
                me.ready_timer.replace(None);
                if me.asking.get() {
                    // Without its token the page has nothing to show yet.
                    return me.schedule_ready(12);
                }
                me.read_look();
                me.become_ready();
            }
        });
        self.ready_timer.replace(Some(id));
    }

    fn answer_auth(self: &Rc<Self>, force: bool) {
        let Some(id) = self.server.borrow().clone() else { return };
        let me = Rc::downgrade(self);
        let Some(session) = crate::api::session(&id) else { return };
        self.asking.set(true);
        // Said after 6 seconds when it's the keyring that takes so long; the request goes on.
        let (generation, weak) = (self.generation.get(), Rc::downgrade(self));
        glib::timeout_add_seconds_local_once(6, move || {
            if let Some(me) = weak.upgrade().filter(|m| m.generation.get() == generation && m.asking.get()) {
                if *me.state.borrow() == State::Loading && crate::data::keys::asking() {
                    me.set_state(State::Silent);
                }
            }
        });
        rt::spawn_local(async move {
            let got = rt::run(async move {
                session.connect_quickly().await?;
                session.token_for_page(force).await
            })
            .await;
            let Some(me) = me.upgrade() else { return };
            me.asking.set(matches!(got, Err(ApiError::Silent)));
            if me.server.borrow().as_deref() != Some(id.as_str()) {
                return;
            }
            crate::debug(&format!("shell: token {}", match &got { Ok((_, secs)) => format!("handed over, valid {secs} s"), Err(e) => format!("failed: {}", e.message()) }));
            match got {
                Ok((token, secs)) => {
                    if *me.state.borrow() == State::Silent {
                        me.set_state(State::Loading);
                        me.schedule_ready(12);
                    }
                    me.run(&web::token_js(&token, secs));
                }
                // The keyring doesn't answer: the page waits here too, and it is asked again.
                Err(ApiError::Silent) => {
                    if *me.state.borrow() == State::Loading || !me.connected.get() {
                        me.set_state(State::Silent);
                    }
                    let (generation, weak) = (me.generation.get(), Rc::downgrade(&me));
                    glib::timeout_add_seconds_local_once(3, move || {
                        // (Another page has asked for itself since.)
                        if let Some(me) = weak.upgrade().filter(|m| m.generation.get() == generation) {
                            me.answer_auth(force);
                        }
                    });
                }
                // Locked: the page waits; it gets its token after the unlock.
                Err(ApiError::Locked) => me.locked_auth.set(true),
                Err(e @ (ApiError::SignedOut | ApiError::Unauthorized | ApiError::Unreadable(_))) => {
                    me.run(&web::token_failed_js());
                    me.unreadable.set(matches!(e, ApiError::Unreadable(_)));
                    me.set_state(State::Failed { text: e.message(), signed_out: true, address: None });
                    me.unreadable.set(false);
                }
                Err(e) => {
                    me.run(&web::token_failed_js());
                    if matches!(*me.state.borrow(), State::Loading | State::Silent) {
                        let address = me.base.borrow().clone();
                        me.set_state(State::Failed { text: e.message(), signed_out: false, address });
                    }
                }
            }
        });
    }

    /// "Log out" in Home Assistant's profile page signs HomeCtrl out of this server.
    fn sign_out_from_page(&self) {
        let Some(id) = self.server.borrow().clone() else { return };
        self.run(&web::revoked_js(true));
        crate::ui::server::sign_out(&self.win, &id, false);
    }

    /// Reads the colours of Home Assistant's theme from the page, for the start screen.
    fn read_look(self: &Rc<Self>) {
        if !self.on_server_page() {
            return;
        }
        let Some(v) = self.view.borrow().clone() else { return };
        let me = Rc::downgrade(self);
        v.evaluate_javascript(LOOK_JS, None, None, gio::Cancellable::NONE, move |r| {
            let (Some(me), Ok(val)) = (me.upgrade(), r) else { return };
            let Ok(o) = serde_json::from_str::<Value>(&val.to_str()) else { return };
            let Some(bg) = o.get("bg").and_then(Value::as_str) else { return };
            let Some((r, g, b)) = web::css_colour(bg) else { return };
            let c = gtk::gdk::RGBA::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0);
            if let Some(v) = me.view.borrow().as_ref() {
                v.set_background_color(&c);
            }
            me.paint_splash(Some(&c));
            let Some(id) = me.server.borrow().clone() else { return };
            if std::fs::read_to_string(look_file(&id)).ok().as_deref().map(str::trim) != Some(bg) {
                let _ = crate::data::guard::write_private(&look_file(&id), bg.as_bytes());
            }
            // Who is signed in, for HomeCtrl's own pages.
            if let Some(user) = o.get("user").and_then(Value::as_str).filter(|u| !u.is_empty() && u.len() <= 80)
                && servers::get(&id).is_some_and(|s| s.user_name != user)
            {
                servers::update(&id, |s| s.user_name = user.to_string());
            }
        });
    }

    fn go(self: &Rc<Self>, target: Target) {
        let next = self.command_id.get() + 1;
        self.command_id.set(next);
        match target {
            Target::Path(p) => self.run(&web::command_js(next, "navigate", Some(json!({"path": p})))),
            Target::MoreInfo(id) => {
                if let Some(js) = web::more_info_js(&id) {
                    self.run(&js);
                }
            }
            Target::Notifications => self.run(&web::command_js(next, "notifications/show", None)),
            Target::Native(_) => {}
        }
    }

    /// The address in use stopped answering: the other one is tried before saying so.
    fn retry_other_address(self: &Rc<Self>, text: String) {
        let Some(id) = self.server.borrow().clone() else { return };
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let me = Rc::downgrade(self);
        rt::spawn_local(async move {
            let Some(session) = crate::api::session(&id) else { return };
            let s2 = session.clone();
            let found = rt::run(async move {
                s2.reset_base();
                s2.connect_quickly().await
            })
            .await;
            let Some(me) = me.upgrade() else { return };
            if me.generation.get() != generation {
                return;
            }
            let now = found.ok().map(|u| u.as_str().trim_end_matches('/').to_string());
            match now {
                Some(now) if me.base.borrow().as_deref() != Some(now.as_str()) => {
                    save_base(&id, &now);
                    me.base.replace(Some(now.clone()));
                    me.on_local.set(session.on_local());
                    me.set_state(State::Loading);
                    if let Some(v) = me.view.borrow().as_ref() {
                        v.load_uri(&format!("{now}/?external_auth=1"));
                    }
                }
                Some(_) => {
                    // The server answers HomeCtrl but the page didn't load: say what the web view said.
                    if let Some(v) = me.view.borrow().as_ref() {
                        v.stop_loading();
                    }
                    let address = me.base.borrow().clone();
                    me.set_state(State::Failed { text, signed_out: false, address });
                }
                None => {
                    let address = me.base.borrow().clone();
                    me.set_state(State::Failed { text: t("Can't reach your Home Assistant server. Check the address and that you're on the right network.").to_string(), signed_out: false, address });
                }
            }
        });
    }

    /// Another website or another app's link: out of HomeCtrl, without anything of the sign-in.
    fn open_outside(&self, uri: &str) {
        crate::ui::lock::expect_return();
        gtk::UriLauncher::new(uri).launch(Some(self.win.widget()), gio::Cancellable::NONE, |_| {});
    }

    /// A file from Home Assistant (a backup, a log, a snapshot) goes to the Downloads folder.
    fn download(self: &Rc<Self>, d: &webkit6::Download) {
        let me = Rc::downgrade(self);
        d.connect_decide_destination(move |d, suggested| {
            let dir = glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(|| glib::home_dir().join("Downloads"));
            let _ = std::fs::create_dir_all(&dir);
            let clean: String = suggested.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
            let clean = if clean.trim_matches('.').is_empty() { "home-assistant".to_string() } else { clean };
            let (stem, ext) = match clean.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (clean.clone(), String::new()),
            };
            let mut path = dir.join(&clean);
            let mut n = 1;
            while path.exists() {
                n += 1;
                path = dir.join(format!("{stem} ({n}){ext}"));
            }
            d.set_allow_overwrite(false);
            if let Some(p) = path.to_str() {
                d.set_destination(p);
            }
            if let Some(me) = me.upgrade() {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let (w, w2) = (me.win.clone(), me.win.clone());
                let name2 = name.clone();
                d.connect_finished(move |_| w.toast(&f("Saved in Downloads: {name}", &[("name", &name)])));
                d.connect_failed(move |_, _| w2.toast(&f("Couldn't download {name}", &[("name", &name2)])));
            }
            true
        });
    }
}

/// The theme's colours, resolved by the page itself, and who is signed in.
const LOOK_JS: &str = "(function(){try{var d=document.createElement('div');d.style.display='none';document.documentElement.appendChild(d);function c(v){d.style.color='';d.style.color=v;return getComputedStyle(d).color}var r={bg:c('var(--primary-background-color)')};d.remove();try{r.user=document.querySelector('home-assistant').hass.user.name||''}catch(e){}return JSON.stringify(r)}catch(e){return '{}'}})()";
