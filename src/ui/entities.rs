// SPDX-License-Identifier: GPL-3.0-only
//! Entities: every entity, searchable by name, id or area, filtered by kind. Switches and lights
//! toggle right in the list; a tap opens the details.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::{f, t};
use crate::live::{self, Change};
use crate::model;
use crate::ui::widgets;
use crate::ui::window::Window;

const MAX_ROWS: usize = 300;

fn toggles(domain: &str) -> bool {
    matches!(domain, "light" | "switch" | "fan" | "input_boolean" | "automation" | "siren" | "humidifier")
}

/// One entity as a row: icon tile, name, state; a switch for things that toggle.
pub fn entity_row(win: &Window, id: &str, subtitle_area: bool) -> adw::ActionRow {
    let r = adw::ActionRow::builder().activatable(true).build();
    let icon = widgets::icon_tile("homectrl-binary-symbolic", None);
    r.add_prefix(&icon);
    let state = gtk::Label::builder().css_classes(["meta"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(14).build();
    r.add_suffix(&state);
    let domain = id.split('.').next().unwrap_or("").to_string();
    let sw = if toggles(&domain) {
        let s = gtk::Switch::builder().valign(gtk::Align::Center).build();
        r.add_suffix(&s);
        Some(s)
    } else {
        None
    };
    let updating = Rc::new(Cell::new(false));
    let fill = {
        let (r, icon, state, sw, id, updating) = (r.clone(), icon.clone(), state.clone(), sw.clone(), id.to_string(), updating.clone());
        move || {
            let Some(c) = live::active() else { return };
            let Some(e) = c.entity(&id) else { return };
            r.set_title(&glib::markup_escape_text(&c.name(&id)));
            let mut sub = vec![];
            if subtitle_area
                && let Some(a) = c.area_of(&id).and_then(|a| c.area_name(&a)) {
                    sub.push(a);
                }
            sub.push(id.clone());
            r.set_subtitle(&glib::markup_escape_text(&sub.join(" · ")));
            icon.set_icon_name(Some(model::icon(&e)));
            if model::is_on(&e) {
                icon.add_css_class("accent");
            } else {
                icon.remove_css_class("accent");
            }
            match &sw {
                Some(s) => {
                    updating.set(true);
                    s.set_active(e.state == "on");
                    s.set_sensitive(!e.unavailable());
                    updating.set(false);
                    state.set_visible(e.unavailable() || e.domain() == "light" && e.state == "on");
                    state.set_label(&model::state_text(&e));
                }
                None => state.set_label(&model::state_text(&e)),
            }
        }
    };
    fill();
    live::watch_entity(&r, id, fill);
    if let Some(s) = &sw {
        let (w, id) = (win.clone(), id.to_string());
        s.connect_active_notify(move |s| {
            if updating.get() {
                return;
            }
            crate::app::haptic(if s.is_active() { "button-pressed" } else { "button-released" });
            if let Some(e) = live::active().and_then(|c| c.entity(&id)) {
                let d = e.domain().to_string();
                crate::ui::tile::act(&w, &e, &d, if s.is_active() { "turn_on" } else { "turn_off" }, serde_json::json!({}));
            }
        });
    }
    let (w, id) = (win.clone(), id.to_string());
    r.connect_activated(move |_| crate::ui::detail::open(&w, &id));
    r
}

pub fn tab(win: &Window) -> gtk::Widget {
    let col = widgets::column();
    col.set_margin_top(8);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search entities")).margin_start(16).margin_end(16).margin_bottom(8).build();
    col.append(&search);
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chips.add_css_class("chips");
    col.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&chips).build());
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&content);
    let domain = Rc::new(RefCell::new(String::new()));
    let shown_key = Rc::new(RefCell::new(String::new()));
    let me_cell: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let render: Rc<dyn Fn(bool)> = {
        let (win, content, chips, search, domain, shown_key) = (win.clone(), content.clone(), chips.clone(), search.clone(), domain.clone(), shown_key.clone());
        let me: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = me_cell.clone();
        let me2 = me.clone();
        let f: Rc<dyn Fn(bool)> = Rc::new(move |force: bool| {
            let Some(c) = live::active() else { return };
            if !c.loaded() {
                widgets::clear(&content);
                content.append(&widgets::loading());
                shown_key.borrow_mut().clear();
                return;
            }
            let q = search.text().to_lowercase();
            let dom = domain.borrow().clone();
            let mut ids: Vec<String> = c.entities.borrow().keys().cloned().collect();
            let key = format!("{q}|{dom}|{}", ids.len());
            if !force && *shown_key.borrow() == key {
                return;
            }
            shown_key.replace(key);
            // Chips for the kinds there are.
            widgets::clear(&chips);
            let mut domains: Vec<&str> = model::DOMAINS.iter().copied().filter(|d| ids.iter().any(|i| i.split('.').next() == Some(d))).collect();
            let mut others: Vec<String> = ids.iter().map(|i| i.split('.').next().unwrap_or("").to_string()).filter(|d| !model::DOMAINS.contains(&d.as_str())).collect();
            others.sort();
            others.dedup();
            if !others.is_empty() {
                domains.push("other");
            }
            for d in std::iter::once("").chain(domains.iter().copied()) {
                let label = if d.is_empty() { t("All") } else { model::domain_name(d) };
                let b = gtk::ToggleButton::builder().label(label).active(dom == d).build();
                let (domain, d2, me) = (domain.clone(), d.to_string(), me2.clone());
                b.connect_clicked(move |_| {
                    domain.replace(d2.clone());
                    if let Some(r) = { let v = me.borrow().clone(); v } {
                        glib::idle_add_local_once(move || r(true));
                    }
                });
                chips.append(&b);
            }
            widgets::clear(&content);
            let names: std::collections::HashMap<String, String> = ids.iter().map(|i| (i.clone(), c.name(i))).collect();
            ids.retain(|i| {
                let d = i.split('.').next().unwrap_or("");
                let dom_ok = dom.is_empty() || d == dom || dom == "other" && !model::DOMAINS.contains(&d);
                let area = c.area_of(i).and_then(|a| c.area_name(&a)).unwrap_or_default().to_lowercase();
                dom_ok && (q.is_empty() || i.contains(&q) || names[i].to_lowercase().contains(&q) || area.contains(&q))
            });
            ids.sort_by(|a, b| a.split('.').next().cmp(&b.split('.').next()).then(names[a].to_lowercase().cmp(&names[b].to_lowercase())));
            if ids.is_empty() {
                content.append(&widgets::status_page("system-search-symbolic", t("Nothing found"), Some(t("Try another name, or another kind."))));
                return;
            }
            let total = ids.len();
            let mut groups: Vec<(String, widgets::Group)> = vec![];
            for id in ids.iter().take(MAX_ROWS) {
                let d = id.split('.').next().unwrap_or("");
                let gname = if model::domain_name(d) != t("Other") { model::domain_name(d).to_string() } else { model::capitalise(d) };
                if groups.last().is_none_or(|(n, _)| *n != gname) {
                    let g = widgets::Group::new(Some(&gname));
                    content.append(&g.root);
                    groups.push((gname.clone(), g));
                }
                if let Some((_, g)) = groups.last() {
                    g.add(&entity_row(&win, id, true));
                }
            }
            if total > MAX_ROWS {
                content.append(&widgets::banner(&f("Showing {shown} of {total}. Search to find the rest.", &[("shown", &MAX_ROWS), ("total", &total)]), "info"));
            }
        });
        me.replace(Some(f.clone()));
        f
    };
    // It holds itself: let go once the page is closed (release.rs).
    crate::ui::release::on_close(&content, move || {
        me_cell.take();
    });
    render(true);
    {
        let r = render.clone();
        search.connect_search_changed(move |_| r(false));
    }
    {
        let r = render.clone();
        live::watch(&content, "", move |ch| match ch {
            Change::Registry | Change::Status => r(true),
            Change::Entities(list) if list.is_empty() => r(true),
            Change::Entities(_) => r(false),
            _ => {}
        });
    }
    SEARCH.with(|s| s.set(Some(&search)));
    widgets::scroll(&col).upcast()
}

thread_local! {
    static SEARCH: gtk::glib::WeakRef<gtk::SearchEntry> = gtk::glib::WeakRef::new();
}

/// Opens Entities with the search field focused ("search" target, desktop action).
pub fn focus_search(win: &Window) {
    crate::ui::home::open_search(win);
    if let Some(s) = SEARCH.with(|s| s.upgrade()) {
        s.grab_focus();
    }
}
