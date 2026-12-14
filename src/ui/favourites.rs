// SPDX-License-Identifier: GPL-3.0-only
//! Editing the favourites: their order (up and down), removing, and adding from a searchable list.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::servers;
use crate::i18n::t;
use crate::live;
use crate::model;
use crate::ui::widgets;
use crate::ui::window::Window;

fn set(f: impl FnOnce(&mut Vec<String>)) {
    if let Some(s) = servers::active() {
        servers::update(&s.id, |s| f(&mut s.favourites));
    }
}

pub fn open(win: &Window) {
    let col = widgets::column();
    let g = widgets::Group::new(Some(t("Favourites"))).with_footer(t("They show first on the Home tab, in this order."));
    col.append(&g.root);
    let add = widgets::icon_label_button("list-add-symbolic", t("Add favourites"), &["secondary"]);
    add.set_margin_start(16);
    add.set_margin_end(16);
    add.set_margin_top(14);
    col.append(&add);
    let fill: Rc<dyn Fn()> = {
        let g = g.clone();
        Rc::new(move || {
            g.clear();
            let favs = servers::active().map(|s| s.favourites).unwrap_or_default();
            let c = live::active();
            if favs.is_empty() {
                g.add(&widgets::row(t("No favourites yet"), Some(t("Add some below, or tap the star on any entity.")), Some("non-starred-symbolic")));
            }
            let n = favs.len();
            for (i, id) in favs.iter().enumerate() {
                let (name, icon) = match c.as_ref().and_then(|c| c.entity(id).map(|e| (c.name(id), model::icon(&e)))) {
                    Some(x) => x,
                    None => (id.clone(), "homectrl-binary-symbolic"),
                };
                let r = widgets::row(&name, Some(id), Some(icon));
                for (icon, tip, delta) in [("go-up-symbolic", t("Move up"), -1i64), ("go-down-symbolic", t("Move down"), 1)] {
                    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat"]).valign(gtk::Align::Center).build();
                    let j = i as i64 + delta;
                    b.set_sensitive(j >= 0 && (j as usize) < n);
                    b.connect_clicked(move |_| {
                        set(|v| {
                            if j >= 0 && (j as usize) < v.len() && i < v.len() {
                                v.swap(i, j as usize);
                            }
                        })
                    });
                    r.add_suffix(&b);
                }
                let rm = gtk::Button::builder().icon_name("list-remove-symbolic").tooltip_text(t("Remove")).css_classes(["flat"]).valign(gtk::Align::Center).build();
                let id2 = id.clone();
                rm.connect_clicked(move |_| set(|v| v.retain(|x| *x != id2)));
                r.add_suffix(&rm);
                g.add(&r);
            }
        })
    };
    fill();
    {
        let fill = fill.clone();
        servers::watch(&g.root, move || fill());
    }
    {
        let w = win.clone();
        add.connect_clicked(move |_| picker(&w));
    }
    let (page, _) = widgets::page(t("Favourites"), servers::active().map(|s| s.title()).as_deref(), &widgets::scroll(&col));
    win.push(&page);
}

/// A sheet to pick entities to add.
fn picker(win: &Window) {
    let d = adw::Dialog::builder().title(t("Add favourites")).content_width(440).content_height(640).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(16);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search entities")).build();
    body.append(&search);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let fill = {
        let (list, search) = (list.clone(), search.clone());
        move || {
            while let Some(ch) = list.first_child() {
                list.remove(&ch);
            }
            let Some(c) = live::active() else { return };
            let favs = servers::active().map(|s| s.favourites).unwrap_or_default();
            let q = search.text().to_lowercase();
            let mut ids: Vec<String> = c.entities.borrow().keys().filter(|i: &&String| !favs.contains(*i)).cloned().collect();
            ids.retain(|i| q.is_empty() || i.contains(&q) || c.name(i).to_lowercase().contains(&q));
            ids.sort_by_key(|i| c.name(i).to_lowercase());
            for id in ids.into_iter().take(150) {
                let Some(e) = c.entity(&id) else { continue };
                let r = widgets::row(&c.name(&id), Some(&id), Some(model::icon(&e)));
                r.add_suffix(&gtk::Image::from_icon_name("list-add-symbolic"));
                r.set_activatable(true);
                let id2 = id.clone();
                r.connect_activated(move |row| {
                    set(|v| {
                        if !v.contains(&id2) {
                            v.push(id2.clone());
                        }
                    });
                    row.set_sensitive(false);
                    row.set_subtitle(crate::i18n::t("Added"));
                });
                list.append(&r);
            }
        }
    };
    fill();
    {
        let fill = fill.clone();
        search.connect_search_changed(move |_| fill());
    }
    widgets::sheet(win, &d, &body);
    glib::idle_add_local_once(move || {
        search.grab_focus();
    });
}
