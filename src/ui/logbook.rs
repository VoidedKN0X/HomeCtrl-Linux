// SPDX-License-Identifier: GPL-3.0-only
//! The logbook: what happened in the home, newest first, by day; for everything or one entity.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::Value;

use crate::data::prefs;
use crate::i18n::{f, t};
use crate::live;
use crate::model;
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

fn describe(c: &live::Conn, e: &Value) -> (String, String, Option<String>) {
    let id = e["entity_id"].as_str().map(str::to_owned);
    let name = e["name"].as_str().map(str::to_owned).or_else(|| id.as_ref().map(|i| c.name(i))).unwrap_or_default();
    let msg = match e["message"].as_str() {
        Some(m) => m.to_string(),
        None => match (e["state"].as_str(), id.as_ref().and_then(|i| c.entity(i))) {
            (Some(s), Some(mut ent)) => {
                ent.state = s.to_string();
                f("changed to {state}", &[("state", &model::state_text(&ent).to_lowercase())])
            }
            (Some(s), None) => f("changed to {state}", &[("state", &s)]),
            _ => String::new(),
        },
    };
    (name, msg, id)
}

fn fill(win: &Window, list: &gtk::Box, entity: Option<String>, hours: u32) {
    widgets::clear(list);
    list.append(&widgets::loading());
    let Some(c) = live::active() else { return };
    let session = c.session();
    let end = crate::api::now_secs();
    let start = end - hours as i64 * 3600;
    let (win, list) = (win.clone(), list.clone());
    rt::spawn_local(async move {
        let e2 = entity.clone();
        let r = rt::run(async move { crate::api::ha::logbook(&session, start, end, e2.as_deref()).await }).await;
        widgets::clear(&list);
        let Some(c) = live::active() else { return };
        match r {
            Err(e) => {
                list.append(&widgets::banner(&e.message(), "error"));
            }
            Ok(items) if items.is_empty() => {
                list.append(&widgets::status_page("view-list-bullet-symbolic", t("Nothing happened"), Some(t("Nothing was logged in this time."))));
            }
            Ok(items) => {
                let mut day = String::new();
                let mut group: Option<widgets::Group> = None;
                for it in items.iter().take(400) {
                    let when = it["when"].as_f64().or_else(|| it["when"].as_str().and_then(crate::api::ha::parse_time)).unwrap_or(0.0);
                    let d = crate::fmt::day(when);
                    if d != day || group.is_none() {
                        day = d.clone();
                        let g = widgets::Group::new(Some(&d));
                        list.append(&g.root);
                        group = Some(g);
                    }
                    let (name, msg, id) = describe(&c, it);
                    let icon = id.as_ref().and_then(|i| c.entity(i)).map(|e| model::icon(&e)).unwrap_or("homectrl-binary-symbolic");
                    let row = widgets::row(&name, Some(&msg), Some(icon));
                    row.add_suffix(&gtk::Label::builder().label(crate::fmt::clock(when)).css_classes(["meta"]).valign(gtk::Align::Center).build());
                    if let Some(id) = id.filter(|i| c.entity(i).is_some()) {
                        row.set_activatable(true);
                        let w = win.clone();
                        row.connect_activated(move |_| crate::ui::detail::open(&w, &id));
                    }
                    if let Some(g) = &group {
                        g.add(&row);
                    }
                }
            }
        }
    });
}

fn hours_chips(on: impl Fn(u32) + 'static) -> gtk::Box {
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chips.add_css_class("chips");
    let cur = prefs::load().logbook_hours;
    let on = Rc::new(on);
    let mut first: Option<gtk::ToggleButton> = None;
    for (h, label) in [(1u32, t("1 hour")), (6, t("6 hours")), (24, t("24 hours")), (72, t("3 days")), (168, t("7 days"))] {
        let b = gtk::ToggleButton::builder().label(label).active(cur == h).build();
        if let Some(fb) = &first {
            b.set_group(Some(fb));
        } else {
            first = Some(b.clone());
        }
        let on = on.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                prefs::update(|p| p.logbook_hours = h);
                on(h);
            }
        });
        chips.append(&b);
    }
    chips
}

pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let col = widgets::column();
    col.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    col.append(&widgets::page_title(t("Logbook")));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    {
        let (w, l) = (win.clone(), list.clone());
        col.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&hours_chips(move |h| fill(&w, &l, None, h))).build());
    }
    col.append(&list);
    let refresh = widgets::square_button("view-refresh-symbolic", t("Refresh"));
    refresh.set_margin_end(6);
    {
        let (w, l) = (win.clone(), list.clone());
        refresh.connect_clicked(move |_| fill(&w, &l, None, prefs::load().logbook_hours));
    }
    header.pack_end(&refresh);
    // Loaded when the tab is first shown, and again when connected.
    let loaded = Rc::new(std::cell::Cell::new(false));
    {
        let (w, l, loaded) = (win.clone(), list.clone(), loaded.clone());
        list.connect_map(move |_| {
            if !loaded.replace(true) {
                fill(&w, &l, None, prefs::load().logbook_hours);
            }
        });
    }
    {
        let (w, l) = (win.clone(), list.clone());
        live::watch(&list, "", move |ch| {
            if let live::Change::Status = ch {
                if live::active().is_some_and(|c| c.connected()) && l.is_mapped() {
                    let (w, l) = (w.clone(), l.clone());
                    glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || fill(&w, &l, None, prefs::load().logbook_hours));
                }
            }
        });
    }
    widgets::scroll(&col).upcast()
}

/// The logbook of one entity, as its own screen.
pub fn open_for(win: &Window, id: &str) {
    let name = live::active().map(|c| c.name(id)).unwrap_or_else(|| id.to_string());
    let col = widgets::column();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (w, l, id2) = (win.clone(), list.clone(), id.to_string());
    col.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&hours_chips(move |h| fill(&w, &l, Some(id2.clone()), h))).build());
    col.append(&list);
    let (page, _) = widgets::page(t("Logbook"), Some(&name), &widgets::scroll(&col));
    win.push(&page);
    fill(win, &list, Some(id.to_string()), prefs::load().logbook_hours);
}
