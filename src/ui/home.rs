// SPDX-License-Identifier: GPL-3.0-only
//! The app's frame, laid out like Home Assistant's companion app: a navigation drawer (the
//! hamburger at the top left, or a swipe from the left edge) with Home Assistant's sidebar: your
//! dashboards in the sidebar's order, Energy, Map, Activity, History, Media, To-do lists, and at the
//! bottom Settings, Notifications and you. Each page has Home Assistant's top bar: the hamburger
//! (or a back arrow), the title (or a dashboard's view tabs) and its actions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::live::{self, Change, Status};
use crate::lovelace::{self, Panel};
use crate::ui::widgets;
use crate::ui::window::Window;

struct Shell {
    win: Window,
    split: adw::OverlaySplitView,
    stack: gtk::Stack,
    list: gtk::Box,
    bottom: gtk::Box,
    /// What the drawer shows as selected ("dash:<key>", "logbook", …).
    selected: RefCell<String>,
    /// Pages built so far, by name.
    built: RefCell<HashMap<String, gtk::Widget>>,
    /// Pages opened from the overflow menu (kept, so Assist keeps its conversation).
    pushed: RefCell<HashMap<&'static str, adw::NavigationPage>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
    static REPAIRS: RefCell<usize> = const { RefCell::new(0) };
    static REPAIRS_FETCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn current() -> Option<Rc<Shell>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// A round icon button of the top bar (Home Assistant's ha-icon-button).
pub fn bar_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["ha-bar-button"]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    b
}

/// The hamburger that opens the drawer, with a dot while there are notifications or updates
/// (ha-menu-button).
pub fn menu_button() -> gtk::Widget {
    let o = gtk::Overlay::new();
    let b = bar_button("mdi-menu-symbolic", t("Menu"));
    o.set_child(Some(&b));
    let dot = gtk::Box::builder().css_classes(["ha-menu-dot"]).halign(gtk::Align::End).valign(gtk::Align::Start).visible(false).can_target(false).build();
    o.add_overlay(&dot);
    let fill = {
        let dot = dot.clone();
        move || dot.set_visible(notification_count() + settings_count() > 0)
    };
    fill();
    live::watch(&b, "", move |c| {
        if matches!(c, Change::Notifications | Change::Status | Change::Registry | Change::Entities(_)) {
            fill();
        }
    });
    b.connect_clicked(|_| {
        if let Some(s) = current() {
            s.split.set_show_sidebar(!s.split.shows_sidebar());
        }
    });
    o.set_valign(gtk::Align::Center);
    o.upcast()
}

/// Home Assistant's top bar for a page: the hamburger, the title (or `centre`), and `actions`.
pub fn top_bar(centre: &impl IsA<gtk::Widget>, actions: &gtk::Box) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ha-toolbar");
    bar.append(&menu_button());
    centre.set_hexpand(true);
    bar.append(centre);
    actions.add_css_class("ha-actions");
    bar.append(actions);
    bar
}

pub fn bar_title(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-main-title"]).build()
}

