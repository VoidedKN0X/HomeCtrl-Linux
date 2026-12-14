// SPDX-License-Identifier: GPL-3.0-only
//! Home with your own Home Assistant dashboards, drawn natively (no web view), as the companion
//! app shows them: the dashboard's name on top opens the list of dashboards (the default one
//! first, as in the app's sidebar, and HomeCtrl's own "All entities" layout last), its views as
//! chips with their icons, subviews as screens with a back button, and taps that navigate between
//! views and dashboards. With "Use my Home Assistant dashboards" off, Home is HomeCtrl's own layout.

pub mod action;
pub mod cards;
pub mod cond;
pub mod look;
pub mod markdown;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::Value;

use crate::data::{prefs, servers};
use crate::i18n::t;
use crate::live::{self, Change};
use crate::lovelace::{self, OWN};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

/// What cards need: the window, and a way to follow a navigation_path.
pub struct Ctx {
    pub win: Window,
    pub navigate: Box<dyn Fn(&str)>,
}

struct Home {
    win: Window,
    title_btn: gtk::Button,
    title: gtk::Label,
    plain_title: gtk::Label,
    chips: gtk::Box,
    chip_scroll: gtk::ScrolledWindow,
    body: gtk::Box,
    /// The dashboard shown (None: the start dashboard).
    key: RefCell<Option<String>>,
    /// The view shown per dashboard.
    views: RefCell<HashMap<String, usize>>,
    /// A view to open once the dashboard's configuration is there (navigation).
    pending_view: RefCell<Option<String>>,
    /// What's on screen: (dashboard, view, configuration), so the same isn't built twice.
    shown: RefCell<Option<(String, usize, Value)>>,
    fetching: Cell<bool>,
    again: Cell<bool>,
    /// Re-render planned (several changes at once).
    planned: Cell<bool>,
    ctx: RefCell<Option<Rc<Ctx>>>,
}

thread_local! {
    /// The Home tab on screen (replaced when the tabs are built again).
    static CURRENT: RefCell<Option<Rc<Home>>> = const { RefCell::new(None) };
}

/// Builds Home again (settings changed: dashboards on or off, start dashboard, hidden entities).
pub fn rebuild() {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.key.replace(None);
        h.shown.replace(None);
        h.render();
    }
}

/// Shows a dashboard by its key ("" default, a url_path, or "#entities").
pub fn show(key: &str) {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.select(key);
    }
}

/// Opens the list of dashboards.
pub fn pick() {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.pick_dashboard();
    }
}

/// Follows a navigation path on Home ("/lovelace/1", "/my-dashboard/kitchen").
pub fn navigate(path: &str) {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.navigate(path);
    }
}

fn server_id() -> String {
    servers::active().map(|s| s.id).unwrap_or_default()
}

