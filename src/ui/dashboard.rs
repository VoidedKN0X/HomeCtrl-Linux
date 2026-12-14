// SPDX-License-Identifier: GPL-3.0-only
//! Home: the hero (what's on, the weather, the connection), chips for Favourites and every area,
//! then tiles: favourites first, then each area, then what has no area, by kind.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::{prefs, servers};
use crate::i18n::{p, t};
use crate::live::{self, Change, Conn};
use crate::model;
use crate::ui::{tile, widgets};
use crate::ui::window::Window;

/// Tiles in a grid: two on a phone, more on wider screens.
pub fn grid() -> gtk::FlowBox {
    gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(2).max_children_per_line(4).column_spacing(10).row_spacing(10).margin_start(16).margin_end(16).build()
}

fn add_tiles(win: &Window, into: &gtk::Box, ids: &[String]) {
    let wides: Vec<&String> = ids.iter().filter(|i| tile::is_wide(i.split('.').next().unwrap_or(""))).collect();
    for w in wides {
        let t = tile::wide(win, w);
        t.set_margin_start(16);
        t.set_margin_end(16);
        t.set_margin_bottom(10);
        into.append(&t);
    }
    let g = grid();
    let mut any = false;
    for id in ids.iter().filter(|i| !tile::is_wide(i.split('.').next().unwrap_or(""))) {
        g.append(&tile::tile(win, id));
        any = true;
    }
    if any {
        into.append(&g);
    }
}

fn section_title(text: &str) -> gtk::Label {
    let l = widgets::section(text);
    l.add_css_class("group-title");
    l
}

/// Entities on the dashboard, sorted by kind and name.
fn dashboard_ids(c: &Conn) -> Vec<String> {
    let ents = c.entities.borrow();
    let mut ids: Vec<String> = ents.keys().filter(|id| c.visible(id) && model::DOMAINS.contains(&id.split('.').next().unwrap_or(""))).cloned().collect();
    let rank = |id: &str| model::DOMAINS.iter().position(|d| *d == id.split('.').next().unwrap_or("")).unwrap_or(99);
    drop(ents);
    let names: std::collections::HashMap<String, String> = ids.iter().map(|i| (i.clone(), c.name(i).to_lowercase())).collect();
    ids.sort_by(|a, b| rank(a).cmp(&rank(b)).then(names[a].cmp(&names[b])));
    ids
}

fn hero(win: &Window) -> gtk::Box {
    let h = gtk::Box::new(gtk::Orientation::Vertical, 14);
    h.add_css_class("hero");
    h.set_margin_start(16);
    h.set_margin_end(16);
    h.set_margin_top(4);
    h.set_margin_bottom(6);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["hero-label"]).build();
    let status_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    top.append(&label);
    top.append(&status_slot);
    h.append(&top);
    let mid = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let number = gtk::Label::builder().css_classes(["big-number"]).valign(gtk::Align::End).build();
    let what = gtk::Label::builder().css_classes(["title-row"]).valign(gtk::Align::End).margin_bottom(10).xalign(0.0).wrap(true).build();
    mid.append(&number);
    mid.append(&what);
    h.append(&mid);
    let weather = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let wicon = gtk::Image::builder().pixel_size(18).build();
    let wtext = gtk::Label::builder().css_classes(["meta"]).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    weather.append(&wicon);
    weather.append(&wtext);
    h.append(&weather);
    let fill = {
        let (label, status_slot, number, what, weather, wicon, wtext) = (label.clone(), status_slot.clone(), number.clone(), what.clone(), weather.clone(), wicon.clone(), wtext.clone());
        move || {
            let server = servers::active();
            let c = live::active();
            let name = c.as_ref().map(|c| c.location_name()).filter(|n| !n.is_empty()).or(server.as_ref().map(|s| s.title())).unwrap_or_default();
            label.set_label(&format!("{} / {}", t("Home").to_uppercase(), name.to_uppercase()));
            widgets::clear(&status_slot);
            let (txt, kind) = match c.as_ref().map(|c| c.status()) {
                Some(live::Status::Connected) => (if c.as_ref().is_some_and(|c| c.session().on_local()) { t("Local") } else { t("Online") }, "on"),
                Some(live::Status::Connecting) | None => (t("Connecting"), ""),
                Some(live::Status::Offline(_)) => (t("Offline"), "warning"),
                Some(_) => (t("Signed out"), "error"),
            };
            status_slot.append(&widgets::status(txt, kind));
            let Some(c) = c else { return };
            let ents = c.entities.borrow();
            let lights_on = ents.values().filter(|e| e.domain() == "light" && e.state == "on").count() as i64;
            let open = ents.values().filter(|e| matches!(e.domain(), "cover" | "lock") && model::is_on(e)).count() as i64;
            number.set_label(&lights_on.to_string());
            let mut parts = vec![p("light on", "lights on", lights_on, &[])];
            if open > 0 {
                parts.push(p("{n} open or unlocked", "{n} open or unlocked", open, &[]));
            }
            what.set_label(&parts.join(" · "));
            let w = ents.values().filter(|e| e.domain() == "weather").min_by(|a, b| a.id.cmp(&b.id)).cloned();
            drop(ents);
            match w {
                Some(w) => {
                    wicon.set_icon_name(Some(model::icon(&w)));
                    wtext.set_label(&format!("{} · {}", c.name(&w.id), model::state_text(&w)));
                    weather.set_visible(true);
                }
                None => weather.set_visible(false),
            }
        }
    };
    fill();
    let planned = Rc::new(Cell::new(false));
    live::watch(&h, "", move |ch| {
        if let Change::Entities(list) = ch {
            if !list.is_empty() && !list.iter().any(|i| i.starts_with("light.") || i.starts_with("weather.") || i.starts_with("cover.") || i.starts_with("lock.")) {
                return;
            }
        }
        if !planned.replace(true) {
            let (fill, planned) = (fill.clone(), planned.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                planned.set(false);
                fill();
            });
        }
    });
    let _ = win;
    h
}

