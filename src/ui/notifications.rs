// SPDX-License-Identifier: GPL-3.0-only
//! Home Assistant's notifications (persistent notifications): read and dismiss them.

use adw::prelude::*;
use serde_json::json;

use crate::data::servers;
use crate::i18n::t;
use crate::live::{self, Change};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

fn dismiss(win: &Window, ids: Vec<String>) {
    let Some(c) = live::active() else { return };
    let w = win.clone();
    rt::spawn_local(async move {
        for id in ids {
            if let Err(e) = c.service("persistent_notification", "dismiss", None, json!({"notification_id": id})).await {
                w.toast(&e.message());
                break;
            }
        }
    });
}

/// Opens the list (of server `server` when a notification of another server was tapped).
pub fn open(win: &Window, server: Option<&str>) {
    if let Some(s) = server.filter(|s| servers::active().is_none_or(|a| a.id != *s) && servers::get(s).is_some()) {
        servers::set_active(s);
    }
    let col = widgets::column();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
    list.set_margin_top(8);
    col.append(&list);
    let (page, header) = widgets::page(t("Notifications"), servers::active().map(|s| s.title()).as_deref(), &widgets::scroll(&col));
    let all = gtk::Button::builder().label(t("Dismiss all")).css_classes(["flat"]).valign(gtk::Align::Center).build();
    header.pack_end(&all);
    {
        let w = win.clone();
        all.connect_clicked(move |_| {
            let ids: Vec<String> = live::active().map(|c| c.notifications.borrow().keys().cloned().collect()).unwrap_or_default();
            dismiss(&w, ids);
        });
    }
    let fill = {
        let (list, w, all) = (list.clone(), win.clone(), all.clone());
        move || {
            widgets::clear(&list);
            let items: Vec<(String, serde_json::Value)> = live::active().map(|c| c.notifications.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
            all.set_visible(items.len() > 1);
            if items.is_empty() {
                list.append(&widgets::status_page("preferences-system-notifications-symbolic", t("No notifications"), Some(t("Notifications from Home Assistant show up here."))));
                return;
            }
            let mut items = items;
            items.sort_by(|a, b| b.1["created_at"].as_str().cmp(&a.1["created_at"].as_str()));
            for (id, v) in items {
                let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
                card.add_css_class("ctrl-card");
                card.set_margin_start(16);
                card.set_margin_end(16);
                let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let title = gtk::Label::builder().label(v["title"].as_str().filter(|s| !s.is_empty()).unwrap_or(t("Notification"))).css_classes(["title-row"]).xalign(0.0).wrap(true).hexpand(true).build();
                head.append(&title);
                let x = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(t("Dismiss")).css_classes(["flat"]).valign(gtk::Align::Start).build();
                let (w, id2) = (w.clone(), id.clone());
                x.connect_clicked(move |_| dismiss(&w, vec![id2.clone()]));
                head.append(&x);
                card.append(&head);
                // Home Assistant's notifications are Markdown (it showed "**bold**" with its asterisks).
                let msg = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).selectable(true).use_markup(true).build();
                msg.set_markup(&crate::ui::lovelace::markdown::to_markup(v["message"].as_str().unwrap_or("")));
                card.append(&msg);
                if let Some(when) = v["created_at"].as_str().and_then(crate::api::ha::parse_time) {
                    card.append(&gtk::Label::builder().label(crate::fmt::relative(when)).css_classes(["meta"]).xalign(0.0).build());
                }
                list.append(&card);
            }
        }
    };
    fill();
    live::watch(&list, "", move |c| {
        if matches!(c, Change::Notifications | Change::Status) {
            fill();
        }
    });
    win.push(&page);
}