/// The Home tab.
pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let _ = header;
    let col = widgets::column();
    col.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    // The dashboard's name, a button that opens the list of dashboards.
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["page-title", "dash-title"]).build();
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.append(&title);
    inner.append(&gtk::Image::builder().icon_name("pan-down-symbolic").valign(gtk::Align::Center).css_classes(["dim-label"]).margin_top(4).build());
    let title_btn = gtk::Button::builder().child(&inner).css_classes(["flat", "dash-picker"]).halign(gtk::Align::Start).tooltip_text(t("Dashboards")).build();
    title_btn.update_property(&[gtk::accessible::Property::Label(t("Dashboards"))]);
    let plain_title = widgets::page_title(t("Home"));
    col.append(&title_btn);
    col.append(&plain_title);
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chips.add_css_class("chips");
    let chip_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&chips).build();
    col.append(&chip_scroll);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&body);
    let home = Rc::new(Home {
        win: win.clone(),
        title_btn: title_btn.clone(),
        title,
        plain_title,
        chips,
        chip_scroll,
        body: body.clone(),
        key: RefCell::new(None),
        views: RefCell::new(HashMap::new()),
        pending_view: RefCell::new(None),
        shown: RefCell::new(None),
        fetching: Cell::new(false),
        again: Cell::new(false),
        planned: Cell::new(false),
        ctx: RefCell::new(None),
    });
    let weak = Rc::downgrade(&home);
    home.ctx.replace(Some(Rc::new(Ctx {
        win: win.clone(),
        navigate: Box::new(move |p| {
            if let Some(h) = weak.upgrade() {
                h.navigate(p);
            }
        }),
    })));
    CURRENT.with(|c| c.replace(Some(home.clone())));
    {
        let weak = Rc::downgrade(&home);
        title_btn.connect_clicked(move |_| {
            if let Some(h) = weak.upgrade() {
                h.pick_dashboard();
            }
        });
    }
    home.render();
    home.refresh();
    {
        let weak = Rc::downgrade(&home);
        live::watch(&col, "", move |ch| {
            let Some(h) = weak.upgrade() else { return };
            match ch {
                Change::Status => {
                    if live::active().is_some_and(|c| c.connected()) {
                        h.refresh();
                    }
                }
                Change::Lovelace(path) => {
                    let p = path.clone().unwrap_or_default();
                    let cur = h.current_key();
                    if p == cur || (cur.is_empty() && p == "lovelace") {
                        h.shown.replace(None);
                        h.refresh();
                    }
                }
                // The generated dashboard follows the areas, devices and entities.
                Change::Registry => h.plan_if_generated(),
                Change::Entities(list) if list.is_empty() => h.plan_if_generated(),
                Change::Entities(list) => {
                    if h.is_generated() {
                        let shown = h.shown.borrow().is_some();
                        let known = live::active().map(|c| list.iter().all(|i| c.entities.borrow().contains_key(i))).unwrap_or(true);
                        // An entity came or went.
                        if shown && !known {
                            h.plan_if_generated();
                        }
                    }
                }
                _ => {}
            }
        });
    }
    widgets::scroll(&col).upcast()
}

impl Home {
    fn ctx(&self) -> Rc<Ctx> {
        self.ctx.borrow().clone().expect("context")
    }

    fn use_dashboards() -> bool {
        prefs::load().use_dashboards
    }

    /// The dashboard to show: the one picked, else the start dashboard of Settings, else the default.
    fn current_key(&self) -> String {
        if !Self::use_dashboards() {
            return OWN.into();
        }
        if let Some(k) = self.key.borrow().clone() {
            return k;
        }
        let sid = server_id();
        let list = lovelace::dashboards(&sid);
        let start = prefs::load().start_dashboards.get(&sid).cloned();
        match start {
            Some(k) if k == OWN || list.iter().any(|d| d.key == k) => k,
            _ => list.first().map(|d| d.key.clone()).unwrap_or_default(),
        }
    }

    fn is_generated(&self) -> bool {
        let key = self.current_key();
        key != OWN && lovelace::config(&server_id(), &key).as_ref().and_then(lovelace::strategy).is_some_and(|s| !matches!(s, "map" | "iframe"))
    }