/// A pushed page with Home Assistant's back arrow, title and actions (subviews, search, Assist).
pub fn sub_page(title: &str, content: &impl IsA<gtk::Widget>, actions: Option<&gtk::Box>) -> adw::NavigationPage {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ha-toolbar");
    let back = bar_button("mdi-arrow-left-symbolic", t("Back"));
    bar.append(&back);
    let tl = bar_title(title);
    tl.set_hexpand(true);
    bar.append(&tl);
    if let Some(a) = actions {
        a.add_css_class("ha-actions");
        bar.append(a);
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    tv.set_content(Some(content));
    let page = adw::NavigationPage::builder().title(if title.is_empty() { "HomeCtrl" } else { title }).child(&tv).build();
    let p = page.clone();
    back.connect_clicked(move |_| {
        if let Some(nav) = p.parent().and_then(|w| w.downcast::<adw::NavigationView>().ok()) {
            nav.pop();
        } else if let Some(w) = Window::current() {
            w.pop();
        }
    });
    page
}

fn notification_count() -> usize {
    live::active().map(|c| c.notifications.borrow().len()).unwrap_or(0)
}

/// Updates waiting and repairs, for the Settings badge (shown to admins, as in Home Assistant).
fn settings_count() -> usize {
    let Some(c) = live::active() else { return 0 };
    if !c.is_admin() {
        return 0;
    }
    let updates = c.entities.borrow().iter().filter(|(k, e)| k.starts_with("update.") && e.state == "on").count();
    updates + REPAIRS.with(|r| *r.borrow())
}

/// A connection problem, under the top bar of every page.
pub fn connection_banner(win: &Window) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let fill = {
        let (b, w) = (b.clone(), win.clone());
        move || {
            widgets::clear(&b);
            let Some(c) = live::active() else { return };
            let (text, kind, action): (String, &str, Option<&str>) = match c.status() {
                Status::Connected => return,
                Status::Connecting => (t("Connecting to Home Assistant…").into(), "info", None),
                Status::Offline(e) => (format!("{} {}", t("Can't reach Home Assistant. Trying again…"), e), "warning", None),
                Status::SignedOut => (t("You were signed out of Home Assistant. Sign in again.").into(), "error", Some("signin")),
                Status::Locked => (t("HomeCtrl is locked. Unlock it and try again.").into(), "info", None),
            };
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("banner");
            row.add_css_class(kind);
            let l = gtk::Label::builder().label(&text).wrap(true).xalign(0.0).hexpand(true).build();
            row.append(&l);
            if let Some(a) = action {
                let btn = gtk::Button::builder().label(t("Sign in")).css_classes(["strong", "small"]).valign(gtk::Align::Center).build();
                let (w, a) = (w.clone(), a.to_string());
                btn.connect_clicked(move |_| crate::ui::open_target(&w, &a));
                row.append(&btn);
            } else if kind == "warning" {
                let btn = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Try again")).css_classes(["flat"]).valign(gtk::Align::Center).build();
                btn.connect_clicked(|_| {
                    if let Some(c) = live::active() {
                        c.reconnect();
                    }
                });
                row.append(&btn);
            }
            b.append(&row);
        }
    };
    fill();
    live::watch(&b, "", move |c| {
        if let Change::Status = c {
            fill();
        }
    });
    b
}

/// What a sidebar page opens in HomeCtrl: a dashboard, one of HomeCtrl's pages, or the browser.
fn target_of(p: &Panel) -> String {
    match p.component.as_str() {
        "lovelace" => format!("dash:{}", if p.url_path == "lovelace" { "" } else { &p.url_path }),
        "home" => "dash:home".into(),
        "energy" => "energy".into(),
        "logbook" => "logbook".into(),
        "history" => "history".into(),
        "media-browser" => "media".into(),
        "todo" => "todo".into(),
        "calendar" => "calendar".into(),
        _ => format!("web:{}", p.url_path),
    }
}

fn panel_icon(p: &Panel) -> &'static str {
    crate::ui::lovelace::look::mdi(if p.icon.is_empty() { "mdi:view-dashboard" } else { &p.icon }).unwrap_or("mdi-view-dashboard-symbolic")
}

