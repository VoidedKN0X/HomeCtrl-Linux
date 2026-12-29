// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl building blocks every screen uses (CtrlComponents.kt, SettingsKit.kt): top bars,
//! groups of rows with an icon tile, switches, choices, confirmations, empty and error states.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::ui::window::Window;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    for c in classes {
        l.add_css_class(c);
    }
    l
}

thread_local! {
    static WAITING: std::cell::RefCell<Vec<std::rc::Weak<dyn Fn()>>> = const { std::cell::RefCell::new(vec![]) };
    static PRESSED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static ASKS_AGAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sees when a finger or a mouse button goes down on the window and up again, and takes nothing.
pub fn watch_press(win: &impl IsA<gtk::Widget>) {
    use gtk::gdk::EventType::*;
    let c = gtk::EventControllerLegacy::new();
    c.set_propagation_phase(gtk::PropagationPhase::Capture);
    c.connect_event(|_, e| {
        match e.event_type() {
            ButtonPress | TouchBegin => PRESSED.set(Some(std::time::Instant::now())),
            ButtonRelease | TouchEnd | TouchCancel => {
                PRESSED.set(None);
                draw_waiting();
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    win.add_controller(c);
}

/// What waited for the finger, once the click itself is dealt with. That takes a moment: a switch slides over
/// first and only then says that it was tapped, and one that is gone by then says nothing. 300 ms are enough for that.
fn draw_waiting() {
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), || {
        for draw in WAITING.with(|l| l.take()) {
            if let Some(draw) = draw.upgrade() {
                after_press(&draw);
            }
        }
    });
}

/// `draw` as [after_press] runs it.
pub fn gently(draw: Rc<dyn Fn()>) -> Rc<dyn Fn()> {
    Rc::new(move || after_press(&draw))
}

/// A finger is on the window. (One that never went up, as far as the window saw, counts for 15 s.)
fn pressed() -> bool {
    PRESSED.get().is_some_and(|t| t.elapsed().as_secs() < 15)
}

/// Runs `draw`, which makes a page's cards anew: now, or as soon as no finger is down. (The button under the finger would go
/// with its card, and that tap did nothing.)
fn after_press(draw: &Rc<dyn Fn()>) {
    if !pressed() {
        return draw();
    }
    // (Its end missed, and nothing else to ask again: once more when the 15 s are over.)
    if !ASKS_AGAIN.replace(true) {
        glib::timeout_add_local_once(std::time::Duration::from_secs(15), || {
            ASKS_AGAIN.set(false);
            draw_waiting();
        });
    }
    let draw = Rc::downgrade(draw);
    WAITING.with(|l| {
        let mut l = l.borrow_mut();
        if !l.iter().any(|d| d.ptr_eq(&draw)) {
            l.push(draw);
        }
    });
}

/// Mono, upper-case section label (CtrlSectionLabel). A long one goes on in the next line (German, French in large text).
pub fn section(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text.to_uppercase()).xalign(0.0).css_classes(["ctrl-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build()
}

/// "HomeCtrl" in the muted title style, top left on main screens (CtrlWordmark).
pub fn wordmark() -> gtk::Label {
    gtk::Label::builder().label("HomeCtrl").css_classes(["ctrl-wordmark"]).build()
}

/// A plain header with no title and no window buttons.
fn bare_header() -> adw::HeaderBar {
    let h = adw::HeaderBar::new();
    h.set_show_start_title_buttons(false);
    h.set_show_end_title_buttons(false);
    h.set_show_back_button(false);
    h.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    h
}

/// A round icon button for a page's top bar, named for screen readers.
pub fn bar_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["ha-bar-button"]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    b
}

/// Only the back arrow, for a page that shows its title itself.
pub fn back_only() -> adw::HeaderBar {
    let h = bare_header();
    h.add_css_class("ha-toolbar");
    let back = bar_button("go-previous-symbolic", t("Back"));
    back.set_action_name(Some("navigation.pop"));
    h.pack_start(&back);
    h
}

/// A pushed screen with Home Assistant's top bar: the back arrow, the title (and a line above it
/// for the subtitle, like its breadcrumbs), `content` below. Returns the page and its header (for
/// actions).
pub fn page(title: &str, subtitle: Option<&str>, content: &impl IsA<gtk::Widget>) -> (adw::NavigationPage, adw::HeaderBar) {
    let header = bare_header();
    header.add_css_class("ha-toolbar");
    let back = bar_button("go-previous-symbolic", t("Back"));
    let tbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tbox.set_valign(gtk::Align::Center);
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        tbox.append(&gtk::Label::builder().label(s).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-breadcrumb"]).build());
    }
    let tl = gtk::Label::builder().label(title).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ha-main-title"]).build();
    tbox.append(&tl);
    header.pack_start(&back);
    header.pack_start(&tbox);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    let page = adw::NavigationPage::builder().title(if title.is_empty() { "HomeCtrl" } else { title }).child(&tv).build();
    let p = page.clone();
    back.connect_clicked(move |_| {
        if let Some(nav) = p.parent().and_then(|w| w.downcast::<adw::NavigationView>().ok()) {
            nav.pop();
        } else if let Some(w) = Window::current() {
            w.pop();
        }
    });
    (page, header)
}

/// A vertical box in a scrolled, width-clamped column (the usual screen body).
pub fn scroll(body: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(720).tightening_threshold(560).child(body).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build()
}

pub fn column() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_margin_bottom(28);
    b
}

/// The big title at the top of a tab (CtrlType.PageTitle).
pub fn page_title(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).css_classes(["page-title"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

// ---------------------------------------------------------------- groups and rows

/// A card of related rows with a mono label above it and an optional note below (Group).
#[derive(Clone)]
pub struct Group {
    pub root: gtk::Box,
    pub list: gtk::ListBox,
    footer: gtk::Label,
}

impl Group {
    pub fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let title_l = section(title.unwrap_or(""));
        title_l.add_css_class("group-title");
        title_l.set_visible(title.is_some());
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
        let footer = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["group-footer"]).visible(false).build();
        root.append(&title_l);
        root.append(&list);
        root.append(&footer);
        root.set_margin_top(if title.is_some() { 0 } else { 14 });
        Self { root, list, footer }
    }
    pub fn with_footer(self, text: &str) -> Self {
        self.set_footer(Some(text));
        self
    }
    pub fn set_footer(&self, text: Option<&str>) {
        self.footer.set_label(text.unwrap_or(""));
        self.footer.set_visible(text.is_some_and(|t| !t.is_empty()));
    }
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        self.list.append(w);
    }
    pub fn clear(&self) {
        let_go(&self.list);
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
    }
    pub fn set_visible(&self, v: bool) {
        self.root.set_visible(v);
    }
}

/// The 36dp rounded tile with an icon at the start of a row.
pub fn icon_tile(icon: &str, extra: Option<&str>) -> gtk::Image {
    let img = gtk::Image::builder().icon_name(icon).pixel_size(18).css_classes(["row-icon"]).valign(gtk::Align::Center).build();
    if let Some(c) = extra {
        img.add_css_class(c);
    }
    img
}

fn esc(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

/// A row with a title, optional subtitle and icon. Not tappable.
pub fn row(title: &str, subtitle: Option<&str>, icon: Option<&str>) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(esc(title)).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&esc(s));
    }
    r.set_subtitle_lines(0);
    if let Some(i) = icon {
        r.add_prefix(&icon_tile(i, None));
    }
    r
}

