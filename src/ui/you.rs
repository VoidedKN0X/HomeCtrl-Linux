// SPDX-License-Identifier: GPL-3.0-only
//! You: who you are signed in as, the server in use and how it's reached, your servers (switch,
//! add, set up), the way to Settings, and the About section every Ctrl app ends with.

use std::rc::Rc;

use adw::prelude::*;

use crate::data::servers;
use crate::i18n::{f, t};
use crate::ui::widgets;
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/HomeCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/HomeCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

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
    let who = gtk::Label::builder().css_classes(["title-row"]).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    let srv = gtk::Label::builder().css_classes(["meta"]).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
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
            who.set_label(&s.as_ref().map(|s| if s.user_name.is_empty() { s.title() } else { s.user_name.clone() }).unwrap_or_default());
            let mut parts = vec![];
            if let Some(s) = &s {
                parts.push(s.title());
                if !s.ha_version.is_empty() {
                    parts.push(format!("Home Assistant {}", s.ha_version));
                }
            }
            srv.set_label(&parts.join(" · "));
            widgets::clear(&state_slot);
            let signed_in = s.as_ref().is_some_and(|s| s.signed_in());
            let (txt, kind) = match crate::ui::shell::status() {
                _ if !signed_in => (t("Signed out"), "error"),
                Some((_, _, _, true)) => (t("Signed out"), "error"),
                Some((_, _, true, _)) => (t("Offline"), "warning"),
                Some((true, local, _, _)) => (if local { t("Connected at home") } else { t("Connected remotely") }, "on"),
                _ => (t("Connecting"), ""),
            };
            state_slot.append(&widgets::status(txt, kind));
        }
    };
    fill();
    servers::watch(&card, fill.clone());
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
    let again = widgets::gently(Rc::new(fill_servers));
    servers::watch(&g.root, move || again());
    // More.
    let more = widgets::Group::new(None);
    if servers::active().is_some_and(|s| s.signed_in()) {
        let w = win.clone();
        more.add(&widgets::nav_row(t("Home Assistant settings"), Some(t("Devices, automations, add-ons, users and everything else")), Some("network-server-symbolic"), move || {
            w.nav().pop_to_tag("home");
            crate::ui::shell::open(crate::web::Target::Path("/config".into()));
        }));
        let w = win.clone();
        more.add(&widgets::button_row(t("Reload"), Some(t("Loads Home Assistant's page again")), Some("view-refresh-symbolic"), move || {
            w.nav().pop_to_tag("home");
            crate::ui::shell::reload();
        }));
    }
    {
        let w = win.clone();
        more.add(&widgets::nav_row(t("Settings"), Some(t("Look, app lock, privacy")), Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    }
    col.append(&more.root);
    // About.
    let g = widgets::Group::new(Some(t("About")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("homectrl-bug-symbolic"), move || open_uri(&w, ISSUES_URL)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Source code"), Some("github.com/VoidedKN0X/HomeCtrl-Linux"), Some("homectrl-code-symbolic"), move || open_uri(&w, REPO_URL)));
    let w = win.clone();
    let lic = widgets::button_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("homectrl-gavel-symbolic"), move || open_uri(&w, LICENCE_URL));
    lic.add_suffix(&gtk::Label::builder().label("GPL-3.0").css_classes(["meta"]).build());
    g.add(&lic);
    col.append(&g.root);
    // Support, and which version this is.
    let foot = gtk::Box::new(gtk::Orientation::Vertical, 12);
    foot.add_css_class("card-margin");
    foot.set_margin_top(18);
    let b = widgets::icon_label_button("homectrl-heart-symbolic", t("Support HomeCtrl"), &["strong"]);
    let w = win.clone();
    b.connect_clicked(move |_| open_uri(&w, SPONSOR_URL));
    foot.append(&b);
    foot.append(&gtk::Label::builder().label(t("Google-free · Telemetry-free · arm64").to_uppercase()).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["footer-badges"]).build());
    foot.append(&gtk::Label::builder().label(format!("HomeCtrl {} · VKNXWorks", env!("CARGO_PKG_VERSION"))).justify(gtk::Justification::Center).wrap(true).css_classes(["meta"]).build());
    col.append(&foot);
    let (page, _) = widgets::page(t("You"), None, &widgets::scroll(&col));
    win.push(&page);
}

fn open_uri(win: &Window, uri: &str) {
    crate::ui::lock::expect_return();
    gtk::UriLauncher::new(uri).launch(Some(win.widget()), gtk::gio::Cancellable::NONE, |_| {});
}
