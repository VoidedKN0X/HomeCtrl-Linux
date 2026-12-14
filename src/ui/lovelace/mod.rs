// SPDX-License-Identifier: GPL-3.0-only
//! Your Home Assistant dashboards, drawn natively (no web view), with Home Assistant's top bar
//! (hui-root): the hamburger, the view tabs (an icon when the view has one, else its title; the
//! dashboard's title when there's one view), and the overflow menu (search, Assist, refresh).
//! Subviews open as pages with a back arrow, and taps navigate between views, dashboards and
//! Home Assistant's other pages. With "Use my Home Assistant dashboards" off, this is HomeCtrl's
//! own layout ("All entities").

pub mod action;
pub mod cards;
pub mod cond;
pub mod custom;
pub mod fit;
pub mod look;
pub mod markdown;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::Value;

use crate::data::{prefs, servers};
use crate::i18n::t;
use crate::live::{self, Change};
use crate::lovelace::{self, OWN};
use crate::rt;
use crate::ui::home;
use crate::ui::widgets;
use crate::ui::window::Window;

/// What cards need: the window, and a way to follow a navigation_path.
pub struct Ctx {
    pub win: Window,
    pub navigate: Box<dyn Fn(&str)>,
}

struct Home {
    win: Window,
    /// The top bar's middle: the dashboard's title, or its view tabs.
    title: gtk::Label,
    tabs: gtk::Box,
    tab_scroll: gtk::ScrolledWindow,
    refresh_action: gio::SimpleAction,
    body: gtk::Box,
    scroller: gtk::ScrolledWindow,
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
    /// The dashboards page (replaced when the frame is built again).
    static CURRENT: RefCell<Option<Rc<Home>>> = const { RefCell::new(None) };
}

/// Builds the dashboards again (settings changed: dashboards on or off, start dashboard, hidden
/// entities).
pub fn rebuild() {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.key.replace(None);
        h.shown.replace(None);
        h.render();
    }
}

/// Shows a dashboard by its key ("" the old Overview, "home", a url_path, or "#entities").
pub fn show(key: &str) {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.select(key);
    }
}

/// The dashboard shown (or to be shown).
pub fn current_key() -> String {
    CURRENT.with(|c| c.borrow().clone()).map(|h| h.current_key()).unwrap_or_else(|| {
        let sid = server_id();
        prefs::load().start_dashboards.get(&sid).cloned().unwrap_or_else(|| lovelace::default_key(&sid))
    })
}

/// Opens the drawer with the dashboards.
pub fn pick() {
    home::select("home");
}

/// Follows a navigation path ("/lovelace/1", "/my-dashboard/kitchen", "/logbook").
pub fn navigate(path: &str) {
    if let Some(h) = CURRENT.with(|c| c.borrow().clone()) {
        h.navigate(path);
    }
}

fn server_id() -> String {
    servers::active().map(|s| s.id).unwrap_or_default()
}

/// The overflow menu (Home Assistant's ⋮ on a phone): search, Assist, refresh (YAML dashboards),
/// and HomeCtrl's own "All entities".
fn overflow(win: &Window, refresh: &gio::SimpleAction) -> gtk::MenuButton {
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        group.add_action(&a);
    };
    let w = win.clone();
    add("search", Box::new(move || home::open_search(&w)));
    let w = win.clone();
    add("assist", Box::new(move || home::open_assist(&w)));
    let w = win.clone();
    add("entities", Box::new(move || {
        let col = widgets::column();
        col.append(&crate::ui::dashboard::content(&w));
        w.push(&home::sub_page(t("All entities"), &widgets::scroll(&col), None));
    }));
    group.add_action(refresh);
    let menu = gio::Menu::new();
    let item = |label: &str, action: &str, icon: &str| {
        let i = gio::MenuItem::new(Some(label), Some(action));
        i.set_icon(&gio::ThemedIcon::new(icon));
        i
    };
    menu.append_item(&item(t("Search Home Assistant"), "dash.search", "mdi-magnify-symbolic"));
    menu.append_item(&item(t("Assist"), "dash.assist", "mdi-comment-processing-outline-symbolic"));
    menu.append_item(&item(t("Refresh"), "dash.refresh", "mdi-refresh-symbolic"));
    menu.append_item(&item(t("All entities"), "dash.entities", "mdi-view-grid-symbolic"));
    let b = gtk::MenuButton::builder().icon_name("mdi-dots-vertical-symbolic").menu_model(&menu).css_classes(["ha-bar-button"]).valign(gtk::Align::Center).tooltip_text(t("More")).build();
    b.update_property(&[gtk::accessible::Property::Label(t("More"))]);
    b.insert_action_group("dash", Some(&group));
    if let Some(p) = b.popover() {
        p.add_css_class("ha-menu");
        p.set_has_arrow(false);
        p.set_halign(gtk::Align::End);
    }
    b
}

