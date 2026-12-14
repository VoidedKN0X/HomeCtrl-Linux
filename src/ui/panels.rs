// SPDX-License-Identifier: GPL-3.0-only
//! The pages of Home Assistant's sidebar besides the dashboards, drawn natively: History (the
//! entities you pick, over a time you pick), Energy (today's use and production), Media (Home
//! Assistant's media sources, played on the player you pick), To-do lists and Calendar.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::i18n::t;
use crate::live;
use crate::rt;
use crate::ui::lovelace::{self, Ctx, cards, look};
use crate::ui::widgets;
use crate::ui::window::Window;

fn ctx(win: &Window) -> Rc<Ctx> {
    Rc::new(Ctx { win: win.clone(), navigate: Box::new(|p| lovelace::navigate(p)) })
}

/// A row of chips, one selected; `on` gets the chosen key.
fn chips<K: Clone + PartialEq + 'static>(items: &[(K, String)], selected: &K, on: impl Fn(K) + 'static) -> gtk::ScrolledWindow {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("chips");
    let on = Rc::new(on);
    let mut first: Option<gtk::ToggleButton> = None;
    for (k, label) in items {
        let b = gtk::ToggleButton::builder().label(label).active(k == selected).build();
        match &first {
            Some(f) => b.set_group(Some(f)),
            None => first = Some(b.clone()),
        }
        let (on, k) = (on.clone(), k.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                on(k.clone());
            }
        });
        row.append(&b);
    }
    gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&row).build()
}

/// Entities of the given domains, by name.
fn of_domains(domains: &[&str]) -> Vec<String> {
    let Some(c) = live::active() else { return vec![] };
    let mut v: Vec<String> = c.entities.borrow().keys().filter(|i| domains.contains(&i.split('.').next().unwrap_or(""))).cloned().collect();
    v.sort_by_key(|i| c.name(i).to_lowercase());
    v
}

/// Calls `f` once the states are loaded (now or later), while `owner` lives.
fn when_loaded(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let done = Rc::new(Cell::new(false));
    let f = Rc::new(f);
    if live::active().is_some_and(|c| c.loaded()) {
        done.set(true);
        f();
    }
    live::watch(owner, "", move |ch| {
        if !done.get() && matches!(ch, live::Change::Entities(_) | live::Change::Registry) && live::active().is_some_and(|c| c.loaded()) {
            done.set(true);
            f();
        }
    });
}

// ---------------------------------------------------------------- history