/// A tappable row with a chevron.
pub fn nav_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.add_suffix(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["dim-label"]).build());
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A tappable row without a chevron.
pub fn button_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A row with a value on the right (details tables).
pub fn value_row(title: &str, value: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(esc(title)).build();
    let v = gtk::Label::builder().label(value).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(1.0).selectable(true).css_classes(["dim-label"]).build();
    v.set_max_width_chars(24);
    v.set_width_chars(value.chars().count().min(12) as i32 + 1);
    r.add_suffix(&v);
    r
}

/// A row with the Ctrl switch; the whole row toggles.
pub fn switch_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(esc(title)).active(active).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&esc(s));
    }
    r.set_subtitle_lines(0);
    if let Some(i) = icon {
        r.add_prefix(&icon_tile(i, None));
    }
    r.connect_active_notify(move |r| {
        crate::app::haptic(if r.is_active() { crate::haptic::ON } else { crate::haptic::OFF });
        on(r.is_active())
    });
    r
}

/// A row showing the current choice; tapping it opens [choose] (GroupChoice).
pub fn choice_row<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon: Option<&str>, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, l)| l.clone()).unwrap_or_default();
    let r = row(title, None, icon);
    let value = gtk::Label::builder().label(&current).css_classes(["meta"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).justify(gtk::Justification::Right).xalign(1.0).build();
    // Large text: the value goes under the title. Beside it, it left the title too little room.
    let under = gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()) > 126_812; // (98304 * 1.29, as in the other Ctrl apps)
    if under {
        r.set_subtitle(&esc(&current));
    } else {
        r.add_suffix(&value);
    }
    r.add_suffix(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["dim-label"]).build());
    r.set_activatable(true);
    let state = Rc::new(RefCell::new(selected));
    let on = Rc::new(on);
    let (w, t2) = (win.clone(), title.to_string());
    r.connect_activated(move |r| {
        let r = r.clone();
        let (value, state, on, options) = (value.clone(), state.clone(), on.clone(), options.clone());
        let sel = state.borrow().clone();
        choose(&w, &t2, None, options.clone(), Some(sel), move |v| {
            let l = options.iter().find(|(x, _)| *x == v).map(|(_, l)| l.clone()).unwrap_or_default();
            value.set_label(&l);
            if under {
                r.set_subtitle(&esc(&l));
            }
            state.replace(v.clone());
            on(v);
        });
    });
    r
}

