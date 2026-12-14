// SPDX-License-Identifier: GPL-3.0-only
//! History graphs from Home Assistant's history API: a line for numbers (with its lowest and
//! highest value), a timeline of states for everything else.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use crate::api::ha::Point;
use crate::theme;

fn set(cr: &gtk::cairo::Context, c: theme::Rgb, a: f64) {
    cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, a);
}

/// A graph for `points` between `start` and `end` (Unix seconds); numbers when `numeric`.
pub fn graph(points: Vec<Point>, start: f64, end: f64, numeric: bool, unit: String) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_height(if numeric { 170 } else { 64 });
    area.add_css_class(if numeric { "chart" } else { "small-chart" });
    // Redrawn in the new colours when the theme changes.
    let weak = area.downgrade();
    theme::on_change(move || {
        if let Some(a) = weak.upgrade() {
            a.queue_draw();
        }
    });
    let data = Rc::new(RefCell::new(points));
    let d = data.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let pal = theme::palette();
        let (w, h) = (w as f64, h as f64);
        let pts = d.borrow();
        let span = (end - start).max(1.0);
        let x_of = |t: f64| ((t - start) / span).clamp(0.0, 1.0) * w;
        cr.select_font_face("monospace", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
        cr.set_font_size(10.0);
        if numeric {
            let vals: Vec<(f64, f64)> = pts.iter().filter_map(|(t, s)| s.parse::<f64>().ok().map(|v| (*t, v))).collect();
            let top = 14.0;
            let bottom = h - 16.0;
            // Grid.
            set(cr, pal.track, 1.0);
            cr.set_line_width(1.0);
            for i in 0..3 {
                let y = top + (bottom - top) * i as f64 / 2.0;
                cr.move_to(0.0, y.round() + 0.5);
                cr.line_to(w, y.round() + 0.5);
            }
            let _ = cr.stroke();
            if vals.is_empty() {
                return;
            }
            let (mut lo, mut hi) = vals.iter().fold((f64::MAX, f64::MIN), |(a, b), (_, v)| (a.min(*v), b.max(*v)));
            if (hi - lo).abs() < 1e-9 {
                lo -= 1.0;
                hi += 1.0;
            }
            let y_of = |v: f64| bottom - (v - lo) / (hi - lo) * (bottom - top);
            // Steps held until the next value, to now.
            let mut path: Vec<(f64, f64)> = vec![];
            for (i, (t, v)) in vals.iter().enumerate() {
                let x = x_of(*t);
                if i > 0 {
                    path.push((x, path.last().map(|p| p.1).unwrap_or(y_of(*v))));
                }
                path.push((x, y_of(*v)));
            }
            if let Some(last) = path.last().copied() {
                path.push((w, last.1));
            }
            // Fill under the line.
            cr.move_to(path[0].0, bottom);
            for (x, y) in &path {
                cr.line_to(*x, *y);
            }
            cr.line_to(w, bottom);
            cr.close_path();
            let grad = gtk::cairo::LinearGradient::new(0.0, top, 0.0, bottom);
            grad.add_color_stop_rgba(0.0, pal.accent.0 as f64, pal.accent.1 as f64, pal.accent.2 as f64, 0.35);
            grad.add_color_stop_rgba(1.0, pal.accent.0 as f64, pal.accent.1 as f64, pal.accent.2 as f64, 0.0);
            let _ = cr.set_source(&grad);
            let _ = cr.fill();
            set(cr, pal.primary, 1.0);
            cr.set_line_width(2.0);
            cr.set_line_join(gtk::cairo::LineJoin::Round);
            cr.move_to(path[0].0, path[0].1);
            for (x, y) in &path[1..] {
                cr.line_to(*x, *y);
            }
            let _ = cr.stroke();
            // Highest and lowest, top left and bottom left.
            set(cr, pal.muted, 1.0);
            let fmt = |v: f64| format!("{} {}", crate::model::trim_num(v), unit).trim().to_string();
            cr.move_to(2.0, top - 3.0);
            let _ = cr.show_text(&fmt(hi));
            cr.move_to(2.0, bottom - 3.0);
            let _ = cr.show_text(&fmt(lo));
        } else {
            // Timeline: one band, a colour per state.
            let top = 6.0;
            let band = h - 26.0;
            let mut states: Vec<String> = vec![];
            for (_, s) in pts.iter() {
                if !states.contains(s) {
                    states.push(s.clone());
                }
            }
            set(cr, pal.track, 1.0);
            rounded(cr, 0.0, top, w, band, 8.0);
            let _ = cr.fill();
            cr.save().ok();
            rounded(cr, 0.0, top, w, band, 8.0);
            cr.clip();
            for (i, (t, s)) in pts.iter().enumerate() {
                let x0 = x_of(*t);
                let x1 = pts.get(i + 1).map(|(t2, _)| x_of(*t2)).unwrap_or(w);
                let (c, a) = colour_for(s, &states, &pal);
                set(cr, c, a);
                cr.rectangle(x0, top, (x1 - x0).max(1.0), band);
                let _ = cr.fill();
            }
            cr.restore().ok();
        }
        // Times along the bottom.
        set(cr, pal.muted, 1.0);
        let left = crate::fmt::clock(start);
        cr.move_to(2.0, h - 3.0);
        let _ = cr.show_text(&left);
        let right = crate::i18n::t("Now");
        if let Ok(ext) = cr.text_extents(right) {
            cr.move_to(w - ext.width() - 4.0, h - 3.0);
            let _ = cr.show_text(right);
        }
        let mid = crate::fmt::clock(start + span / 2.0);
        if let Ok(ext) = cr.text_extents(&mid) {
            cr.move_to(w / 2.0 - ext.width() / 2.0, h - 3.0);
            let _ = cr.show_text(&mid);
        }
    });
    area
}

fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// The colour of a state on a timeline (also used for the legend).
pub fn colour_for(s: &str, states: &[String], pal: &theme::Palette) -> (theme::Rgb, f64) {
    match s {
        "on" | "open" | "unlocked" | "playing" | "home" | "heat" | "cool" | "cleaning" | "above_horizon" | "active" => (pal.accent, 1.0),
        "off" | "closed" | "locked" | "idle" | "not_home" | "docked" | "standby" | "below_horizon" => (pal.track, 0.0),
        "unavailable" | "unknown" => (pal.error, 0.35),
        _ => {
            let i = states.iter().position(|x| x == s).unwrap_or(0);
            let alphas = [1.0, 0.65, 0.4, 0.8, 0.5];
            (pal.tertiary, alphas[i % alphas.len()])
        }
    }
}
