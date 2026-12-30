// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (the drawer's pages, pushed screens on top), toasts, and the
//! app lock watching when you leave and come back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::servers;
use crate::i18n::t;

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("HomeCtrl").icon_name(crate::APP_ICON).default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        crate::ui::touchtext::install(&win);
        crate::ui::cover::install(&win, &toasts);
        crate::ui::widgets::watch_press(&win);
        // For screenshots on a PC: HOMECTRL_SIZE=360x780.
        if let Some((w, h)) = crate::hook!("HOMECTRL_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
            win.set_default_size(w, h);
        }
        // With something running in the background, closing the window keeps HomeCtrl running.
        win.connect_close_request(|w| {
            crate::ui::shell::set_away(true);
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
        // Out of sight (another app in front, the screen off, the window closed to the background):
        // Home Assistant's page goes quiet; back in sight it picks up where it was.
        win.connect_suspended_notify(|w| crate::ui::shell::set_away(w.is_suspended() || !w.is_visible() || crate::ui::cover::shown(w)));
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
        let this = Self(Rc::new(Inner { win, nav, toasts }));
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
        // A long message goes on a second line instead of being cut off.
        // (Fewer characters a line when the text is large: the message is made as high as it needs at the width it would like
        // to have, so it must never like to be wider than what is left beside its close button.)
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        if t.chars().count() as i32 > chars {
            // (No hyphen where an address goes on on the next line: it would look like a part of it.)
            let plain = gtk::pango::AttrList::new();
            plain.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
            toast.set_custom_title(Some(&gtk::Label::builder().label(t).attributes(&plain).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).xalign(0.0).css_classes(["heading"]).build()));
            toast.set_timeout(6);
        }
        self.0.toasts.add_toast(toast);
    }
    /// Shows the active server's pages while the window is on screen and unlocked.
    pub fn use_active(&self) {
        let locked = crate::data::lock::enabled() && !crate::data::lock::is_open();
        if !self.0.win.is_visible() {
            crate::ui::shell::set_away(true);
            return;
        }
        if locked {
            return;
        }
        crate::ui::shell::set_away(self.0.win.is_suspended() || crate::ui::cover::shown(&self.0.win));
        crate::ui::shell::use_active();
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
        tell_unreadable(self.widget());
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.widget().is_visible() && !(crate::data::lock::enabled() && !crate::data::lock::is_open());
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        crate::saved::later();
        // Testing hooks (test instances only): HOMECTRL_PAGE=you|settings|entity/light.x|… opens screens
        // at start; test builds also know HOMECTRL_TEST_SOAK and HOMECTRL_TEST_FONT (soak.rs).
        if let Ok(p) = crate::hook!("HOMECTRL_PAGE") {
            let w = self.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                for one in p.split(',') {
                    crate::ui::open_target(&w, one);
                }
            });
        }
        #[cfg(feature = "testhooks")]
        {
            let step = |name: &'static str, target: &'static str| -> crate::ui::soak::Step {
                let w = self.clone();
                (name, Rc::new(move || crate::ui::open_target(&w, target)))
            };
            crate::ui::soak::start(self.widget(), "HOMECTRL_TEST_SOAK", "HOMECTRL_TEST_FONT", vec![step("you", "you"), step("settings", "settings"), {
                // (The active server's own page: "server" alone opens the You page.)
                let w = self.clone();
                ("server", Rc::new(move || crate::ui::open_target(&w, &servers::active().map_or("server".to_string(), |s| format!("server/{}", s.id)))))
            }, step("add-server", "add-server")]);
        }
    }

    /// Whether there is a server at all: the welcome screen or Home Assistant's pages.
    fn root_key() -> bool {
        servers::active().is_some()
    }

    fn show_root(&self) {
        match servers::active() {
            Some(_) => self.0.nav.replace(&[crate::ui::shell::page(self)]),
            _ => {
                self.0.nav.replace(&[crate::ui::signin::welcome(self)]);
            }
        }
        self.use_active();
    }

}

/// Says once what of the app's own files couldn't be read.
pub fn tell_unreadable(win: &impl IsA<gtk::Widget>) {
    // Behind the app lock the note stays where it is: unlocking calls this again.
    if win.as_ref().downcast_ref::<adw::ApplicationWindow>().is_some_and(crate::ui::cover::shown) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::servers::path(), t("Servers: some may be missing. Add them again.")),
        (crate::data::prefs::path(), t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::lock::lost_file(), t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again, and sign in again where the app asks for it.")),
    ]);
}