pub fn entry_row(title: &str, text: &str) -> adw::EntryRow {
    adw::EntryRow::builder().title(title).text(text).build()
}

// ---------------------------------------------------------------- buttons

/// A long text (German, large text) takes a second line instead of widening the window.
fn wrapping(b: gtk::Button) -> gtk::Button {
    if let Some(l) = b.child().and_downcast::<gtk::Label>() {
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
    }
    b
}

/// The main call to action: the strong pill (CtrlButton).
pub fn strong_button(text: &str) -> gtk::Button {
    wrapping(gtk::Button::builder().label(text).css_classes(["strong"]).build())
}

/// The secondary pill with a border (CtrlSecondaryButton).
pub fn secondary_button(text: &str) -> gtk::Button {
    wrapping(gtk::Button::builder().label(text).css_classes(["secondary"]).build())
}

pub fn icon_label_button(icon: &str, text: &str, classes: &[&str]) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_child(Some(&adw::ButtonContent::builder().icon_name(icon).label(text).build()));
    // (With large text the words take more lines; they ended in "…".)
    crate::ui::fit::button(&b);
    for c in classes {
        b.add_css_class(c);
    }
    b
}

// ---------------------------------------------------------------- dialogs

/// A sheet listing `options`; the chosen one goes to `on` (ChoiceSheet).
pub fn choose<T: Clone + PartialEq + 'static>(win: &Window, title: &str, body: Option<&str>, options: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let on = Rc::new(on);
    for (v, l) in options {
        let r = adw::ActionRow::builder().title(esc(&l)).activatable(true).build();
        if selected.as_ref() == Some(&v) {
            r.add_css_class("accent-row");
            r.add_suffix(&gtk::Box::builder().css_classes(["status-dot", "on"]).valign(gtk::Align::Center).build());
        }
        let (d, on) = (d.clone(), on.clone());
        r.connect_activated(move |_| {
            d.close();
            on(v.clone());
        });
        list.append(&r);
    }
    let body_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body_box.set_margin_start(16);
    body_box.set_margin_end(16);
    body_box.set_margin_bottom(22);
    if let Some(b) = body {
        body_box.append(&gtk::Label::builder().label(b).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["dim-label"]).build());
    }
    body_box.append(&list);
    sheet(win, &d, &body_box);
}

/// Shows `d` as a bottom sheet with a header and `body` scrolled.
pub fn sheet(win: &Window, d: &adw::Dialog, body: &impl IsA<gtk::Widget>) {
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(body).build();
    let tv = adw::ToolbarView::new();
    let h = adw::HeaderBar::new();
    tv.add_top_bar(&h);
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

/// The buttons of a question show their whole text, on two lines when it's long in large text.
fn whole_buttons(w: &gtk::Widget) {
    if let Some(l) = w.downcast_ref::<gtk::Button>().and_then(|b| b.child()).and_downcast::<gtk::Label>() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        // (The dialog counts with one line: the room for a second one is asked for when its width is known.)
        l.add_tick_callback(|l, _| {
            if l.width() == 0 {
                return glib::ControlFlow::Continue;
            }
            l.set_height_request(l.measure(gtk::Orientation::Vertical, l.width()).1);
            glib::ControlFlow::Break
        });
        return;
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        whole_buttons(&ch);
        c = ch.next_sibling();
    }
}

/// Asks before doing something. `destructive` paints the confirm button red.
pub fn confirm(win: &Window, title: &str, body: Option<&str>, confirm_label: &str, destructive: bool, on: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on();
        }
    });
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.present(Some(win.widget()));
}


/// Asks for a line of text.
pub fn ask_text(win: &Window, title: &str, body: Option<&str>, initial: &str, ok: &str, on: impl Fn(String) + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    let e = gtk::Entry::builder().text(initial).activates_default(true).build();
    d.set_extra_child(Some(&e));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", ok)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on(e.text().to_string());
        }
    });
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.present(Some(win.widget()));
}

// ---------------------------------------------------------------- states

/// A full-width message (empty lists, errors) with an icon and an optional button.
pub fn status_page(icon: &str, title: &str, body: Option<&str>) -> adw::StatusPage {
    let s = adw::StatusPage::builder().icon_name(icon).title(title).build();
    if let Some(b) = body {
        s.set_description(Some(&esc(b)));
    }
    s.set_vexpand(true);
    s
}

