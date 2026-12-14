// SPDX-License-Identifier: GPL-3.0-only
//! You: who you are signed in as, the server in use and how it's reached, your servers (switch,
//! add, set up), and the way to Settings and Home Assistant's notifications.

use adw::prelude::*;
use serde_json::json;

use crate::data::servers;
use crate::i18n::{f, t};
use crate::live::{self, Change, Status};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window) {
    let col = widgets::column();
    // The profile card.
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    card.add_css_class("ctrl-card");
    card.add_css_class("card-margin");
    let avatar = gtk::Image::builder().icon_name("avatar-default-symbolic").pixel_size(30).css_classes(["lock-badge"]).valign(gtk::Align::Center).build();
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 4);
    texts.set_valign(gtk::Align::Center);
    texts.set_hexpand(true);
    let who = gtk::Label::builder().css_classes(["title-row"]).xalign(0.0).wrap(true).build();
    let srv = gtk::Label::builder().css_classes(["meta"]).xalign(0.0).wrap(true).build();
    let state_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    texts.append(&who);
    texts.append(&srv);
    texts.append(&state_slot);
    card.append(&avatar);
    card.append(&texts);
    col.append(&card);
    let fill = {
        let (who, srv, state_slot) = (who.clone(), srv.clone(), state_slot.clone());
        move || {
            let s = servers::active();
            let c = live::active();
            who.set_label(&s.as_ref().map(|s| if s.user_name.is_empty() { s.title() } else { s.user_name.clone() }).unwrap_or_default());
            let mut parts = vec![];
            if let Some(s) = &s {
                parts.push(s.title());
            }
            if let Some(c) = &c {
                if !c.ha_version.borrow().is_empty() {
                    parts.push(format!("Home Assistant {}", c.ha_version.borrow()));
                }
            }
            srv.set_label(&parts.join(" · "));
            widgets::clear(&state_slot);
            let (txt, kind) = match c.as_ref().map(|c| c.status()) {
                Some(Status::Connected) => (if c.as_ref().is_some_and(|c| c.session().on_local()) { t("Connected at home") } else { t("Connected remotely") }, "on"),
                Some(Status::Offline(_)) => (t("Offline"), "warning"),
                Some(Status::SignedOut) => (t("Signed out"), "error"),
                Some(Status::Locked) => (t("Locked"), ""),
                _ => (t("Connecting"), ""),
            };
            state_slot.append(&widgets::status(txt, kind));
        }
    };
    fill();
    {
        let fill = fill.clone();
        live::watch(&card, "", move |c| {
            if let Change::Status = c {
                fill();
            }
        });
    }
    // Who is signed in (also kept for next time).
    if let Some(c) = live::active() {
        let (fill, id) = (fill.clone(), c.server_id.clone());
        rt::spawn_local(async move {
            if let Ok(u) = c.call(json!({"type": "auth/current_user"})).await {
                let name = u["name"].as_str().unwrap_or("").to_string();
                if !name.is_empty() && servers::get(&id).is_some_and(|s| s.user_name != name) {
                    servers::update(&id, |s| s.user_name = name);
                }
                fill();
            }
        });
    }
    // Servers.
    let g = widgets::Group::new(Some(t("Servers"))).with_footer(t("Tap a server to switch to it. Its settings hold its addresses, notifications and sign-in."));
    col.append(&g.root);
    let fill_servers = {
        let (g, w) = (g.clone(), win.clone());
        move || {
            g.clear();
            let active = servers::active().map(|s| s.id).unwrap_or_default();
            for s in servers::list() {
                let sub = [s.internal_url.as_str(), s.external_url.as_str()].into_iter().filter(|u| !u.is_empty()).collect::<Vec<_>>().join(" · ");
                let r = widgets::row(&s.title(), Some(&sub), Some("network-server-symbolic"));
                if s.id == active {
                    r.add_suffix(&gtk::Box::builder().css_classes(["status-dot", "on"]).valign(gtk::Align::Center).tooltip_text(t("In use")).build());
                }
                let cog = gtk::Button::builder().icon_name("emblem-system-symbolic").tooltip_text(t("Server settings")).css_classes(["flat"]).valign(gtk::Align::Center).build();
                let (w2, id) = (w.clone(), s.id.clone());
                cog.connect_clicked(move |_| crate::ui::server::open(&w2, &id));
                r.add_suffix(&cog);
                r.set_activatable(true);
                let (w2, id, is_active) = (w.clone(), s.id.clone(), s.id == active);
                r.connect_activated(move |_| {
                    if is_active {
                        crate::ui::server::open(&w2, &id);
                    } else {
                        servers::set_active(&id);
                        w2.toast(&f("Switched to {name}", &[("name", &servers::get(&id).map(|s| s.title()).unwrap_or_default())]));
                    }
                });
                g.add(&r);
            }
            let w2 = w.clone();
            g.add(&widgets::nav_row(t("Add server"), None, Some("list-add-symbolic"), move || crate::ui::signin::open(&w2, None)));
        }
    };
    fill_servers();
    servers::watch(&g.root, fill_servers);
    // More.
    let more = widgets::Group::new(None);
    {
        let w = win.clone();
        more.add(&widgets::nav_row(t("Notifications"), Some(t("Home Assistant's notifications")), Some("preferences-system-notifications-symbolic"), move || crate::ui::notifications::open(&w, None)));
    }
    {
        let w = win.clone();
        more.add(&widgets::nav_row(t("Favourites"), Some(t("What the Home tab shows first, in your order")), Some("starred-symbolic"), move || crate::ui::favourites::open(&w)));
    }
    {
        let w = win.clone();
        more.add(&widgets::nav_row(t("Settings"), Some(t("Look, app lock, privacy")), Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    }
    {
        let w = win.clone();
        more.add(&widgets::nav_row(t("About HomeCtrl"), Some(&format!("{} {}", t("Version"), env!("CARGO_PKG_VERSION"))), Some("dialog-information-symbolic"), move || about(&w)));
    }
    col.append(&more.root);
    let (page, _) = widgets::page(t("You"), None, &widgets::scroll(&col));
    win.push(&page);
}

fn about(win: &Window) {
    let a = adw::AboutDialog::builder()
        .application_name("HomeCtrl")
        .application_icon(crate::APP_ICON)
        .version(env!("CARGO_PKG_VERSION"))
        .developer_name("VKNXWorks")
        .license_type(gtk::License::Gpl30Only)
        .comments(t("A native Home Assistant app for Linux phones, part of the Ctrl series."))
        .build();
    a.present(Some(win.widget()));
}