/// The Home tab.
pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let _ = header;
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let col = widgets::column();
    col.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    col.append(&widgets::page_title(t("Home")));
    col.append(&hero(win));
    // Chips: All, Favourites, each area.
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chips.add_css_class("chips");
    let chip_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&chips).build();
    col.append(&chip_scroll);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&content);
    let built: Rc<RefCell<HashSet<String>>> = Rc::new(RefCell::new(HashSet::new()));
    let filter = Rc::new(RefCell::new(prefs::load().home_filter));

    let render: Rc<dyn Fn()> = {
        let (win, content, chips, built, filter) = (win.clone(), content.clone(), chips.clone(), built.clone(), filter.clone());
        Rc::new(move || {
            widgets::clear(&content);
            widgets::clear(&chips);
            built.borrow_mut().clear();
            let Some(server) = servers::active() else { return };
            let Some(c) = live::active() else {
                content.append(&widgets::loading());
                return;
            };
            if !c.loaded() {
                content.append(&widgets::loading());
                return;
            }
            let ids = dashboard_ids(&c);
            built.borrow_mut().extend(ids.iter().cloned());
            let areas = c.areas.borrow().clone();
            let cur = filter.borrow().clone();
            // The chips.
            let mut opts: Vec<(String, String)> = vec![(String::new(), t("All").to_string()), ("fav".into(), t("Favourites").to_string())];
            for a in &areas {
                if ids.iter().any(|i| c.area_of(i).as_deref() == Some(a.id.as_str())) {
                    opts.push((a.id.clone(), a.name.clone()));
                }
            }
            let cur = if opts.iter().any(|(k, _)| *k == cur) { cur } else { String::new() };
            for (key, name) in opts {
                let b = gtk::ToggleButton::builder().label(&name).active(key == cur).build();
                let (filter, key2) = (filter.clone(), key.clone());
                let rerender = RERENDER.with(|r| r.borrow().clone());
                b.connect_clicked(move |_| {
                    filter.replace(key2.clone());
                    prefs::update(|p| p.home_filter = key2.clone());
                    if let Some(r) = rerender.as_ref() {
                        let r = r.clone();
                        glib::idle_add_local_once(move || r());
                    }
                });
                chips.append(&b);
            }
            let favs: Vec<String> = server.favourites.iter().filter(|f| c.entities.borrow().contains_key(*f)).cloned().collect();
            let show_favs = |content: &gtk::Box, with_title: bool| {
                let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                if with_title {
                    let st = section_title(t("Favourites"));
                    st.set_hexpand(true);
                    head.append(&st);
                    let edit = gtk::Button::builder().label(t("Edit")).css_classes(["flat", "small"]).margin_end(20).valign(gtk::Align::End).build();
                    let w = win.clone();
                    edit.connect_clicked(move |_| crate::ui::favourites::open(&w));
                    head.append(&edit);
                    content.append(&head);
                }
                if favs.is_empty() {
                    let empty = gtk::Box::new(gtk::Orientation::Vertical, 10);
                    empty.add_css_class("ctrl-card");
                    empty.add_css_class("card-margin");
                    empty.append(&widgets::label(t("No favourites yet. Tap the star on any entity, or add them here."), &["dim-label"]));
                    let add = widgets::secondary_button(t("Add favourites"));
                    add.set_halign(gtk::Align::Start);
                    let w = win.clone();
                    add.connect_clicked(move |_| crate::ui::favourites::open(&w));
                    empty.append(&add);
                    content.append(&empty);
                } else {
                    add_tiles(&win, content, &favs);
                }
            };
            match cur.as_str() {
                "fav" => show_favs(&content, true),
                "" => {
                    if !favs.is_empty() {
                        show_favs(&content, true);
                    }
                    for a in &areas {
                        let in_area: Vec<String> = ids.iter().filter(|i| c.area_of(i).as_deref() == Some(a.id.as_str())).cloned().collect();
                        if in_area.is_empty() {
                            continue;
                        }
                        content.append(&section_title(&a.name));
                        add_tiles(&win, &content, &in_area);
                    }
                    let rest: Vec<String> = ids.iter().filter(|i| c.area_of(i).is_none_or(|a| !areas.iter().any(|x| x.id == a))).cloned().collect();
                    let mut by_domain: Vec<(&str, Vec<String>)> = vec![];
                    for id in rest {
                        let d = model::domain_name(id.split('.').next().unwrap_or(""));
                        match by_domain.iter_mut().find(|(n, _)| *n == d) {
                            Some((_, v)) => v.push(id),
                            None => by_domain.push((d, vec![id])),
                        }
                    }
                    for (d, list) in by_domain {
                        content.append(&section_title(d));
                        add_tiles(&win, &content, &list);
                    }
                    if ids.is_empty() {
                        content.append(&widgets::status_page("homectrl-home-symbolic", t("Nothing here yet"), Some(t("Home Assistant has no devices or entities to show."))));
                    }
                }
                area => {
                    let in_area: Vec<String> = ids.iter().filter(|i| c.area_of(i).as_deref() == Some(area)).cloned().collect();
                    let mut by_domain: Vec<(&str, Vec<String>)> = vec![];
                    for id in in_area {
                        let d = model::domain_name(id.split('.').next().unwrap_or(""));
                        match by_domain.iter_mut().find(|(n, _)| *n == d) {
                            Some((_, v)) => v.push(id),
                            None => by_domain.push((d, vec![id])),
                        }
                    }
                    for (d, list) in by_domain {
                        content.append(&section_title(d));
                        add_tiles(&win, &content, &list);
                    }
                }
            }
        })
    };
    RERENDER.with(|r| r.replace(Some(render.clone())));
    render();
    // Rebuilt when the registry changes, the full list arrives, entities come or go, or favourites change.
    let planned = Rc::new(Cell::new(false));
    let plan: Rc<dyn Fn()> = {
        let (render, planned) = (render.clone(), planned.clone());
        Rc::new(move || {
            if !planned.replace(true) {
                let (render, planned) = (render.clone(), planned.clone());
                glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                    planned.set(false);
                    render();
                });
            }
        })
    };
    {
        let (plan, built) = (plan.clone(), built.clone());
        live::watch(&content, "", move |ch| match ch {
            Change::Registry | Change::Status => plan(),
            Change::Entities(list) => {
                let b = built.borrow();
                if list.is_empty() || b.is_empty() || list.iter().any(|i| !b.contains(i) && model::DOMAINS.contains(&i.split('.').next().unwrap_or(""))) {
                    drop(b);
                    plan();
                }
            }
            _ => {}
        });
    }
    {
        let plan = plan.clone();
        let favs = RefCell::new(servers::active().map(|s| s.favourites).unwrap_or_default());
        servers::watch(&content, move || {
            let now = servers::active().map(|s| s.favourites).unwrap_or_default();
            if now != *favs.borrow() {
                favs.replace(now);
                plan();
            }
        });
    }
    outer.append(&widgets::scroll(&col));
    outer.upcast()
}

thread_local! {
    static RERENDER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}