    fn plan_if_generated(self: &Rc<Self>) {
        if !self.is_generated() || self.planned.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            if let Some(h) = me.upgrade() {
                h.planned.set(false);
                h.shown.replace(None);
                h.render();
            }
        });
    }

    /// Fetches the dashboards and the shown one's configuration; shows them when they changed.
    fn refresh(self: &Rc<Self>) {
        if !Self::use_dashboards() {
            return;
        }
        if self.fetching.get() {
            // Once more when this one is done (a dashboard changed meanwhile).
            self.again.set(true);
            return;
        }
        let Some(c) = live::active().filter(|c| c.connected()) else { return };
        self.fetching.set(true);
        let me = self.clone();
        rt::spawn_local(async move {
            // The user (admin or not) decides which dashboards are listed.
            if c.user.borrow().is_null() {
                if let Ok(u) = c.call(serde_json::json!({"type": "auth/current_user"})).await {
                    c.user.replace(u);
                }
            }
            if let Err(e) = lovelace::refresh_list(&c).await {
                crate::debug(&format!("lovelace: list: {e:?}"));
            }
            let key = me.current_key();
            if key != OWN {
                if let Err(e) = lovelace::fetch_config(&c, &key).await {
                    crate::debug(&format!("lovelace: config {key}: {e:?}"));
                    if lovelace::config(&c.server_id, &key).is_none() {
                        me.fetching.set(false);
                        me.show_error(&e.message());
                        return;
                    }
                }
            }
            me.fetching.set(false);
            me.render();
            if me.again.replace(false) {
                me.refresh();
            }
        });
    }

    fn show_error(&self, msg: &str) {
        widgets::clear(&self.body);
        self.shown.replace(None);
        self.body.append(&widgets::status_page("dialog-warning-symbolic", t("Couldn't load this dashboard"), Some(msg)));
    }

    fn config(&self, key: &str) -> Option<Value> {
        let sid = server_id();
        let cfg = lovelace::config(&sid, key)?;
        match lovelace::strategy(&cfg) {
            Some("map" | "iframe") | None => Some(cfg),
            Some(_) => live::active().filter(|c| c.loaded()).map(|c| lovelace::generated(&c)),
        }
    }

    /// The views a user may see (not subviews), with their index.
    fn tab_views(cfg: &Value) -> Vec<(usize, Value)> {
        let c = live::active();
        cfg["views"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, v)| !v["subview"].as_bool().unwrap_or(false) && view_visible(c.as_deref(), v))
            .map(|(i, v)| (i, v.clone()))
            .collect()
    }

    fn render(self: &Rc<Self>) {
        let key = self.current_key();
        let own = key == OWN;
        let on = Self::use_dashboards();
        self.title_btn.set_visible(on);
        self.plain_title.set_visible(!on);
        if on {
            let title = if own { t("All entities").to_string() } else { lovelace::dashboards(&server_id()).into_iter().find(|d| d.key == key).map(|d| d.title).unwrap_or_else(|| t("Overview").to_string()) };
            self.title.set_label(&title);
        }
        if own {
            if self.shown.borrow().as_ref().is_some_and(|(k, _, _)| k == OWN) {
                return;
            }
            self.shown.replace(Some((OWN.into(), 0, Value::Null)));
            widgets::clear(&self.chips);
            self.chip_scroll.set_visible(false);
            widgets::clear(&self.body);
            self.body.append(&crate::ui::dashboard::content(&self.win));
            return;
        }
        let Some(cfg) = self.config(&key) else {
            if lovelace::config(&server_id(), &key).is_none() {
                widgets::clear(&self.chips);
                self.chip_scroll.set_visible(false);
                widgets::clear(&self.body);
                self.shown.replace(None);
                let offline = live::active().is_none_or(|c| !c.connected());
                if offline {
                    self.body.append(&widgets::status_page("network-offline-symbolic", t("Not connected"), Some(t("Your dashboards show here once HomeCtrl has reached Home Assistant."))));
                } else {
                    self.body.append(&widgets::loading());
                }
            } else {
                // Generated dashboards wait for the entities.
                widgets::clear(&self.chips);
                self.chip_scroll.set_visible(false);
                widgets::clear(&self.body);
                self.shown.replace(None);
                if live::active().is_none_or(|c| !c.connected()) {
                    self.body.append(&widgets::status_page("network-offline-symbolic", t("Not connected"), Some(t("Your dashboards show here once HomeCtrl has reached Home Assistant."))));
                } else {
                    self.body.append(&widgets::loading());
                }
            }
            return;
        };
        let views = Self::tab_views(&cfg);
        let all: Vec<Value> = cfg["views"].as_array().cloned().unwrap_or_default();
        // A view asked for by a navigation.
        if let Some(want) = self.pending_view.take() {
            match find_view(&all, &want) {
                Some(i) if all[i]["subview"].as_bool() == Some(true) => {
                    self.render_views(&key, &cfg, &views);
                    self.push_subview(&all[i]);
                    return;
                }
                Some(i) => {
                    self.views.borrow_mut().insert(key.clone(), i);
                }
                None => {}
            }
        }
        self.render_views(&key, &cfg, &views);
    }

    fn render_views(self: &Rc<Self>, key: &str, cfg: &Value, views: &[(usize, Value)]) {
        let mut sel = self.views.borrow().get(key).copied().unwrap_or(usize::MAX);
        if !views.iter().any(|(i, _)| *i == sel) {
            sel = views.first().map(|(i, _)| *i).unwrap_or(0);
        }
        let sig = (key.to_string(), sel, cfg.clone());
        if self.shown.borrow().as_ref() == Some(&sig) {
            return;
        }
        self.shown.replace(Some(sig));
        // The chips: one per view, when there are several.
        widgets::clear(&self.chips);
        self.chip_scroll.set_visible(views.len() > 1);
        if views.len() > 1 {
            let mut first: Option<gtk::ToggleButton> = None;
            for (i, v) in views {
                let b = gtk::ToggleButton::builder().active(*i == sel).build();
                let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let icon = v["icon"].as_str().and_then(look::mdi);
                if let Some(ic) = icon {
                    inner.append(&gtk::Image::from_icon_name(ic));
                }
                let title = view_title(v, *i);
                if v["title"].as_str().is_some_and(|t| !t.is_empty()) || icon.is_none() {
                    inner.append(&gtk::Label::new(Some(&title)));
                } else {
                    b.set_tooltip_text(Some(&title));
                }
                b.update_property(&[gtk::accessible::Property::Label(&title)]);
                b.set_child(Some(&inner));
                match &first {
                    Some(f) => b.set_group(Some(f)),
                    None => first = Some(b.clone()),
                }
                let (me, k, idx) = (Rc::downgrade(self), key.to_string(), *i);
                b.connect_toggled(move |b| {
                    if b.is_active() {
                        if let Some(h) = me.upgrade() {
                            crate::app::haptic("button-pressed");
                            h.views.borrow_mut().insert(k.clone(), idx);
                            let me2 = Rc::downgrade(&h);
                            glib::idle_add_local_once(move || {
                                if let Some(h) = me2.upgrade() {
                                    h.render();
                                }
                            });
                        }
                    }
                });
                self.chips.append(&b);
            }
        }
        widgets::clear(&self.body);
        let all = cfg["views"].as_array().cloned().unwrap_or_default();
        match lovelace::strategy(cfg) {
            Some("map") => self.body.append(&cards::map_note(&self.ctx(), &Value::Null)),
            Some("iframe") => self.body.append(&cards::web_card(&self.ctx(), &serde_json::json!({"url": cfg["strategy"]["url"]}))),
            _ if all.is_empty() => self.body.append(&widgets::status_page("view-grid-symbolic", t("This dashboard is empty"), Some(t("Add cards to it in Home Assistant."))))
            ,
            _ if views.is_empty() => self.body.append(&widgets::status_page("view-conceal-symbolic", t("Nothing to show"), Some(t("None of this dashboard's views are visible to you.")))),
            _ => {
                let v = all.get(sel).cloned().unwrap_or(Value::Null);
                self.body.append(&cards::view(&self.ctx(), &v));
            }
        }
    }

    fn push_subview(self: &Rc<Self>, v: &Value) {
        let col = widgets::column();
        col.append(&cards::view(&self.ctx(), v));
        let (page, _) = widgets::page(&view_title(v, 0), None, &widgets::scroll(&col));
        self.win.push(&page);
    }

    /// The sheet with the dashboards (the default first), and "All entities".
    fn pick_dashboard(self: &Rc<Self>) {
        let cur = self.current_key();
        let mut opts: Vec<(String, String)> = lovelace::dashboards(&server_id()).into_iter().filter(|d| d.show_in_sidebar || d.key == cur).map(|d| (d.key, d.title)).collect();
        opts.push((OWN.into(), t("All entities").into()));
        let me = Rc::downgrade(self);
        widgets::choose(&self.win, t("Dashboards"), None, opts, Some(cur), move |k| {
            if let Some(h) = me.upgrade() {
                h.select(&k);
            }
        });
    }

    fn select(self: &Rc<Self>, key: &str) {
        if self.current_key() == key && self.pending_view.borrow().is_none() {
            return;
        }
        self.key.replace(Some(key.to_string()));
        self.render();
        // Always the latest configuration for a dashboard that's opened.
        self.refresh();
    }

    /// Follows a navigation_path: "/lovelace/1", "/my-dashboard/kitchen", "/logbook", …
    fn navigate(self: &Rc<Self>, path: &str) {
        let p = path.split(['?', '#']).next().unwrap_or("").trim_start_matches('/');
        if p.is_empty() {
            return;
        }
        let (dash, view) = match p.split_once('/') {
            Some((d, v)) => (d, Some(v.trim_end_matches('/'))),
            None => (p, None),
        };
        let list = lovelace::dashboards(&server_id());
        let key = if dash == "lovelace" { Some(String::new()) } else { list.iter().find(|d| d.key == dash).map(|d| d.key.clone()) };
        let Some(key) = key else {
            match dash {
                "logbook" => self.win.select_tab("logbook"),
                "history" | "entities" => self.win.select_tab("entities"),
                _ => self.win.toast(t("This page of Home Assistant isn't in HomeCtrl.")),
            }
            return;
        };
        if !Self::use_dashboards() {
            return;
        }
        self.pending_view.replace(view.map(str::to_owned));
        if self.current_key() == key {
            self.shown.replace(None);
            self.render();
        } else {
            self.select(&key);
        }
    }
}