fn drawer_row(icon: &str, title: &str, badge: usize, on: impl Fn() + 'static) -> gtk::Button {
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    inner.append(&gtk::Image::builder().icon_name(icon).pixel_size(24).css_classes(["ha-drawer-icon"]).build());
    inner.append(&gtk::Label::builder().label(title).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-drawer-label"]).build());
    if badge > 0 {
        inner.append(&gtk::Label::builder().label(if badge > 99 { "99+".to_string() } else { badge.to_string() }).css_classes(["ha-drawer-badge"]).valign(gtk::Align::Center).build());
    }
    let b = gtk::Button::builder().child(&inner).css_classes(["ha-drawer-item"]).build();
    b.update_property(&[gtk::accessible::Property::Label(title)]);
    b.connect_clicked(move |_| on());
    b
}

impl Shell {
    /// Fills the drawer from the sidebar Home Assistant has for you.
    fn fill_drawer(self: &Rc<Self>) {
        widgets::clear(&self.list);
        widgets::clear(&self.bottom);
        let sid = crate::data::servers::active().map(|s| s.id).unwrap_or_default();
        let mut panels = lovelace::sidebar(&sid);
        if panels.is_empty() {
            // Not fetched yet: the dashboards known, and Activity and History.
            panels = lovelace::dashboards(&sid)
                .into_iter()
                .filter(|d| d.show_in_sidebar)
                .map(|d| Panel { url_path: if d.key.is_empty() { "lovelace".into() } else { d.key.clone() }, component: if d.key == "home" { "home".into() } else { "lovelace".into() }, title: d.title, icon: d.icon, show_in_sidebar: true, default_visible: true, mode: d.mode })
                .collect();
            for (u, icon) in [("logbook", "mdi:format-list-bulleted-type"), ("history", "mdi:chart-box")] {
                panels.push(Panel { url_path: u.into(), component: u.into(), title: u.into(), icon: icon.into(), show_in_sidebar: true, default_visible: true, mode: String::new() });
            }
        }
        let dashes = lovelace::dashboards(&sid);
        let sel = self.selected.borrow().clone();
        for p in panels {
            let target = target_of(&p);
            let title = match p.component.as_str() {
                "lovelace" if p.url_path != "lovelace" => dashes.iter().find(|d| d.key == p.url_path).map(|d| d.title.clone()).unwrap_or_else(|| lovelace::panel_title(&p)),
                _ => lovelace::panel_title(&p),
            };
            let me = Rc::downgrade(self);
            let t2 = target.clone();
            let row = drawer_row(panel_icon(&p), &title, 0, move || {
                if let Some(s) = me.upgrade() {
                    s.open(&t2);
                }
            });
            if target == sel {
                row.add_css_class("selected");
            }
            self.list.append(&row);
        }
        // Settings (HomeCtrl's own and the server's), Home Assistant's notifications, and you.
        let close = {
            let me = Rc::downgrade(self);
            move || {
                if let Some(s) = me.upgrade() {
                    s.split.set_show_sidebar(false);
                }
            }
        };
        let (w, c1) = (self.win.clone(), close.clone());
        self.bottom.append(&drawer_row("mdi-cog-symbolic", t("Settings"), settings_count(), move || {
            c1();
            crate::ui::settings::open(&w);
        }));
        let (w, c2) = (self.win.clone(), close.clone());
        self.bottom.append(&drawer_row("mdi-bell-symbolic", t("Notifications"), notification_count(), move || {
            c2();
            crate::ui::notifications::open(&w, None);
        }));
        let name = live::active().and_then(|c| c.user.borrow()["name"].as_str().map(str::to_owned)).filter(|n| !n.is_empty()).unwrap_or_else(|| t("You").to_string());
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        inner.append(&gtk::Label::builder().label(&initial).css_classes(["ha-user-badge"]).valign(gtk::Align::Center).halign(gtk::Align::Center).build());
        inner.append(&gtk::Label::builder().label(&name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-drawer-label"]).build());
        let user = gtk::Button::builder().child(&inner).css_classes(["ha-drawer-item", "user"]).build();
        user.update_property(&[gtk::accessible::Property::Label(t("You"))]);
        let (w, c3) = (self.win.clone(), close);
        user.connect_clicked(move |_| {
            c3();
            crate::ui::you::open(&w);
        });
        self.bottom.append(&user);
    }

    /// Opens a page of the drawer: "dash:<key>", "logbook", "history", "energy", "media", "todo",
    /// "calendar", or "web:<path>" (in the browser).
    fn open(self: &Rc<Self>, target: &str) {
        self.split.set_show_sidebar(false);
        if let Some(path) = target.strip_prefix("web:") {
            crate::ui::lovelace::action::open_link(&self.win, &format!("/{path}"));
            return;
        }
        self.win.nav().pop_to_tag("home");
        let name = if target.starts_with("dash:") { "dash" } else { target };
        if !self.built.borrow().contains_key(name) {
            let w = self.build(name);
            self.stack.add_named(&w, Some(name));
            self.built.borrow_mut().insert(name.to_string(), w);
        }
        self.stack.set_visible_child_name(name);
        if let Some(key) = target.strip_prefix("dash:") {
            crate::ui::lovelace::show(key);
        }
        self.selected.replace(target.to_string());
        self.fill_drawer();
    }

    fn build(self: &Rc<Self>, name: &str) -> gtk::Widget {
        if name == "dash" {
            return crate::ui::lovelace::tab(&self.win);
        }
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let (title, content): (&str, gtk::Widget) = match name {
            "logbook" => (t("Activity"), crate::ui::logbook::tab(&self.win, &actions)),
            "history" => (t("History"), crate::ui::panels::history(&self.win, &actions)),
            "energy" => (t("Energy"), crate::ui::panels::energy(&self.win, &actions)),
            "media" => (t("Media"), crate::ui::panels::media(&self.win, &actions)),
            "todo" => (t("To-do lists"), crate::ui::panels::todo(&self.win, &actions)),
            "calendar" => (t("Calendar"), crate::ui::panels::calendar(&self.win, &actions)),
            _ => ("", gtk::Box::new(gtk::Orientation::Vertical, 0).upcast()),
        };
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&top_bar(&bar_title(title), &actions));
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&connection_banner(&self.win));
        content.set_vexpand(true);
        body.append(&content);
        tv.set_content(Some(&body));
        tv.upcast()
    }
}

/// Opens a page of the drawer by name ("home" for the dashboards, "logbook", "history", …),
/// "entities" (search) or "assist".
pub fn select(name: &str) {
    let Some(s) = current() else { return };
    match name {
        "home" | "dash" => {
            let key = crate::ui::lovelace::current_key();
            s.open(&format!("dash:{key}"));
        }
        "entities" | "search" => open_search(&s.win),
        "assist" => open_assist(&s.win),
        other => s.open(other),
    }
}

/// Marks a dashboard as the drawer's selected page (after a navigation inside the dashboards).
pub fn mark_dashboard(key: &str) {
    if let Some(s) = current() {
        let target = format!("dash:{key}");
        if *s.selected.borrow() != target && s.stack.visible_child_name().as_deref() == Some("dash") {
            s.selected.replace(target);
            s.fill_drawer();
        }
    }
}

fn open_pushed(win: &Window, which: &'static str, title: &str, build: impl FnOnce(&gtk::Box) -> gtk::Widget) {
    let Some(s) = current() else { return };
    let kept = s.pushed.borrow().get(which).cloned();
    if let Some(p) = kept {
        // Not already on the stack: push it again.
        if !win.nav().navigation_stack().iter::<adw::NavigationPage>().flatten().any(|x| x == p) {
            win.push(&p);
        }
        return;
    }
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let content = build(&actions);
    let page = sub_page(title, &content, Some(&actions));
    s.pushed.borrow_mut().insert(which, page.clone());
    // Added for good: it stays in the navigation view when popped, so it's kept as it is (not freed
    // like a closed screen, see release.rs).
    win.nav().add(&page);
    win.push(&page);
}

/// "Search Home Assistant": every entity, searchable (Home Assistant's quick bar).
pub fn open_search(win: &Window) {
    let w = win.clone();
    open_pushed(win, "search", t("Search Home Assistant"), move |_| crate::ui::entities::tab(&w));
}

/// Assist, as its own page (Home Assistant opens it as a dialog).
pub fn open_assist(win: &Window) {
    let w = win.clone();
    open_pushed(win, "assist", t("Assist"), move |a| crate::ui::assist::tab(&w, a));
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).transition_duration(120).vexpand(true).build();
    // The drawer: "Home Assistant", the pages, and Settings, Notifications and you at the bottom.
    let drawer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    drawer.add_css_class("ha-drawer");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    head.add_css_class("ha-drawer-head");
    head.append(&gtk::Label::builder().label("Home Assistant").xalign(0.0).hexpand(true).css_classes(["ha-drawer-title"]).build());
    drawer.append(&head);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("ha-drawer-list");
    drawer.append(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build());
    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
    bottom.add_css_class("ha-drawer-list");
    bottom.add_css_class("bottom");
    drawer.append(&bottom);
    let split = adw::OverlaySplitView::builder().collapsed(true).show_sidebar(false).enable_show_gesture(true).enable_hide_gesture(true).max_sidebar_width(256.0).min_sidebar_width(256.0).sidebar(&drawer).content(&stack).build();
    let shell = Rc::new(Shell { win: win.clone(), split: split.clone(), stack, list, bottom, selected: RefCell::new(String::new()), built: RefCell::new(HashMap::new()), pushed: RefCell::new(HashMap::new()) });
    CURRENT.with(|c| c.replace(Some(shell.clone())));
    // The dashboards first, as Home Assistant opens.
    let w = shell.build("dash");
    shell.stack.add_named(&w, Some("dash"));
    shell.built.borrow_mut().insert("dash".into(), w);
    shell.selected.replace(format!("dash:{}", crate::ui::lovelace::current_key()));
    shell.fill_drawer();
    {
        let me = Rc::downgrade(&shell);
        live::watch(&split, "", move |c| {
            let Some(s) = me.upgrade() else { return };
            // Repairs are counted once it's known you're an admin (after the registries).
            if matches!(c, Change::Status | Change::Registry) && live::active().is_some_and(|c| c.connected() && c.is_admin()) && !REPAIRS_FETCHED.with(|f| f.replace(true)) {
                fetch_repairs();
            }
            if let Change::Status = c
                && live::active().is_none_or(|c| !c.connected()) {
                    REPAIRS_FETCHED.with(|f| f.set(false));
                }
            if matches!(c, Change::Notifications | Change::Registry | Change::Status | Change::Lovelace(_)) {
                s.fill_drawer();
            }
        });
    }
    {
        let w = win.clone();
        split.connect_show_sidebar_notify(move |sp| {
            if sp.shows_sidebar() {
                if let Some(s) = current() {
                    s.fill_drawer();
                }
                gtk::prelude::GtkWindowExt::set_focus(w.widget(), None::<&gtk::Widget>);
            }
        });
    }
    // For checking screens on a device: HOMECTRL_TAB=logbook|history|…, HOMECTRL_DRAWER=1,
    // HOMECTRL_PAGE=you|settings|entity/light.x|…
    if let Ok(tab) = crate::hook!("HOMECTRL_TAB") {
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || select(&tab));
    }
    if crate::hook!("HOMECTRL_DRAWER").is_ok_and(|v| v == "1") {
        let s = split.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || s.set_show_sidebar(true));
    }
    #[cfg(feature = "testhooks")]
    crate::ui::shot::start(win);
    if let Ok(p) = crate::hook!("HOMECTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            for one in p.split(',') {
                crate::ui::open_target(&w, one);
            }
        });
    }
    // HOMECTRL_SCROLL=<px> scrolls the screen on top down that far once it's loaded.
    if let Some(px) = crate::hook!("HOMECTRL_SCROLL").ok().and_then(|v| v.parse::<f64>().ok()) {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(3500), move || {
            fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
                if let Some(s) = w.downcast_ref::<gtk::ScrolledWindow>()
                    && s.vscrollbar_policy() != gtk::PolicyType::Never && s.is_mapped() && s.vadjustment().upper() > s.vadjustment().page_size() + 1.0 {
                        return Some(s.clone());
                    }
                let mut c = w.first_child();
                while let Some(ch) = c {
                    if let Some(s) = find(&ch) {
                        return Some(s);
                    }
                    c = ch.next_sibling();
                }
                None
            }
            let root: gtk::Widget = match w.widget().visible_dialog() {
                Some(d) => d.upcast(),
                None => w.nav().visible_page().map(|p| p.upcast()).unwrap_or_else(|| w.widget().clone().upcast()),
            };
            if let Some(sc) = find(&root) {
                sc.vadjustment().set_value(px);
            }
        });
    }
    // HOMECTRL_TEST_SOAK=<secs> (test builds): every few seconds the next tab or screen, for long runs.
    #[cfg(feature = "testhooks")]
    {
        let steps = ["home", "entities", "assist", "logbook", "history", "energy", "media", "todo", "calendar", "search", "you", "settings", "server", "favourites", "notifications", "dashboards", "entity/light.ceiling_lights", "entity/climate.hvac", "entity/sensor.outside_temperature", "camera/camera.demo_camera", "logbook/light.ceiling_lights", "entity/media_player.living_room", "entity/cover.kitchen_window", "entity/vacuum.0_ground_floor", "entity/lock.front_door", "entity/alarm_control_panel.security", "dashboard/test-sections", "dashboard/test-sections/energy", "quick/light.kitchen_lights"]
            .into_iter()
            .map(|t| {
                let w = win.clone();
                (t, std::rc::Rc::new(move || crate::ui::open_target(&w, t)) as std::rc::Rc<dyn Fn()>)
            })
            .collect();
        crate::ui::soak::start(win.widget(), "HOMECTRL_TEST_SOAK", "HOMECTRL_TEST_FONT", steps);
        // HOMECTRL_TEST_FRAMES=12: after 12 s, scrolls the longest visible list for 4 s and prints the frame times.
        crate::ui::frametest::schedule(win.widget(), "HOMECTRL_TEST_FRAMES");
    }
    adw::NavigationPage::builder().title("HomeCtrl").tag("home").child(&split).build()
}

/// Counts Home Assistant's repairs (for the Settings badge, as its sidebar does for admins).
fn fetch_repairs() {
    let Some(c) = live::active() else { return };
    if !c.is_admin() {
        return;
    }
    crate::rt::spawn_local(async move {
        if let Ok(v) = c.call(serde_json::json!({"type": "repairs/list_issues"})).await {
            let n = v["issues"].as_array().map(|a| a.iter().filter(|i| i["ignored"].as_bool() != Some(true)).count()).unwrap_or(0);
            REPAIRS.with(|r| r.replace(n));
            if let Some(s) = current() {
                s.fill_drawer();
            }
        }
    });
}

/// Home Assistant's repairs not ignored (admins only; 0 until fetched).
pub fn repairs_count() -> usize {
    REPAIRS.with(|r| *r.borrow())
}