/// The dashboards page: Home Assistant's top bar over the view.
pub fn tab(win: &Window) -> gtk::Widget {
    let title = home::bar_title("");
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tabs.add_css_class("ha-tabs");
    let tab_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&tabs).hexpand(true).visible(false).build();
    let centre = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centre.append(&title);
    title.set_hexpand(true);
    centre.append(&tab_scroll);
    let refresh_action = gio::SimpleAction::new("refresh", None);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    actions.append(&overflow(win, &refresh_action));
    let bar = home::top_bar(&centre, &actions);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
    let home_ = Rc::new(Home {
        win: win.clone(),
        title,
        tabs,
        tab_scroll,
        refresh_action: refresh_action.clone(),
        body: body.clone(),
        scroller: scroller.clone(),
        key: RefCell::new(None),
        views: RefCell::new(HashMap::new()),
        pending_view: RefCell::new(None),
        shown: RefCell::new(None),
        fetching: Cell::new(false),
        again: Cell::new(false),
        planned: Cell::new(false),
        ctx: RefCell::new(None),
    });
    let weak = Rc::downgrade(&home_);
    home_.ctx.replace(Some(Rc::new(Ctx {
        win: win.clone(),
        navigate: Box::new(move |p| {
            if let Some(h) = weak.upgrade() {
                h.navigate(p);
            }
        }),
    })));
    {
        let weak = Rc::downgrade(&home_);
        refresh_action.connect_activate(move |_, _| {
            if let Some(h) = weak.upgrade() {
                h.shown.replace(None);
                h.refresh();
            }
        });
    }
    CURRENT.with(|c| c.replace(Some(home_.clone())));
    home_.render();
    home_.refresh();
    {
        let weak = Rc::downgrade(&home_);
        live::watch(&body, "", move |ch| {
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
                // The generated dashboards follow the areas, devices and entities.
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
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&home::connection_banner(win));
    content.append(&scroller);
    tv.set_content(Some(&content));
    tv.upcast()
}

impl Home {
    fn ctx(&self) -> Rc<Ctx> {
        self.ctx.borrow().clone().expect("context")
    }

    fn use_dashboards() -> bool {
        prefs::load().use_dashboards
    }

    /// The dashboard to show: the one picked, else the start dashboard of Settings, else the one
    /// Home Assistant opens first.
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
            _ => {
                let d = lovelace::default_key(&sid);
                if list.iter().any(|x| x.key == d) { d } else { list.first().map(|d| d.key.clone()).unwrap_or_default() }
            }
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
            home::mark_dashboard(&key);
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
            Some("home") => live::active().filter(|c| c.loaded()).map(|c| crate::home_strategy::generate(&c, &cfg["strategy"])),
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

    fn dashboard_title(&self, key: &str) -> String {
        lovelace::dashboards(&server_id()).into_iter().find(|d| d.key == key).map(|d| d.title).unwrap_or_else(|| t("Overview").to_string())
    }

    fn set_title(&self, text: &str) {
        self.title.set_label(text);
        self.title.set_visible(true);
        self.tab_scroll.set_visible(false);
    }

    fn render(self: &Rc<Self>) {
        let key = self.current_key();
        let own = key == OWN;
        let yaml = lovelace::dashboards(&server_id()).into_iter().any(|d| d.key == key && d.mode == "yaml");
        self.refresh_action.set_enabled(!own && yaml);
        if own {
            self.set_title(if Self::use_dashboards() { t("All entities") } else { t("Home") });
            if self.shown.borrow().as_ref().is_some_and(|(k, _, _)| k == OWN) {
                return;
            }
            self.shown.replace(Some((OWN.into(), 0, Value::Null)));
            widgets::clear(&self.body);
            self.body.append(&crate::ui::dashboard::content(&self.win));
            return;
        }
        let Some(cfg) = self.config(&key) else {
            self.set_title(&self.dashboard_title(&key));
            widgets::clear(&self.body);
            self.shown.replace(None);
            if live::active().is_none_or(|c| !c.connected()) && lovelace::config(&server_id(), &key).is_none() || live::active().is_none_or(|c| !c.connected() && !c.loaded()) {
                self.body.append(&widgets::status_page("network-offline-symbolic", t("Not connected"), Some(t("Your dashboards show here once HomeCtrl has reached Home Assistant."))));
            } else {
                self.body.append(&widgets::loading());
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

    /// The top bar's middle like hui-root: tabs when there are several views (an icon when the
    /// view has one, unless it asks for icon and title; else its title), else a title.
    fn fill_tabs(self: &Rc<Self>, key: &str, cfg: &Value, views: &[(usize, Value)], sel: usize) {
        widgets::clear(&self.tabs);
        if views.len() <= 1 {
            let first = cfg["views"][0]["title"].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
            self.set_title(&first.unwrap_or_else(|| self.dashboard_title(key)));
            return;
        }
        self.title.set_visible(false);
        self.tab_scroll.set_visible(true);
        for (i, v) in views {
            let b = gtk::Button::builder().css_classes(["ha-tab"]).build();
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            inner.set_halign(gtk::Align::Center);
            let icon = v["icon"].as_str().and_then(look::mdi);
            let title = view_title(v, *i);
            let has_title = v["title"].as_str().is_some_and(|t| !t.is_empty());
            let both = v["show_icon_and_title"].as_bool() == Some(true) && icon.is_some() && has_title;
            if let Some(ic) = icon {
                inner.append(&gtk::Image::builder().icon_name(ic).pixel_size(24).build());
                b.add_css_class(if both { "icon-and-title" } else { "icon-only" });
            }
            if icon.is_none() || both {
                inner.append(&gtk::Label::new(Some(if has_title { title.as_str() } else { t("Unnamed view") })));
            }
            if icon.is_some() && !both {
                b.set_tooltip_text(Some(&title));
            }
            b.update_property(&[gtk::accessible::Property::Label(&title)]);
            b.set_child(Some(&inner));
            if *i == sel {
                b.add_css_class("selected");
            }
            let (me, k, idx) = (Rc::downgrade(self), key.to_string(), *i);
            b.connect_clicked(move |_| {
                if let Some(h) = me.upgrade() {
                    if h.views.borrow().get(&k) != Some(&idx) {
                        crate::app::haptic("button-pressed");
                        h.views.borrow_mut().insert(k.clone(), idx);
                        h.render();
                    }
                }
            });
            self.tabs.append(&b);
        }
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
        let same_view = self.shown.borrow().as_ref().is_some_and(|(k, v, _)| k == key && *v == sel);
        self.shown.replace(Some(sig));
        self.fill_tabs(key, cfg, views, sel);
        let scroll = self.scroller.vadjustment().value();
        widgets::clear(&self.body);
        let all = cfg["views"].as_array().cloned().unwrap_or_default();
        match lovelace::strategy(cfg) {
            Some("map") => self.body.append(&cards::map_note(&self.ctx(), &Value::Null)),
            Some("iframe") => self.body.append(&cards::web_card(&self.ctx(), &serde_json::json!({"url": cfg["strategy"]["url"]}))),
            _ if all.is_empty() => self.body.append(&widgets::status_page("view-grid-symbolic", t("This dashboard is empty"), Some(t("Add cards to it in Home Assistant.")))),
            _ if views.is_empty() => self.body.append(&widgets::status_page("view-conceal-symbolic", t("Nothing to show"), Some(t("None of this dashboard's views are visible to you.")))),
            _ => {
                let v = all.get(sel).cloned().unwrap_or(Value::Null);
                self.body.append(&fit::fit(&cards::view(&self.ctx(), &v)));
            }
        }
        // A rebuild of the same view (a change) keeps its place.
        let adj = self.scroller.vadjustment();
        if same_view {
            glib::idle_add_local_once(move || adj.set_value(scroll));
        } else {
            adj.set_value(0.0);
        }
    }

    fn push_subview(self: &Rc<Self>, v: &Value) {
        let body = fit::fit(&cards::view(&self.ctx(), v));
        let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions.append(&overflow(&self.win, &self.refresh_action));
        let page = home::sub_page(&view_title(v, 0), &sc, Some(&actions));
        self.win.push(&page);
    }

    fn select(self: &Rc<Self>, key: &str) {
        if self.current_key() == key && self.pending_view.borrow().is_none() {
            home::mark_dashboard(key);
            return;
        }
        self.key.replace(Some(key.to_string()));
        self.shown.replace(None);
        home::mark_dashboard(key);
        self.render();
        // Always the latest configuration for a dashboard that's opened.
        self.refresh();
    }

    /// Follows a navigation_path: "/lovelace/1", "/my-dashboard/kitchen", "/logbook",
    /// "/light?historyBack=1", a view of this dashboard ("areas-kitchen"), …
    fn navigate(self: &Rc<Self>, path: &str) {
        let raw = path.split(['?', '#']).next().unwrap_or("");
        // A relative path is a view of the dashboard shown.
        if !raw.starts_with('/') && !raw.is_empty() {
            let key = self.current_key();
            self.pending_view.replace(Some(raw.trim_end_matches('/').to_string()));
            self.shown.replace(None);
            let _ = key;
            self.render();
            return;
        }
        let p = raw.trim_start_matches('/');
        if p.is_empty() {
            return;
        }
        let (dash, view) = match p.split_once('/') {
            Some((d, v)) => (d, Some(v.trim_end_matches('/'))),
            None => (p, None),
        };
        let list = lovelace::dashboards(&server_id());
        crate::debug(&format!("lovelace: navigate {path}: dashboards {:?}", list.iter().map(|d| d.key.as_str()).collect::<Vec<_>>()));
        let key = if dash == "lovelace" && list.iter().any(|d| d.key.is_empty()) {
            Some(String::new())
        } else if dash == "lovelace" {
            Some(lovelace::default_key(&server_id()))
        } else {
            list.iter().find(|d| d.key == dash).map(|d| d.key.clone())
        };
        let Some(key) = key else {
            match dash {
                "logbook" | "history" | "energy" | "todo" | "calendar" => self.win.select_tab(dash),
                "media-browser" => self.win.select_tab("media"),
                "entities" | "search" => self.win.select_tab("entities"),
                // Home Assistant's Lights, Climate, Security and Maintenance pages: the Overview's.
                "light" | "climate" | "security" | "maintenance" if list.iter().any(|d| d.key == "home") => {
                    self.pending_view.replace(Some(dash.to_string()));
                    self.select_or_render("home");
                }
                "config" | "profile" | "developer-tools" | "hassio" => action::open_link(&self.win, &format!("/{p}")),
                _ => self.win.toast(t("This page of Home Assistant isn't in HomeCtrl.")),
            }
            return;
        };
        if !Self::use_dashboards() {
            return;
        }
        self.pending_view.replace(view.map(str::to_owned));
        self.select_or_render(&key);
    }

    fn select_or_render(self: &Rc<Self>, key: &str) {
        home::select(&format!("dash:{key}"));
        if self.current_key() == key {
            self.shown.replace(None);
            self.render();
        } else {
            self.select(key);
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