/// The mono status text with its dot (CtrlStatus).
pub fn status(text: &str, kind: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let l = gtk::Label::builder().label(text.to_uppercase()).css_classes(["status-text"]).build();
    // (Beside the picture on the You page; in large text it was wider than the screen.)
    crate::ui::fit::number(&l, 172);
    // (It gets smaller only after the phone was turned upright, and the window had taken the width of the whole line by then and
    // kept it. In here the line asks for no width of its own.)
    let hold = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).propagate_natural_width(true).propagate_natural_height(true).focusable(false).can_target(false).child(&l).build();
    let d = gtk::Box::builder().css_classes(["status-dot"]).valign(gtk::Align::Center).build();
    if !kind.is_empty() {
        l.add_css_class(kind);
        d.add_css_class(kind);
    }
    b.append(&hold);
    b.append(&d);
    b
}

pub fn banner(text: &str, kind: &str) -> gtk::Label {
    gtk::Label::builder().label(text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["banner", kind]).build()
}

/// Before a part of a page is emptied and filled again: takes the focus out of it. Going with its button, the focus went to
/// the first one of the page, and the page jumped up to that. With the keyboard in use the same row gets it back afterwards,
/// when it is still in the same place and in sight: nothing scrolls for it, and Enter never lands on another one.
pub fn let_go(part: &impl IsA<gtk::Widget>) {
    let part = part.as_ref();
    let Some((root, had)) = part.root().and_then(|r| r.focus().filter(|w| w.is_ancestor(part)).map(|w| (r, w))) else { return };
    let back = root.downcast_ref::<gtk::Window>().is_some_and(|w| w.gets_focus_visible()) && in_sight(&had);
    let (kind, name) = (had.type_(), focus_name(&had).filter(|_| back));
    let mut path = vec![];
    let mut w = had;
    while &w != part {
        path.push(std::iter::successors(w.prev_sibling(), |s| s.prev_sibling()).count());
        let Some(up) = w.parent() else { break };
        w = up;
    }
    root.set_focus(None::<&gtk::Widget>);
    if name.is_none() {
        return;
    }
    // A few frames later: the first one gives the new ones their places.
    let frames = std::cell::Cell::new(0);
    part.add_tick_callback(move |part, _| {
        frames.set(frames.get() + 1);
        if frames.get() < 3 {
            return gtk::glib::ControlFlow::Continue;
        }
        let there = path.iter().rev().try_fold(part.clone(), |w, n| std::iter::successors(w.first_child(), |s| s.next_sibling()).nth(*n));
        if let Some(w) = there.filter(|w| w.type_() == kind && focus_name(w) == name && in_sight(w)) {
            if part.root().is_some_and(|r| r.focus().is_none()) {
                w.grab_focus();
            }
        }
        gtk::glib::ControlFlow::Break
    });
}

/// What has the focus, by name: its row's title, and a button's own text. None without a row, and for a field.
fn focus_name(w: &gtk::Widget) -> Option<(String, String)> {
    if w.is::<gtk::Editable>() || w.is::<gtk::TextView>() || w.ancestor(gtk::Editable::static_type()).is_some() {
        return None;
    }
    let row = if w.is::<gtk::ListBoxRow>() { w.clone() } else { w.ancestor(gtk::ListBoxRow::static_type())? };
    let title = row.downcast_ref::<adw::PreferencesRow>().map(|r| r.title().to_string()).filter(|t| !t.is_empty()).or_else(|| first_text(&row))?;
    let own = w.downcast_ref::<gtk::Button>().and_then(|b| b.label()).or_else(|| w.tooltip_text()).unwrap_or_default();
    Some((title, own.to_string()))
}

/// The first text in it.
fn first_text(w: &gtk::Widget) -> Option<String> {
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        return Some(l.text().to_string()).filter(|t| !t.is_empty());
    }
    std::iter::successors(w.first_child(), |c| c.next_sibling()).find_map(|c| first_text(&c))
}

/// Whole inside the part of the page that shows.
fn in_sight(w: &gtk::Widget) -> bool {
    let Some(page) = w.ancestor(gtk::ScrolledWindow::static_type()) else { return w.is_mapped() };
    w.is_mapped() && w.compute_bounds(&page).is_some_and(|b| b.y() >= 0.0 && b.y() + b.height() <= page.height() as f32)
}

/// Removes every child of a box.
pub fn clear(b: &gtk::Box) {
    let_go(b);
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// A small spinner, centred, for loading.
pub fn loading() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_margin_top(48);
    b.set_margin_bottom(48);
    let s = adw::Spinner::new();
    s.set_size_request(32, 32);
    s.set_halign(gtk::Align::Center);
    b.append(&s);
    b
}
