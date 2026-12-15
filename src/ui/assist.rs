// SPDX-License-Identifier: GPL-3.0-only
//! Assist: talk to Home Assistant in sentences (its conversation API), with the agent of your
//! choice. The conversation continues until you start a new one.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::json;

use crate::data::prefs;
use crate::i18n::t;
use crate::live;
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

fn bubble(text: &str, me: bool) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let l = gtk::Label::builder().label(text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).selectable(!me).max_width_chars(34).css_classes(["bubble", if me { "me" } else { "ha" }]).build();
    l.set_halign(if me { gtk::Align::End } else { gtk::Align::Start });
    l.set_hexpand(true);
    row.append(&l);
    row.set_margin_start(16);
    row.set_margin_end(16);
    row
}

pub fn tab(win: &Window, header: &gtk::Box) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
    list.set_margin_bottom(16);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let agent_label = gtk::Label::builder().css_classes(["page-subtitle"]).xalign(0.0).build();
    col.append(&agent_label);
    col.append(&list);
    let sc = widgets::scroll(&col);
    root.append(&sc);
    let conv: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let agents: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(vec![]));
    let show_agent = {
        let (agent_label, agents) = (agent_label.clone(), agents.clone());
        move || {
            let id = prefs::load().assist_agent;
            let name = agents.borrow().iter().find(|(a, _)| *a == id).map(|(_, n)| n.clone()).unwrap_or_else(|| t("Home Assistant").to_string());
            agent_label.set_label(&name);
        }
    };
    show_agent();
    // Suggestions while the conversation is empty.
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 10);
    empty.set_margin_start(16);
    empty.set_margin_end(16);
    empty.set_margin_top(12);
    empty.append(&widgets::label(t("Ask Home Assistant to do something, or ask how things are. Try:"), &["dim-label"]));
    list.append(&empty);
    let entry = gtk::Entry::builder().placeholder_text(t("Ask Home Assistant")).hexpand(true).build();
    let send = gtk::Button::builder().icon_name("mail-send-symbolic").tooltip_text(t("Send")).valign(gtk::Align::Center).build();
    let composer = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    composer.add_css_class("composer");
    composer.append(&entry);
    composer.append(&send);
    root.append(&composer);
    let ask: Rc<dyn Fn(String)> = {
        let (list, sc, conv, win, empty, entry) = (list.clone(), sc.clone(), conv.clone(), win.clone(), empty.clone(), entry.clone());
        Rc::new(move |text: String| {
            let text = text.trim().to_string();
            if text.is_empty() {
                return;
            }
            empty.set_visible(false);
            list.append(&bubble(&text, true));
            let thinking = bubble("…", false);
            list.append(&thinking);
            entry.set_text("");
            let scroll_down = {
                let sc = sc.clone();
                move || {
                    let sc = sc.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
                        let a = sc.vadjustment();
                        a.set_value(a.upper());
                    });
                }
            };
            scroll_down();
            let Some(c) = live::active() else { return };
            let session = c.session();
            let (list, conv, win) = (list.clone(), conv.clone(), win.clone());
            let cid = conv.borrow().clone();
            let agent = Some(prefs::load().assist_agent);
            rt::spawn_local(async move {
                let lang = crate::i18n::language().to_string();
                let r = rt::run(async move { crate::api::ha::converse(&session, &text, cid, agent, &lang).await }).await;
                list.remove(&thinking);
                match r {
                    Ok((speech, id)) => {
                        conv.replace(id);
                        list.append(&bubble(if speech.is_empty() { t("Done") } else { &speech }, false));
                    }
                    Err(e) => {
                        list.append(&bubble(&e.message(), false));
                        win.toast(&e.message());
                    }
                }
                scroll_down();
            });
        })
    };
    let chips = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(2).column_spacing(8).row_spacing(8).build();
    for s in [t("Turn on the lights in the living room"), t("What is the temperature inside?"), t("Which lights are on?"), t("Lock the front door")] {
        let b = gtk::Button::builder().label(s).css_classes(["chip"]).build();
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_wrap(true);
        }
        let ask = ask.clone();
        b.connect_clicked(move |_| ask(s.to_string()));
        chips.append(&b);
    }
    empty.append(&chips);
    {
        let (ask, e2) = (ask.clone(), entry.clone());
        entry.connect_activate(move |_| ask(e2.text().to_string()));
    }
    {
        let (ask, e2) = (ask.clone(), entry.clone());
        send.connect_clicked(move |_| ask(e2.text().to_string()));
    }
    // New conversation and agent choice.
    let new_b = crate::ui::home::bar_button("mdi-plus-symbolic", t("New conversation"));
    {
        let (list, empty, conv) = (list.clone(), empty.clone(), conv.clone());
        new_b.connect_clicked(move |_| {
            conv.replace(None);
            let mut c = list.first_child();
            while let Some(w) = c {
                c = w.next_sibling();
                if w != empty {
                    list.remove(&w);
                }
            }
            empty.set_visible(true);
        });
    }
    let agent_b = crate::ui::home::bar_button("mdi-dots-vertical-symbolic", t("Assistant"));
    {
        let (w, agents, show_agent, conv) = (win.clone(), agents.clone(), show_agent.clone(), conv.clone());
        agent_b.connect_clicked(move |_| {
            let (w, agents, show_agent, conv) = (w.clone(), agents.clone(), show_agent.clone(), conv.clone());
            rt::spawn_local(async move {
                let Some(c) = live::active() else { return };
                let mut opts = vec![(String::new(), t("Home Assistant").to_string())];
                if let Ok(v) = c.call(json!({"type": "conversation/agent/list"})).await {
                    for a in v["agents"].as_array().into_iter().flatten() {
                        let id = a["id"].as_str().unwrap_or("").to_string();
                        if id.is_empty() || id == "conversation.home_assistant" || id == "homeassistant" {
                            continue;
                        }
                        opts.push((id, a["name"].as_str().unwrap_or("").to_string()));
                    }
                }
                agents.replace(opts.clone());
                let cur = prefs::load().assist_agent;
                widgets::choose(&w, t("Assistant"), None, opts, Some(cur), move |v| {
                    prefs::update(|p| p.assist_agent = v.clone());
                    conv.replace(None);
                    show_agent();
                });
            });
        });
    }
    header.append(&new_b);
    header.append(&agent_b);
    // The page keeps `ask`; the static only a weak reference (a closed page goes with everything on it).
    ASK.with(|a| a.replace(Some(crate::ui::release::tie(&root, ask))));
    root.upcast()
}

thread_local! {
    static ASK: RefCell<Option<std::rc::Weak<dyn Fn(String)>>> = const { RefCell::new(None) };
}

/// Asks `text` straight away (testing hook "assist/<text>").
pub fn ask(text: &str) {
    if let Some(a) = ASK.with(|a| a.borrow().as_ref().and_then(|w| w.upgrade())) {
        a(text.to_string());
    }
}