thread_local! {
    static HISTORY_IDS: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// History: a graph for each entity you add, over 1 hour to 7 days.
pub fn history(win: &Window, actions: &gtk::Box) -> gtk::Widget {
    let col = widgets::column();
    col.set_margin_top(8);
    let hours = Rc::new(Cell::new(24u32));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
    list.set_margin_start(8);
    list.set_margin_end(8);
    let fill: Rc<dyn Fn()> = {
        let (list, hours) = (list.clone(), hours.clone());
        Rc::new(move || {
            widgets::clear(&list);
            let ids = HISTORY_IDS.with(|h| h.borrow().clone());
            if ids.is_empty() {
                list.append(&widgets::status_page("mdi-chart-box-symbolic", t("Choose entities"), Some(t("Add the entities whose history you want to see."))));
                return;
            }
            for id in ids {
                let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
                card.add_css_class("ha-card");
                let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                head.append(&gtk::Label::builder().label(live::active().map(|c| c.name(&id)).unwrap_or_else(|| id.clone())).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-card-header-small"]).build());
                let rm = gtk::Button::builder().icon_name("mdi-close-symbolic").tooltip_text(t("Remove")).css_classes(["flat", "circular"]).build();
                let (id2, list2) = (id.clone(), list.clone());
                let _ = list2;
                rm.connect_clicked(move |b| {
                    HISTORY_IDS.with(|h| h.borrow_mut().retain(|x| *x != id2));
                    if let Some(p) = b.ancestor(gtk::Box::static_type()).and_then(|w| w.ancestor(gtk::Box::static_type())) {
                        p.set_visible(false);
                    }
                });
                head.append(&rm);
                card.append(&head);
                card.append(&cards::history_chart(&id, hours.get() as f64, false));
                list.append(&card);
            }
        })
    };
    let range = chips(&[(1u32, t("1 hour").to_string()), (6, t("6 hours").into()), (24, t("24 hours").into()), (72, t("3 days").into()), (168, t("7 days").into())], &24, {
        let (fill, hours) = (fill.clone(), hours.clone());
        move |h| {
            hours.set(h);
            fill();
        }
    });
    col.append(&range);
    col.append(&list);
    let add = crate::ui::home::bar_button("mdi-plus-symbolic", t("Add entity"));
    {
        let (w, fill) = (win.clone(), fill.clone());
        add.connect_clicked(move |_| {
            let fill = fill.clone();
            pick_entity(&w, t("Add entity"), move |id| {
                HISTORY_IDS.with(|h| {
                    let mut h = h.borrow_mut();
                    if !h.contains(&id) {
                        h.push(id);
                    }
                });
                fill();
            });
        });
    }
    actions.append(&add);
    fill();
    widgets::scroll(&col).upcast()
}

/// A searchable list of entities; `on` gets the one tapped.
pub fn pick_entity(win: &Window, title: &str, on: impl Fn(String) + 'static) {
    let d = adw::Dialog::builder().title(title).content_width(440).content_height(640).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(16);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search entities")).build();
    body.append(&search);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    body.append(&list);
    let on = Rc::new(on);
    let fill = {
        let (list, search, d) = (list.clone(), search.clone(), d.clone());
        move || {
            while let Some(ch) = list.first_child() {
                list.remove(&ch);
            }
            let Some(c) = live::active() else { return };
            let q = search.text().to_lowercase();
            let mut ids: Vec<String> = c.entities.borrow().keys().cloned().collect();
            ids.retain(|i| q.is_empty() || i.contains(&q) || c.name(i).to_lowercase().contains(&q));
            ids.sort_by_key(|i| c.name(i).to_lowercase());
            for id in ids.into_iter().take(150) {
                let Some(e) = c.entity(&id) else { continue };
                let r = widgets::row(&c.name(&id), Some(&id), Some(look::entity_icon(&c, &e, None)));
                r.set_activatable(true);
                let (on, id2, d) = (on.clone(), id.clone(), d.clone());
                r.connect_activated(move |_| {
                    d.close();
                    on(id2.clone());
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

// ---------------------------------------------------------------- energy

/// Energy: today's grid use and return, solar, battery, gas and water, and your devices' use, from
/// Home Assistant's energy settings and statistics.
pub fn energy(win: &Window, actions: &gtk::Box) -> gtk::Widget {
    let _ = (win, actions);
    let col = widgets::column();
    col.set_margin_top(8);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_start(8);
    body.set_margin_end(8);
    col.append(&body);
    body.append(&widgets::loading());
    let loaded = Rc::new(Cell::new(false));
    let b2 = body.clone();
    body.connect_map(move |_| {
        if loaded.replace(true) {
            return;
        }
        let Some(c) = live::active() else { return };
        let body = b2.clone();
        rt::spawn_local(async move {
            let prefs = c.call(json!({"type": "energy/get_prefs"})).await.unwrap_or(Value::Null);
            widgets::clear(&body);
            let mut stats: Vec<(String, String, &'static str, String)> = vec![];
            for s in prefs["energy_sources"].as_array().into_iter().flatten() {
                match s["type"].as_str().unwrap_or("") {
                    "grid" => {
                        let from: Vec<String> = s["flow_from"].as_array().into_iter().flatten().filter_map(|f| f["stat_energy_from"].as_str().map(str::to_owned)).chain(s["stat_energy_from"].as_str().map(str::to_owned)).collect();
                        let to: Vec<String> = s["flow_to"].as_array().into_iter().flatten().filter_map(|f| f["stat_energy_to"].as_str().map(str::to_owned)).chain(s["stat_energy_to"].as_str().map(str::to_owned)).collect();
                        for f in from {
                            stats.push((f, t("Grid consumption").into(), "mdi-transmission-tower-symbolic", "kWh".into()));
                        }
                        for f in to {
                            stats.push((f, t("Returned to grid").into(), "mdi-transmission-tower-symbolic", "kWh".into()));
                        }
                    }
                    "solar" => stats.extend(s["stat_energy_from"].as_str().map(|f| (f.to_string(), t("Solar production").to_string(), "mdi-solar-power-symbolic", "kWh".to_string()))),
                    "battery" => {
                        stats.extend(s["stat_energy_from"].as_str().map(|f| (f.to_string(), t("Battery discharge").to_string(), "mdi-battery-symbolic", "kWh".to_string())));
                        stats.extend(s["stat_energy_to"].as_str().map(|f| (f.to_string(), t("Battery charge").to_string(), "mdi-battery-charging-symbolic", "kWh".to_string())));
                    }
                    "gas" => stats.extend(s["stat_energy_from"].as_str().map(|f| (f.to_string(), t("Gas").to_string(), "mdi-fire-symbolic", String::new()))),
                    "water" => stats.extend(s["stat_energy_from"].as_str().map(|f| (f.to_string(), t("Water").to_string(), "mdi-water-symbolic", String::new()))),
                    _ => {}
                }
            }
            let devices: Vec<(String, String)> = prefs["device_consumption"].as_array().into_iter().flatten().filter_map(|d| {
                let id = d["stat_consumption"].as_str()?.to_string();
                let name = d["name"].as_str().map(str::to_owned).unwrap_or_else(|| c.name(&id));
                Some((id, name))
            }).collect();
            if stats.is_empty() && devices.is_empty() {
                body.append(&widgets::status_page("mdi-lightning-bolt-symbolic", t("Energy isn't set up"), Some(t("Set up your energy sources in Home Assistant to see them here."))));
                return;
            }
            body.append(&gtk::Label::builder().label(t("Today")).xalign(0.0).css_classes(["ha-section-heading"]).build());
            let grid = gtk::Grid::builder().column_homogeneous(true).column_spacing(8).row_spacing(8).build();
            body.append(&grid);
            let mut i = 0;
            for (id, label, icon, unit) in stats {
                let v = today_change(&c, &id).await;
                let unit = if unit.is_empty() { c.entity(&id).and_then(|e| e.attr_str("unit_of_measurement").map(str::to_owned)).unwrap_or_default() } else { unit };
                grid.attach(&energy_tile(icon, &label, &v.map(|v| format!("{} {unit}", crate::fmt::number(v, 1))).unwrap_or_else(|| "–".into())), i % 2, i / 2, 1, 1);
                i += 1;
            }
            if !devices.is_empty() {
                body.append(&gtk::Label::builder().label(t("Devices")).xalign(0.0).css_classes(["ha-section-heading"]).build());
                let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
                card.add_css_class("ha-card");
                for (id, name) in devices {
                    let v = today_change(&c, &id).await;
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    row.add_css_class("ha-row");
                    row.append(&gtk::Label::builder().label(&name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
                    row.append(&gtk::Label::builder().label(v.map(|v| format!("{} kWh", crate::fmt::number(v, 2))).unwrap_or_else(|| "–".into())).css_classes(["ha-row-state"]).build());
                    card.append(&row);
                }
                body.append(&card);
            }
        });
    });
    widgets::scroll(&col).upcast()
}

fn energy_tile(icon: &str, label: &str, value: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    b.add_css_class("ha-card");
    b.add_css_class("ha-tile");
    b.append(&gtk::Image::builder().icon_name(icon).pixel_size(24).css_classes(["ha-tile-icon", "hc-amber"]).valign(gtk::Align::Center).build());
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_valign(gtk::Align::Center);
    text.append(&gtk::Label::builder().label(label).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-name"]).build());
    text.append(&gtk::Label::builder().label(value).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tile-state"]).build());
    b.append(&text);
    b
}

/// How much a statistic grew today (recorder/statistic_during_period).
async fn today_change(c: &Rc<live::Conn>, id: &str) -> Option<f64> {
    let r = c.call(json!({"type": "recorder/statistic_during_period", "statistic_id": id, "fixed_period": {"calendar": {"period": "day"}}, "types": ["change"]})).await.ok()?;
    r["change"].as_f64()
}

// ---------------------------------------------------------------- media

/// Media: Home Assistant's media sources, browsed folder by folder, played on the player you pick.
pub fn media(win: &Window, actions: &gtk::Box) -> gtk::Widget {
    let _ = actions;
    let col = widgets::column();
    col.set_margin_top(8);
    let player: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let picker_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&picker_slot);
    let path_label = gtk::Label::builder().xalign(0.0).css_classes(["ha-section-heading"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
    col.append(&path_label);
    let grid = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(2).max_children_per_line(6).column_spacing(8).row_spacing(8).build();
    grid.set_margin_start(8);
    grid.set_margin_end(8);
    col.append(&grid);
    let trail: Rc<RefCell<Vec<(Option<String>, String)>>> = Rc::new(RefCell::new(vec![]));
    let browse: Rc<RefCell<Option<Rc<dyn Fn(Option<String>, String, bool)>>>> = Rc::new(RefCell::new(None));
    let f: Rc<dyn Fn(Option<String>, String, bool)> = {
        let (grid, path_label, trail, browse, player, win) = (grid.clone(), path_label.clone(), trail.clone(), Rc::downgrade(&browse), player.clone(), win.clone());
        Rc::new(move |id: Option<String>, title: String, back: bool| {
            let Some(c) = live::active() else { return };
            if !back {
                trail.borrow_mut().push((id.clone(), title.clone()));
            }
            path_label.set_label(&trail.borrow().iter().map(|(_, t)| t.clone()).collect::<Vec<_>>().join(" › "));
            while let Some(ch) = grid.first_child() {
                grid.remove(&ch);
            }
            let mut msg = json!({"type": "media_source/browse_media"});
            if let Some(i) = &id {
                msg["media_content_id"] = json!(i);
            }
            let (grid, browse, player, win, trail) = (grid.clone(), browse.clone(), player.clone(), win.clone(), trail.clone());
            rt::spawn_local(async move {
                let r = c.call(msg).await;
                let items = match r {
                    Ok(v) => v["children"].as_array().cloned().unwrap_or_default(),
                    Err(e) => {
                        grid.insert(&widgets::label(&e.message(), &["dim-label"]), -1);
                        return;
                    }
                };
                if trail.borrow().len() > 1 {
                    let up = media_item("mdi-arrow-left-symbolic", t("Back"), None);
                    let (browse, trail) = (browse.clone(), trail.clone());
                    up.connect_clicked(move |_| {
                        let prev = {
                            let mut tr = trail.borrow_mut();
                            tr.pop();
                            tr.last().cloned()
                        };
                        if let (Some(b), Some((id, title))) = (browse.upgrade().and_then(|b| b.borrow().clone()), prev) {
                            b(id, title, true);
                        }
                    });
                    grid.insert(&up, -1);
                }
                if items.is_empty() {
                    grid.insert(&widgets::label(t("Nothing here"), &["dim-label"]), -1);
                }
                for it in items {
                    let title = it["title"].as_str().unwrap_or("").to_string();
                    let expandable = it["can_expand"].as_bool().unwrap_or(false);
                    let icon = if expandable { "mdi-folder-symbolic" } else { "mdi-play-symbolic" };
                    let b = media_item(icon, &title, it["thumbnail"].as_str());
                    let content = it["media_content_id"].as_str().unwrap_or("").to_string();
                    let kind = it["media_content_type"].as_str().unwrap_or("").to_string();
                    let (browse, player, win) = (browse.clone(), player.clone(), win.clone());
                    b.connect_clicked(move |_| {
                        if expandable {
                            if let Some(b) = browse.upgrade().and_then(|b| b.borrow().clone()) {
                                b(Some(content.clone()), title.clone(), false);
                            }
                        } else {
                            match player.borrow().clone() {
                                Some(p) => {
                                    if let Some(e) = live::active().and_then(|c| c.entity(&p)) {
                                        crate::ui::tile::act(&win, &e, "media_player", "play_media", json!({"media_content_id": content, "media_content_type": kind}));
                                        win.toast(t("Playing"));
                                    }
                                }
                                None => win.toast(t("Choose a media player first")),
                            }
                        }
                    });
                    grid.insert(&b, -1);
                }
            });
        })
    };
    browse.replace(Some(f.clone()));
    {
        let (slot, player) = (picker_slot.clone(), player.clone());
        when_loaded(&col, move || {
            widgets::clear(&slot);
            let players = of_domains(&["media_player"]);
            let c = live::active();
            let items: Vec<(String, String)> = players.iter().map(|p| (p.clone(), c.as_ref().map(|c| c.name(p)).unwrap_or_else(|| p.clone()))).collect();
            if let Some((first, _)) = items.first() {
                player.replace(Some(first.clone()));
                let p2 = player.clone();
                slot.append(&chips(&items, first, move |k| {
                    p2.replace(Some(k));
                }));
            }
        });
    }
    let loaded = Rc::new(Cell::new(false));
    grid.connect_map(move |_| {
        if !loaded.replace(true) {
            f(None, t("Media").to_string(), false);
        }
    });
    widgets::scroll(&col).upcast()
}

fn media_item(icon: &str, title: &str, thumb: Option<&str>) -> gtk::Button {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).height_request(96).can_target(false).build();
    pic.set_overflow(gtk::Overflow::Hidden);
    // The icon under the thumbnail: it shows until (unless) the picture comes.
    let holder = gtk::Overlay::new();
    let img = gtk::Image::builder().icon_name(icon).pixel_size(40).halign(gtk::Align::Center).valign(gtk::Align::Center).height_request(96).css_classes(["ha-media-thumb"]).build();
    holder.set_child(Some(&img));
    holder.add_overlay(&pic);
    b.append(&holder);
    if let Some(u) = thumb.filter(|u| !u.is_empty()) {
        cards::load_image(&pic, u);
    }
    b.append(&gtk::Label::builder().label(title).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(14).css_classes(["tile-name"]).build());
    gtk::Button::builder().child(&b).css_classes(["ha-card", "ha-media-item"]).build()
}

// ---------------------------------------------------------------- to-do lists and calendar

/// To-do lists: one list at a time (chips to switch), with check, add and remove.
pub fn todo(win: &Window, actions: &gtk::Box) -> gtk::Widget {
    let _ = actions;
    let col = widgets::column();
    col.set_margin_top(8);
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.append(&slot);
    let w = win.clone();
    let s2 = slot.clone();
    when_loaded(&col, move || {
        widgets::clear(&s2);
        let lists = of_domains(&["todo"]);
        let Some(first) = lists.first().cloned() else {
            s2.append(&widgets::status_page("mdi-clipboard-list-symbolic", t("No to-do lists"), Some(t("Add a to-do list in Home Assistant."))));
            return;
        };
        let c = live::active();
        let items: Vec<(String, String)> = lists.iter().map(|l| (l.clone(), c.as_ref().map(|c| c.name(l)).unwrap_or_else(|| l.clone()))).collect();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let show = {
            let (body, ctx) = (body.clone(), ctx(&w));
            move |id: String| {
                widgets::clear(&body);
                body.append(&cards::card(&ctx, &json!({"type": "todo-list", "entity": id})));
            }
        };
        if items.len() > 1 {
            let show = show.clone();
            s2.append(&chips(&items, &first, move |k| show(k)));
        }
        s2.append(&body);
        show(first);
    });
    widgets::scroll(&col).upcast()
}

/// Calendar: the coming events of the calendars you pick.
pub fn calendar(win: &Window, actions: &gtk::Box) -> gtk::Widget {
    let _ = actions;
    let col = widgets::column();
    col.set_margin_top(8);
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.append(&slot);
    let w = win.clone();
    let s2 = slot.clone();
    when_loaded(&col, move || {
        widgets::clear(&s2);
        let cals = of_domains(&["calendar"]);
        if cals.is_empty() {
            s2.append(&widgets::status_page("mdi-calendar-symbolic", t("No calendars"), Some(t("Add a calendar in Home Assistant."))));
            return;
        }
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.set_margin_start(8);
        body.set_margin_end(8);
        body.append(&cards::card(&ctx(&w), &json!({"type": "calendar", "entities": cals})));
        s2.append(&body);
    });
    widgets::scroll(&col).upcast()
}
