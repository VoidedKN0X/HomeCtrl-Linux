// SPDX-License-Identifier: GPL-3.0-only
//! Home, Entities, Assist and Logbook on the floating tab bar (CtrlBottomBar: a pill as wide as its
//! tabs; the selected tab shows its name next to its icon). The square button at the top right
//! opens You; the bell opens Home Assistant's notifications.

use adw::prelude::*;

use crate::i18n::t;
use crate::live::{self, Change, Status};
use crate::ui::widgets;
use crate::ui::window::Window;

/// The square profile button with a small accent square while connected (CtrlAvatarButton).
pub fn avatar(win: &Window) -> gtk::Widget {
    let o = gtk::Overlay::new();
    let b = widgets::square_button("avatar-default-symbolic", t("You"));
    o.set_child(Some(&b));
    let badge = gtk::Box::builder().css_classes(["avatar-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).visible(false).build();
    badge.set_margin_end(1);
    badge.set_margin_bottom(1);
    o.add_overlay(&badge);
    let fill = {
        let badge = badge.clone();
        move || badge.set_visible(live::active().is_some_and(|c| c.connected()))
    };
    fill();
    live::watch(&b, "", move |c| {
        if let Change::Status = c {
            fill();
        }
    });
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    o.set_valign(gtk::Align::Center);
    o.upcast()
}

/// The bell with the number of Home Assistant notifications.
pub fn bell(win: &Window) -> gtk::Widget {
    let o = gtk::Overlay::new();
    let b = widgets::square_button("preferences-system-notifications-symbolic", t("Notifications"));
    o.set_child(Some(&b));
    let count = gtk::Label::builder().css_classes(["count-badge"]).halign(gtk::Align::End).valign(gtk::Align::Start).visible(false).build();
    o.add_overlay(&count);
    let fill = {
        let count = count.clone();
        move || {
            let n = live::active().map(|c| c.notifications.borrow().len()).unwrap_or(0);
            count.set_label(&if n > 99 { "99+".to_string() } else { n.to_string() });
            count.set_visible(n > 0);
        }
    };
    fill();
    live::watch(&b, "", move |c| {
        if matches!(c, Change::Notifications | Change::Status) {
            fill();
        }
    });
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::notifications::open(&w, None));
    o.set_valign(gtk::Align::Center);
    o.set_margin_end(6);
    o.upcast()
}

/// A connection problem, under the header of every tab.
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

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, in the see-through
/// bar tone with a thin edge and a soft shadow. The selected tab is a soft pill of a deeper accent tone
/// with its icon and name; the others show just their icon (as in FilesCtrl).
fn tab_bar(stack: &gtk::Stack, tabs: &[Tab]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Image, gtk::Label)> = vec![];
    for tab in tabs {
        let img = gtk::Image::from_icon_name(tab.icon);
        let label = gtk::Label::builder().label(tab.title).css_classes(["ctrl-tab-label"]).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(tab.title).build();
        b.update_property(&[gtk::accessible::Property::Label(tab.title)]);
        let (st, n) = (stack.clone(), tab.name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::app::haptic("button-pressed");
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((tab.name, b, img, label));
    }
    let update = move |st: &gtk::Stack| {
        let cur = st.visible_child_name();
        for (name, b, img, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            img.set_pixel_size(if sel { 18 } else { 20 });
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

struct Tab {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let tabs = [
        Tab { name: "home", title: t("Home"), icon: "homectrl-home-symbolic" },
        Tab { name: "entities", title: t("Entities"), icon: "view-grid-symbolic" },
        Tab { name: "assist", title: t("Assist"), icon: "homectrl-assist-symbolic" },
        Tab { name: "logbook", title: t("Logbook"), icon: "view-list-bullet-symbolic" },
    ];
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).transition_duration(150).build();
    for tab in &tabs {
        let h = widgets::tab_header();
        h.pack_end(&avatar(win));
        let content = match tab.name {
            "home" => {
                h.pack_end(&bell(win));
                crate::ui::dashboard::tab(win, &h)
            }
            "entities" => crate::ui::entities::tab(win, &h),
            "assist" => crate::ui::assist::tab(win, &h),
            _ => crate::ui::logbook::tab(win, &h),
        };
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&connection_banner(win));
        body.append(&content);
        content.set_vexpand(true);
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&h);
        tv.set_content(Some(&body));
        stack.add_named(&tv, Some(tab.name));
    }
    let bar = tab_bar(&stack, &tabs);
    {
        let w = win.clone();
        stack.connect_visible_child_notify(move |_| gtk::prelude::GtkWindowExt::set_focus(w.widget(), None::<&gtk::Widget>));
    }
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bar);
    win.set_tabs(Some(stack.clone()));
    {
        let w = win.clone();
        gtk::glib::idle_add_local_once(move || gtk::prelude::GtkWindowExt::set_focus(w.widget(), None::<&gtk::Widget>));
    }
    // For checking screens on a device: HOMECTRL_TAB=entities, HOMECTRL_PAGE=you|settings|entity/light.x|…
    if let Ok(tab) = std::env::var("HOMECTRL_TAB") {
        stack.set_visible_child_name(&tab);
    }
    if let Ok(p) = std::env::var("HOMECTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            for one in p.split(',') {
                crate::ui::open_target(&w, one);
            }
        });
    }
    // HOMECTRL_SCROLL=<px> scrolls the screen on top down that far once it's loaded.
    if let Some(px) = std::env::var("HOMECTRL_SCROLL").ok().and_then(|v| v.parse::<f64>().ok()) {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(3000), move || {
            fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
                if let Some(s) = w.downcast_ref::<gtk::ScrolledWindow>() {
                    if s.vscrollbar_policy() != gtk::PolicyType::Never && s.is_mapped() {
                        return Some(s.clone());
                    }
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
    adw::NavigationPage::builder().title("HomeCtrl").tag("home").child(&overlay).build()
}
