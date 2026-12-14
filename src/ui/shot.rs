// SPDX-License-Identifier: GPL-3.0-only
//! Test instances only: HOMECTRL_SHOT=<prefix> renders the window to <prefix>-<n>.png (n = 0, 1,
//! … one per screen height scrolled, HOMECTRL_SHOT_PAGES of them, after HOMECTRL_SHOT_AT ms), logs
//! every widget that sticks out past the window's right edge (content wider than the screen), and
//! quits. Used to compare dashboards with Home Assistant's own rendering on a PC without a screen.

use adw::prelude::*;
use gtk::{glib, gsk};

use crate::ui::window::Window;

fn scroller(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(s) = w.downcast_ref::<gtk::ScrolledWindow>() {
        if s.vscrollbar_policy() != gtk::PolicyType::Never && s.is_mapped() && s.vadjustment().upper() > s.vadjustment().page_size() + 1.0 {
            return Some(s.clone());
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if let Some(s) = scroller(&ch) {
            return Some(s);
        }
        c = ch.next_sibling();
    }
    None
}

/// Widgets whose right edge is past the window's (content wider than the screen).
fn overflow(root: &gtk::Widget, w: &gtk::Widget, width: f32, out: &mut Vec<String>) {
    if !w.is_mapped() {
        return;
    }
    if let Some(b) = w.compute_bounds(root) {
        if b.x() + b.width() > width + 1.0 && w.overflow() != gtk::Overflow::Hidden {
            out.push(format!("{} {:?} x={:.0} w={:.0}", w.type_().name(), w.css_classes(), b.x(), b.width()));
            return;
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        overflow(root, &ch, width, out);
        c = ch.next_sibling();
    }
}

/// HOMECTRL_SHOT_SIZES=<css class or type name>,…: logs where those widgets are and how big.
fn sizes(root: &gtk::Widget, w: &gtk::Widget, want: &[String]) {
    if !w.is_mapped() {
        return;
    }
    let ty = w.type_().name().to_string();
    if want.iter().any(|k| *k == ty || w.has_css_class(k)) {
        if let Some(b) = w.compute_bounds(root) {
            eprintln!("shot: size: {ty} {:?} x={:.0} y={:.0} w={:.1} h={:.1}", w.css_classes(), b.x(), b.y(), b.width(), b.height());
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        sizes(root, &ch, want);
        c = ch.next_sibling();
    }
}

fn save(win: &gtk::Widget, path: &str) -> bool {
    let (w, h) = (win.width(), win.height());
    let p = gtk::WidgetPaintable::new(Some(win));
    let s = gtk::Snapshot::new();
    p.snapshot(&s, w as f64, h as f64);
    let Some(node) = s.to_node() else { return false };
    let r = gsk::CairoRenderer::new();
    if r.realize(None).is_err() {
        return false;
    }
    let tex = r.render_texture(&node, Some(&gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32)));
    let _ = tex.save_to_png(path);
    r.unrealize();
    eprintln!("shot: {path} ({w}x{h})");
    true
}

pub fn start(win: &Window) {
    if !crate::test_mode() {
        return;
    }
    let Ok(prefix) = std::env::var("HOMECTRL_SHOT") else { return };
    let at = std::env::var("HOMECTRL_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(7000u64);
    let pages: u32 = std::env::var("HOMECTRL_SHOT_PAGES").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let w = win.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(at), move || {
        let root: gtk::Widget = w.widget().clone().upcast();
        let mut bad = vec![];
        overflow(&root, &root, root.width() as f32, &mut bad);
        eprintln!("shot: window {}x{}, {} widgets past the right edge", root.width(), root.height(), bad.len());
        for b in bad.iter().take(30) {
            eprintln!("shot: overflow: {b}");
        }
        if let Ok(v) = std::env::var("HOMECTRL_SHOT_SIZES") {
            let want: Vec<String> = v.split(',').map(str::to_owned).collect();
            sizes(&root, &root, &want);
        }
        let target: gtk::Widget = match w.widget().visible_dialog() {
            Some(d) => d.upcast(),
            None => w.nav().visible_page().map(|p| p.upcast()).unwrap_or_else(|| root.clone()),
        };
        let sc = scroller(&target);
        fn next(root: gtk::Widget, sc: Option<gtk::ScrolledWindow>, prefix: String, i: u32, pages: u32) {
            if !save(&root, &format!("{prefix}-{i}.png")) {
                // Not drawn yet after the scroll: a moment later.
                glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || next(root, sc, prefix, i, pages));
                return;
            }
            let done = i + 1 >= pages || sc.as_ref().is_none_or(|s| {
                let a = s.vadjustment();
                a.value() + a.page_size() >= a.upper() - 1.0
            });
            if done {
                if let Some(app) = root.root().and_downcast::<gtk::Window>().and_then(|w| w.application()) {
                    app.quit();
                }
                return;
            }
            if let Some(s) = &sc {
                let a = s.vadjustment();
                a.set_value((a.value() + a.page_size() * 0.85).min(a.upper() - a.page_size()));
            }
            glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || next(root, sc, prefix, i + 1, pages));
        }
        next(root, sc, prefix.clone(), 0, pages);
    });
}
