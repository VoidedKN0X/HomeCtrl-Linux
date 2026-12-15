// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (the drawer's pages, pushed screens on top), toasts, and the
//! app lock watching when you leave and come back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::servers;

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    /// The server the window is connected to ("ui" user of its connection).
    using: RefCell<Option<String>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("HomeCtrl").icon_name(crate::APP_ICON).default_width(400).default_height(800).width_request(360).height_request(294).content(&toasts).build();
        // For screenshots on a PC: HOMECTRL_SIZE=360x780.
        if let Some((w, h)) = crate::hook!("HOMECTRL_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
            win.set_default_size(w, h);
        }
        // With something running in the background, closing the window keeps HomeCtrl running.
        win.connect_close_request(|w| {
            if let Some(me) = Window::current() {
                me.use_server(None);
            }
            if crate::notify::keeps_running() {
                w.set_visible(false);
                crate::ui::lock::on_background();
                gtk::glib::Propagation::Stop
            } else {
                gtk::glib::Propagation::Proceed
            }
        });
        win.connect_visible_notify(|w| {
            if w.is_visible()
                && let Some(me) = Window::current() {
                    me.use_active();
                }
        });
        win.connect_is_active_notify(|w| {
            crate::debug(if w.is_active() { "window: focused" } else { "window: not focused" });
            if w.is_active() {
                crate::ui::lock::on_foreground();
            } else {
                crate::ui::lock::on_background();
            }
        });
        // Closed screens are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        // Test builds: HOMECTRL_TEST_CLOSE=<secs> closes the window after that long (idle measurements).
        #[cfg(feature = "testhooks")]
        if let Some(secs) = std::env::var("HOMECTRL_TEST_CLOSE").ok().and_then(|v| v.parse::<u32>().ok()) {
            let w = win.downgrade();
            gtk::glib::timeout_add_seconds_local_once(secs, move || {
                if let Some(w) = w.upgrade() {
                    gtk::prelude::GtkWindowExt::close(&w);
                }
            });
        }
        let this = Self(Rc::new(Inner { win, nav, toasts, using: RefCell::new(None) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    pub fn toast(&self, t: &str) {
        let toast = adw::Toast::new(&gtk::glib::markup_escape_text(t));
        toast.set_timeout(4);
        self.0.toasts.add_toast(toast);
    }
    /// Shows a page of the drawer ("home", "logbook", "history", …) or "entities" (search) or
    /// "assist", closing pushed screens.
    pub fn select_tab(&self, name: &str) {
        self.0.nav.pop_to_tag("home");
        crate::ui::home::select(name);
    }

    /// Connects (as the window) to server `id`, letting go of the one before.
    fn use_server(&self, id: Option<String>) {
        let before = self.0.using.replace(id.clone());
        if before == id {
            return;
        }
        if let Some(b) = before {
            crate::live::release(&b, "ui");
        }
        if let Some(i) = id {
            crate::live::acquire(&i, "ui");
        }
    }

    /// Connects to the active server while the window is on screen and unlocked.
    pub fn use_active(&self) {
        let locked = crate::data::lock::enabled() && !crate::data::lock::is_open();
        if !self.0.win.is_visible() || locked {
            self.use_server(None);
            return;
        }
        self.use_server(servers::active().filter(|s| s.signed_in()).map(|s| s.id));
    }

    /// Builds the main screen (sign-in when no server is saved), and the lock screen over it when
    /// the app lock is on.
    pub fn start(&self) {
        self.show_root();
        let w = self.clone();
        let had = RefCell::new(Self::root_key());
        servers::watch(&self.0.nav, move || {
            let now = Self::root_key();
            if now != *had.borrow() {
                had.replace(now);
                w.show_root();
            }
            w.use_active();
        });
        if crate::data::lock::enabled() && !crate::data::lock::is_open() {
            crate::ui::lock::lock_screen(self);
        }
    }

    /// Which server is shown and whether it's signed in: a change rebuilds the tabs.
    fn root_key() -> (Option<String>, bool) {
        let a = servers::active();
        (a.as_ref().map(|s| s.id.clone()), a.is_some_and(|s| s.signed_in()))
    }

    fn show_root(&self) {
        let locked = self.0.nav.find_page("lock");
        match servers::active() {
            Some(s) if s.signed_in() => self.0.nav.replace(&[crate::ui::home::page(self)]),
            _ => {
                self.0.nav.replace(&[crate::ui::signin::welcome(self)]);
            }
        }
        if locked.is_some() {
            crate::ui::lock::relock(self);
        }
        self.use_active();
    }

}