/// A view's name on its chip: its title, else its path, else its number.
fn view_title(v: &Value, i: usize) -> String {
    v["title"].as_str().filter(|t| !t.is_empty()).or(v["path"].as_str()).map(str::to_owned).unwrap_or_else(|| (i + 1).to_string())
}

/// The view a path or number points at.
fn find_view(views: &[Value], want: &str) -> Option<usize> {
    views.iter().position(|v| v["path"].as_str() == Some(want)).or_else(|| want.parse::<usize>().ok().filter(|i| *i < views.len()))
}

/// The view's `visible`: true/false, or a list of users who see it.
fn view_visible(c: Option<&live::Conn>, v: &Value) -> bool {
    match &v["visible"] {
        Value::Bool(b) => *b,
        Value::Array(users) => {
            let me = c.map(|c| c.user_id()).unwrap_or_default();
            users.iter().any(|u| u["user"].as_str() == Some(me.as_str()))
        }
        _ => true,
    }
}

/// Calls `f` now and whenever one of `ids` changes (or all of them reload) while `owner` lives.
pub fn follow(owner: &impl IsA<gtk::Widget>, ids: Vec<String>, f: impl Fn() + 'static) {
    f();
    live::watch(owner, "", move |ch| match ch {
        Change::Entities(list) if list.is_empty() || list.iter().any(|x| ids.contains(x)) => f(),
        Change::Registry => f(),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn views() {
        let v = vec![json!({"path": "home"}), json!({"title": "B"}), json!({"path": "sub", "subview": true})];
        assert_eq!(find_view(&v, "sub"), Some(2));
        assert_eq!(find_view(&v, "1"), Some(1));
        assert_eq!(find_view(&v, "9"), None);
        assert_eq!(view_title(&v[0], 0), "home");
        assert_eq!(view_title(&json!({}), 2), "3");
        assert!(!view_visible(None, &json!({"visible": false})));
        assert!(!view_visible(None, &json!({"visible": [{"user": "x"}]})));
    }
}
