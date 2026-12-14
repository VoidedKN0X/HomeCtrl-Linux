// SPDX-License-Identifier: GPL-3.0-only
//! The vacuum map card (PiotrMachowski/lovelace-xiaomi-vacuum-map-card, MIT), redrawn natively:
//! the map from the camera (`map_source: {camera}`, refreshed every few seconds) or an image, its
//! calibration (`calibration_source`: the camera's calibration_points, an entity's attribute, or
//! given points; three points affine, four perspective), the map modes of the vacuum's platform
//! (`vacuum_platform`, e.g. Tasshack/dreame-vacuum; the platforms' templates are bundled):
//! rooms tapped on the map (ROOM), zones drawn with a finger (MANUAL_RECTANGLE), a point to go to
//! or clean (MANUAL_POINT), predefined zones and points, paths; repeats, and the run button
//! calling the template's service with [[selection]], [[repeats]], [[entity_id]], [[point_x]],
//! [[point_y]] filled in; the icons (start or pause, stop, return to base, locate, clean spot,
//! fan speed and the platform's menus such as water volume and cleaning mode) and the tiles
//! (status, battery, fan speed and the platform's attribute tiles), or the card's own `icons` and
//! `tiles`. A Dreame map camera's `rooms` give the rooms when the card names none.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use super::super::cards::{entity, frame, label};
use super::super::fit::Fit;
use super::super::{Ctx, follow, look};
use super::{more_info, on_tap, service};
use crate::i18n::t;
use crate::live;
use crate::model;
use crate::ui::widgets;

static PLATFORMS: &str = include_str!("../../../../data/vacuum-platforms.json");

fn platforms() -> &'static Value {
    static P: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    P.get_or_init(|| serde_json::from_str(PLATFORMS).unwrap_or(Value::Null))
}

/// The bundled template of a `vacuum_platform` ("default" is Xiaomi Miio).
fn platform(name: Option<&str>) -> &'static Value {
    let key = match name.unwrap_or("default") {
        "default" | "Xiaomi Miio" => "xiaomiMiio",
        "Roborock" => "roborock",
        "Neato" => "neato",
        "Roomba" => "roomba",
        "send_command" => "send-command",
        "BenjaminPaap/home-assistant-myneato" => "BenjaminPaap_myneato",
        "johnnyh1975/ha_roomba_plus" => "johnnyh1975_roomba_plus",
        "Hypfer/Valetudo" => "hypfer_valetudo",
        "rand256/ValetudoRE" => "rand256_valetudo_re",
        other => {
            let want = other.replace('/', "_");
            let all = platforms();
            return all.as_object().and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(&want)).map(|(_, v)| v)).unwrap_or(&all["xiaomiMiio"]);
        }
    };
    &platforms()[key]
}

// ---------------------------------------------------------------- calibration

/// Map pixels to vacuum coordinates and back (an affine map from three points, a perspective one
/// from four).
#[derive(Clone)]
struct Calibration {
    to_vac: [f64; 9],
    to_map: [f64; 9],
}

fn solve3(m: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = det(m);
    if d.abs() < 1e-12 {
        return None;
    }
    let mut out = [0.0; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let mut mm = m;
        for r in 0..3 {
            mm[r][i] = b[r];
        }
        *o = det(mm) / d;
    }
    Some(out)
}

/// The homography taking `from` to `to` (4 points), as an 8-unknown linear system.
fn homography(from: &[(f64, f64)], to: &[(f64, f64)]) -> Option<[f64; 9]> {
    let mut a = vec![[0.0f64; 9]; 8];
    for i in 0..4 {
        let ((x, y), (u, v)) = (from[i], to[i]);
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Gaussian elimination.
    for c in 0..8 {
        let p = (c..8).max_by(|i, j| a[*i][c].abs().total_cmp(&a[*j][c].abs()))?;
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        for r in 0..8 {
            if r != c {
                let f = a[r][c] / a[c][c];
                for k in c..9 {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
    }
    let h: Vec<f64> = (0..8).map(|i| a[i][8] / a[i][i]).collect();
    Some([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0])
}

fn affine(from: &[(f64, f64)], to: &[(f64, f64)]) -> Option<[f64; 9]> {
    let m = [[from[0].0, from[0].1, 1.0], [from[1].0, from[1].1, 1.0], [from[2].0, from[2].1, 1.0]];
    let r1 = solve3(m, [to[0].0, to[1].0, to[2].0])?;
    let r2 = solve3(m, [to[0].1, to[1].1, to[2].1])?;
    Some([r1[0], r1[1], r1[2], r2[0], r2[1], r2[2], 0.0, 0.0, 1.0])
}

fn apply(m: &[f64; 9], x: f64, y: f64) -> (f64, f64) {
    let w = m[6] * x + m[7] * y + m[8];
    ((m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w)
}

impl Calibration {
    fn new(points: &Value) -> Option<Self> {
        let pts: Vec<((f64, f64), (f64, f64))> = points
            .as_array()?
            .iter()
            .filter_map(|p| Some(((p["map"]["x"].as_f64()?, p["map"]["y"].as_f64()?), (p["vacuum"]["x"].as_f64()?, p["vacuum"]["y"].as_f64()?))))
            .collect();
        let map: Vec<(f64, f64)> = pts.iter().map(|p| p.0).collect();
        let vac: Vec<(f64, f64)> = pts.iter().map(|p| p.1).collect();
        match pts.len() {
            3 => Some(Self { to_vac: affine(&map, &vac)?, to_map: affine(&vac, &map)? }),
            4 => Some(Self { to_vac: homography(&map, &vac)?, to_map: homography(&vac, &map)? }),
            _ => None,
        }
    }
    fn vac(&self, x: f64, y: f64) -> (f64, f64) {
        apply(&self.to_vac, x, y)
    }
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        apply(&self.to_map, x, y)
    }
}

// ---------------------------------------------------------------- modes and selections

#[derive(Clone)]
struct Mode {
    name: String,
    icon: String,
    selection: String,
    repeats_type: String,
    max_repeats: i64,
    max_selections: usize,
    rounding: bool,
    run_immediately: bool,
    id_type: Option<String>,
    schema: Value,
    predefined: Vec<Value>,
}

/// Labels of the card's map modes (its English texts; HomeCtrl's translations).
fn mode_label(key: &str) -> String {
    match key.trim_start_matches("map_mode.") {
        "vacuum_clean_segment" => t("Rooms").into(),
        "vacuum_clean_zone" => t("Zone cleanup").into(),
        "vacuum_clean_zone_predefined" => t("Zone cleanup").into(),
        "vacuum_goto" => t("Pin & Go").into(),
        "vacuum_goto_predefined" => t("Points").into(),
        "vacuum_clean_point" => t("Clean a spot").into(),
        "vacuum_clean_point_predefined" => t("Spots").into(),
        "vacuum_follow_path" => t("Follow a path").into(),
        other => model::capitalise(&other.replace('_', " ")),
    }
}

fn modes(cfg: &Value, plat: &Value, cam: Option<&live::Entity>) -> Vec<Mode> {
    let templates = &plat["map_modes"]["templates"];
    let mut list: Vec<Value> = cfg["map_modes"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        list = plat["map_modes"]["default_templates"].as_array().into_iter().flatten().map(|t| json!({"template": t})).collect();
        // The rooms of a map camera (Dreame, Xiaomi Cloud Map Extractor), as the card's
        // generated configuration has them.
        if let Some(rooms) = cam.map(|c| c.attr("rooms")).filter(|r| r.is_object() && r.as_object().is_some_and(|o| !o.is_empty())) {
            if let Some((tname, _)) = templates.as_object().and_then(|o| o.iter().find(|(_, v)| v["selection_type"] == "ROOM")) {
                let sel: Vec<Value> = rooms.as_object().into_iter().flatten().filter_map(|(id, r)| room_selection(id, r)).collect();
                if !sel.is_empty() {
                    list.insert(0, json!({"template": tname, "predefined_selections": sel}));
                }
            }
        }
    }
    list.iter()
        .map(|m| {
            let base = m["template"].as_str().map(|t| templates[t].clone()).unwrap_or(Value::Null);
            let get = |k: &str| if m[k].is_null() { base[k].clone() } else { m[k].clone() };
            let name = get("name").as_str().map(mode_label).unwrap_or_else(|| t("Map mode").into());
            Mode {
                name,
                icon: get("icon").as_str().unwrap_or("mdi:map-marker").to_string(),
                selection: get("selection_type").as_str().unwrap_or("MANUAL_RECTANGLE").to_string(),
                repeats_type: get("repeats_type").as_str().unwrap_or("NONE").to_string(),
                max_repeats: get("max_repeats").as_i64().unwrap_or(1).max(1),
                max_selections: get("max_selections").as_u64().unwrap_or(99).max(1) as usize,
                rounding: get("coordinates_rounding").as_bool().unwrap_or(true),
                run_immediately: get("run_immediately").as_bool().unwrap_or(false),
                id_type: get("id_type").as_str().map(str::to_owned),
                schema: get("service_call_schema"),
                predefined: get("predefined_selections").as_array().cloned().unwrap_or_default(),
            }
        })
        .collect()
}

/// A room of a camera's `rooms` attribute as the card's predefined selection.
fn room_selection(id: &str, r: &Value) -> Option<Value> {
    let (x0, y0, x1, y1) = (r["x0"].as_f64()?, r["y0"].as_f64()?, r["x1"].as_f64()?, r["y1"].as_f64()?);
    let (cx, cy) = (r["x"].as_f64().unwrap_or((x0 + x1) / 2.0), r["y"].as_f64().unwrap_or((y0 + y1) / 2.0));
    Some(json!({
        "id": id,
        "outline": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        "label": {"text": r["name"].as_str().unwrap_or(id), "x": cx, "y": cy},
        "icon": {"name": r["icon"].as_str().unwrap_or("mdi:broom"), "x": cx, "y": cy},
    }))
}

#[derive(Default)]
struct Selection {
    /// Selected room or predefined ids (indexes into the mode's predefined selections).
    picked: Vec<usize>,
    /// Zones drawn, in vacuum coordinates (x1, y1, x2, y2).
    zones: Vec<[f64; 4]>,
    /// A point or a path, in vacuum coordinates.
    points: Vec<(f64, f64)>,
    /// A zone being drawn (map coordinates of the widget).
    drawing: Option<(f64, f64, f64, f64)>,
}

fn point_in(poly: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[(i + n - 1) % n];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

fn outline(sel: &Value) -> Vec<(f64, f64)> {
    sel["outline"].as_array().into_iter().flatten().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect()
}

/// [[name]] placeholders filled with variables (whole values keep their type), as getFilledTemplate.
fn fill(v: &Value, vars: &serde_json::Map<String, Value>) -> Value {
    match v {
        Value::String(s) => {
            let whole = s.strip_prefix("[[").and_then(|r| r.strip_suffix("]]"));
            if let Some(k) = whole.filter(|k| !k.contains("[[")) {
                if let Some(x) = vars.get(k) {
                    return x.clone();
                }
            }
            let mut out = s.clone();
            for (k, x) in vars {
                let rep = match x {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                out = out.replace(&format!("[[{k}]]"), &rep);
            }
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| fill(x, vars)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), fill(x, vars))).collect()),
        other => other.clone(),
    }
}

fn round_if(v: f64, r: bool) -> Value {
    if r { json!(v.round() as i64) } else { json!((v * 100.0).round() / 100.0) }
}

/// What the run button sends: the selection in the mode's shape, then its service call.
fn selection_value(m: &Mode, s: &Selection, repeats: i64) -> Vec<Value> {
    let internal = (m.repeats_type == "INTERNAL").then_some(repeats);
    let mut out: Vec<Value> = match m.selection.as_str() {
        "ROOM" => {
            let mut v: Vec<Value> = s.picked.iter().filter_map(|i| m.predefined.get(*i)).map(|p| {
                let id = p["id"].clone();
                match (m.id_type.as_deref(), &id) {
                    (Some("number"), Value::String(x)) => x.parse::<i64>().map(|n| json!(n)).unwrap_or(id),
                    (Some("string"), Value::Number(n)) => json!(n.to_string()),
                    _ => id,
                }
            }).collect();
            if let (Some(r), false) = (internal, v.is_empty()) {
                v.push(json!(r));
            }
            v
        }
        "MANUAL_RECTANGLE" => s.zones.iter().map(|z| {
            let mut a = vec![round_if(z[0].min(z[2]), m.rounding), round_if(z[1].min(z[3]), m.rounding), round_if(z[0].max(z[2]), m.rounding), round_if(z[1].max(z[3]), m.rounding)];
            if let Some(r) = internal {
                a.push(json!(r));
            }
            Value::Array(a)
        }).collect(),
        "PREDEFINED_RECTANGLE" => s.picked.iter().filter_map(|i| m.predefined.get(*i)).flat_map(|p| p["zones"].as_array().cloned().unwrap_or_default()).map(|z| {
            let mut a = z.as_array().cloned().unwrap_or_default();
            if let Some(r) = internal {
                a.push(json!(r));
            }
            Value::Array(a)
        }).collect(),
        "MANUAL_POINT" => match s.points.first() {
            Some((x, y)) => {
                let mut v = vec![round_if(*x, m.rounding), round_if(*y, m.rounding)];
                if let Some(r) = internal {
                    v.push(json!(r));
                }
                v
            }
            None => vec![],
        },
        "PREDEFINED_POINT" => s.picked.iter().filter_map(|i| m.predefined.get(*i)).map(|p| p["position"].clone()).collect(),
        "MANUAL_PATH" => s.points.iter().map(|(x, y)| json!([round_if(*x, m.rounding), round_if(*y, m.rounding)])).collect(),
        _ => vec![],
    };
    if m.repeats_type == "REPEAT" {
        out = (0..repeats.max(1)).flat_map(|_| out.clone()).collect();
    }
    out
}

fn service_call(m: &Mode, entity_id: &str, selection: &[Value], repeats: i64) -> Option<(String, Value)> {
    let svc = m.schema["service"].as_str()?.to_string();
    let mut vars = serde_json::Map::new();
    vars.insert("entity_id".into(), json!(entity_id));
    vars.insert("selection".into(), Value::Array(selection.to_vec()));
    vars.insert("selection_size".into(), json!(selection.len()));
    vars.insert("selection_unwrapped".into(), json!(serde_json::to_string(selection).unwrap_or_default().replace(['[', ']', '"'], "")));
    vars.insert("repeats".into(), json!(repeats));
    let is_point = selection.len() == 2 && selection[0].is_number();
    vars.insert("point_x".into(), if is_point { selection[0].clone() } else { json!("") });
    vars.insert("point_y".into(), if is_point { selection[1].clone() } else { json!("") });
    let mut data = fill(&m.schema["service_data"], &vars);
    if data.is_null() {
        data = json!({});
    }
    if m.schema["target"].is_object() {
        let target = fill(&m.schema["target"], &vars);
        if let (Some(d), Some(t)) = (data.as_object_mut(), target.as_object()) {
            for (k, v) in t {
                d.insert(k.clone(), v.clone());
            }
        }
    }
    Some((svc, data))
}

// ---------------------------------------------------------------- the card

pub fn map_card(ctx: &Rc<Ctx>, cfg: &Value) -> gtk::Widget {
    let root = frame();
    root.add_css_class("vacuum-map-card");
    let Some(vac) = cfg["entity"].as_str().map(str::to_owned) else {
        root.append(&widgets::label(t("This card needs a vacuum entity."), &["dim-label"]));
        return root.upcast();
    };
    if let Some(title) = cfg["title"].as_str().filter(|s| !s.is_empty()) {
        root.append(&label(title, &["card-title"]));
    }
    let plat = platform(cfg["vacuum_platform"].as_str());
    let cam_id = cfg["map_source"]["camera"].as_str().map(str::to_owned);
    let cam = cam_id.as_deref().and_then(entity);
    let calib = {
        let cs = &cfg["calibration_source"];
        let pts = if cs["calibration_points"].is_array() {
            cs["calibration_points"].clone()
        } else if let (Some(e), Some(a)) = (cs["entity"].as_str(), cs["attribute"].as_str()) {
            entity(e).map(|x| x.attr(a).clone()).unwrap_or(Value::Null)
        } else if let Some(e) = cs["entity"].as_str() {
            entity(e).and_then(|x| serde_json::from_str(&x.state).ok()).unwrap_or(Value::Null)
        } else {
            // The camera's own calibration (also when calibration_source isn't set), else the
            // platform's.
            cam.as_ref().map(|c| c.attr("calibration_points").clone()).filter(|v| v.is_array()).unwrap_or_else(|| plat["calibration_points"].clone())
        };
        Calibration::new(&pts)
    };
    let modes = Rc::new(modes(cfg, plat, cam.as_ref()));
    let mode = Rc::new(Cell::new(0usize));
    let repeats = Rc::new(Cell::new(1i64));
    let sel = Rc::new(RefCell::new(Selection::default()));

    // The map: the camera's picture with the rooms, zones and points drawn over it.
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).can_shrink(true).build();
    pic.add_css_class("vacuum-map");
    match (&cam_id, cfg["map_source"]["image"].as_str()) {
        (Some(c), _) => crate::ui::camera::keep_fresh(&pic, c, cfg["map_refresh"].as_u64().unwrap_or(5).max(1) as u32),
        (None, Some(img)) => super::super::cards::load_image(&pic, img),
        _ => {}
    }
    let over = gtk::DrawingArea::new();
    let ov = gtk::Overlay::new();
    ov.set_child(Some(&pic));
    ov.add_overlay(&over);
    let holder = Fit::aspect(&ov, 0.75);
    {
        let h = holder.clone();
        pic.connect_paintable_notify(move |p| {
            if let Some(pt) = p.paintable() {
                let (w, hh) = (pt.intrinsic_width(), pt.intrinsic_height());
                if w > 0 && hh > 0 {
                    h.set_ratio(hh as f64 / w as f64);
                }
            }
        });
    }
    let img_size = {
        let pic = pic.clone();
        move || pic.paintable().map(|p| (p.intrinsic_width() as f64, p.intrinsic_height() as f64)).filter(|(w, h)| *w > 0.0 && *h > 0.0)
    };
    // Widget px ↔ vacuum coordinates.
    let to_vac = {
        let (img_size, calib, over) = (img_size.clone(), calib.clone(), over.clone());
        move |x: f64, y: f64| -> Option<(f64, f64)> {
            let (iw, ih) = img_size()?;
            let c = calib.as_ref()?;
            Some(c.vac(x * iw / over.width() as f64, y * ih / over.height() as f64))
        }
    };
    let to_px = {
        let (img_size, calib) = (img_size.clone(), calib.clone());
        move |w: f64, h: f64, x: f64, y: f64| -> Option<(f64, f64)> {
            let (iw, ih) = img_size()?;
            let (mx, my) = calib.as_ref()?.map(x, y);
            Some((mx * w / iw, my * h / ih))
        }
    };
    {
        let (modes, mode, sel, to_px) = (modes.clone(), mode.clone(), sel.clone(), to_px.clone());
        over.set_draw_func(move |a, cr, w, h| {
            let (w, h) = (w as f64, h as f64);
            let Some(m) = modes.get(mode.get()) else { return };
            let s = sel.borrow();
            let accent = a.color();
            let _ = accent;
            let (ar, ag, ab) = (0.30, 0.80, 0.90);
            cr.set_line_width(2.0);
            // Rooms and predefined zones: outlined, filled when picked.
            for (i, p) in m.predefined.iter().enumerate() {
                let picked = s.picked.contains(&i);
                let poly: Vec<(f64, f64)> = if m.selection == "PREDEFINED_RECTANGLE" {
                    p["zones"].as_array().and_then(|z| z.first()).and_then(|z| z.as_array()).map(|z| {
                        let v: Vec<f64> = z.iter().filter_map(Value::as_f64).collect();
                        if v.len() >= 4 { vec![(v[0], v[1]), (v[2], v[1]), (v[2], v[3]), (v[0], v[3])] } else { vec![] }
                    }).unwrap_or_default()
                } else {
                    outline(p)
                };
                let px: Vec<(f64, f64)> = poly.iter().filter_map(|(x, y)| to_px(w, h, *x, *y)).collect();
                if px.len() >= 3 {
                    cr.move_to(px[0].0, px[0].1);
                    for q in &px[1..] {
                        cr.line_to(q.0, q.1);
                    }
                    cr.close_path();
                    cr.set_source_rgba(ar, ag, ab, if picked { 0.45 } else { 0.0 });
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(ar, ag, ab, if picked { 1.0 } else { 0.5 });
                    cr.set_dash(if picked { &[] } else { &[4.0, 3.0] }, 0.0);
                    let _ = cr.stroke();
                    cr.set_dash(&[], 0.0);
                }
                // A predefined point.
                if let Some(pos) = p["position"].as_array() {
                    if let (Some(x), Some(y)) = (pos.first().and_then(Value::as_f64), pos.get(1).and_then(Value::as_f64)) {
                        if let Some((px, py)) = to_px(w, h, x, y) {
                            cr.set_source_rgba(ar, ag, ab, if picked { 1.0 } else { 0.5 });
                            cr.arc(px, py, 7.0, 0.0, std::f64::consts::TAU);
                            let _ = cr.fill();
                        }
                    }
                }
            }
            for z in &s.zones {
                if let (Some(a1), Some(a2)) = (to_px(w, h, z[0], z[1]), to_px(w, h, z[2], z[3])) {
                    cr.rectangle(a1.0.min(a2.0), a1.1.min(a2.1), (a2.0 - a1.0).abs(), (a2.1 - a1.1).abs());
                    cr.set_source_rgba(ar, ag, ab, 0.3);
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(ar, ag, ab, 1.0);
                    let _ = cr.stroke();
                }
            }
            if let Some((x1, y1, x2, y2)) = s.drawing {
                cr.rectangle(x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
                cr.set_source_rgba(ar, ag, ab, 0.3);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(ar, ag, ab, 1.0);
                let _ = cr.stroke();
            }
            let pts: Vec<(f64, f64)> = s.points.iter().filter_map(|(x, y)| to_px(w, h, *x, *y)).collect();
            if m.selection == "MANUAL_PATH" && pts.len() > 1 {
                cr.set_source_rgba(ar, ag, ab, 1.0);
                cr.move_to(pts[0].0, pts[0].1);
                for p in &pts[1..] {
                    cr.line_to(p.0, p.1);
                }
                let _ = cr.stroke();
            }
            for (px, py) in pts {
                cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
                cr.arc(px, py, 8.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                cr.set_source_rgba(ar, ag, ab, 1.0);
                cr.arc(px, py, 5.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        });
    }
    // Room labels over the map.
    let labels_box = gtk::Fixed::new();
    labels_box.set_can_target(false);
    ov.add_overlay(&labels_box);
    let place_labels = {
        let (modes, mode, sel, to_px, labels_box, over) = (modes.clone(), mode.clone(), sel.clone(), to_px.clone(), labels_box.clone(), over.clone());
        Rc::new(move || {
            while let Some(c) = labels_box.first_child() {
                labels_box.remove(&c);
            }
            let Some(m) = modes.get(mode.get()) else { return };
            let (w, h) = (over.width() as f64, over.height() as f64);
            if w < 2.0 {
                return;
            }
            for (i, p) in m.predefined.iter().enumerate() {
                let (Some(x), Some(y)) = (p["label"]["x"].as_f64().or(p["icon"]["x"].as_f64()), p["label"]["y"].as_f64().or(p["icon"]["y"].as_f64())) else { continue };
                let Some((px, py)) = to_px(w, h, x, y) else { continue };
                let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
                b.add_css_class("vacuum-room-label");
                if sel.borrow().picked.contains(&i) {
                    b.add_css_class("picked");
                }
                if let Some(icon) = p["icon"]["name"].as_str().and_then(look::mdi) {
                    b.append(&gtk::Image::builder().icon_name(icon).pixel_size(16).build());
                }
                if let Some(text) = p["label"]["text"].as_str() {
                    b.append(&gtk::Label::builder().label(text).css_classes(["caption"]).build());
                }
                let (_, nw, _, _) = b.measure(gtk::Orientation::Horizontal, -1);
                let (_, nh, _, _) = b.measure(gtk::Orientation::Vertical, nw);
                labels_box.put(&b, (px - nw as f64 / 2.0).clamp(0.0, (w - nw as f64).max(0.0)), (py - nh as f64 / 2.0).clamp(0.0, (h - nh as f64).max(0.0)));
            }
        })
    };
    {
        let pl = place_labels.clone();
        over.connect_resize(move |_, _, _| {
            let pl = pl.clone();
            glib::idle_add_local_once(move || pl());
        });
    }
    let redraw = {
        let (over, pl) = (over.clone(), place_labels.clone());
        Rc::new(move || {
            over.queue_draw();
            pl();
        })
    };
    // Taps and drags on the map.
    {
        let drag = gtk::GestureDrag::new();
        let start = Rc::new(Cell::new((0.0, 0.0)));
        {
            let (start, sel) = (start.clone(), sel.clone());
            drag.connect_drag_begin(move |_, x, y| {
                start.set((x, y));
                sel.borrow_mut().drawing = None;
            });
        }
        {
            let (start, sel, modes, mode, over) = (start.clone(), sel.clone(), modes.clone(), mode.clone(), over.clone());
            drag.connect_drag_update(move |g, dx, dy| {
                let Some(m) = modes.get(mode.get()) else { return };
                if m.selection != "MANUAL_RECTANGLE" || dx.abs().max(dy.abs()) < 6.0 {
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                let (x, y) = start.get();
                sel.borrow_mut().drawing = Some((x, y, x + dx, y + dy));
                over.queue_draw();
            });
        }
        let (start, sel2, modes2, mode2, redraw2, to_vac2) = (start.clone(), sel.clone(), modes.clone(), mode.clone(), redraw.clone(), to_vac.clone());
        drag.connect_drag_end(move |_, dx, dy| {
            let Some(m) = modes2.get(mode2.get()) else { return };
            let (x, y) = start.get();
            let drawn = sel2.borrow_mut().drawing.take();
            let mut s = sel2.borrow_mut();
            if let Some((x1, y1, x2, y2)) = drawn {
                if let (Some(a), Some(b)) = (to_vac2(x1, y1), to_vac2(x2, y2)) {
                    if s.zones.len() < m.max_selections {
                        s.zones.push([a.0, a.1, b.0, b.1]);
                        crate::app::haptic("button-pressed");
                    }
                }
                drop(s);
                redraw2();
                return;
            }
            if dx.abs().max(dy.abs()) > 8.0 {
                return;
            }
            let Some((vx, vy)) = to_vac2(x, y) else { return };
            match m.selection.as_str() {
                "ROOM" | "PREDEFINED_RECTANGLE" | "PREDEFINED_POINT" => {
                    let hit = m.predefined.iter().position(|p| {
                        if let Some(pos) = p["position"].as_array() {
                            let (px, py) = (pos.first().and_then(Value::as_f64).unwrap_or(f64::MAX), pos.get(1).and_then(Value::as_f64).unwrap_or(f64::MAX));
                            return ((px - vx).powi(2) + (py - vy).powi(2)).sqrt() < 500.0;
                        }
                        if let Some(z) = p["zones"].as_array().and_then(|z| z.first()).and_then(|z| z.as_array()) {
                            let v: Vec<f64> = z.iter().filter_map(Value::as_f64).collect();
                            return v.len() >= 4 && vx >= v[0].min(v[2]) && vx <= v[0].max(v[2]) && vy >= v[1].min(v[3]) && vy <= v[1].max(v[3]);
                        }
                        point_in(&outline(p), vx, vy)
                    });
                    if let Some(i) = hit {
                        if let Some(at) = s.picked.iter().position(|x| *x == i) {
                            s.picked.remove(at);
                        } else if s.picked.len() < m.max_selections {
                            s.picked.push(i);
                        } else {
                            crate::app::haptic("button-released");
                        }
                        crate::app::haptic("button-pressed");
                    }
                }
                "MANUAL_RECTANGLE" => {
                    // A tap on a zone removes it.
                    if let Some(i) = s.zones.iter().position(|z| vx >= z[0].min(z[2]) && vx <= z[0].max(z[2]) && vy >= z[1].min(z[3]) && vy <= z[1].max(z[3])) {
                        s.zones.remove(i);
                    }
                }
                "MANUAL_POINT" => {
                    s.points = vec![(vx, vy)];
                    crate::app::haptic("button-pressed");
                }
                "MANUAL_PATH" => {
                    if s.points.len() < m.max_selections {
                        s.points.push((vx, vy));
                    }
                }
                _ => {}
            }
            drop(s);
            redraw2();
        });
        over.add_controller(drag);
    }
    root.append(&holder);
    if calib.is_none() {
        root.append(&widgets::label(t("The map isn't calibrated: rooms and zones can't be picked on it."), &["dim-label"]));
    }

    // The mode, repeats and run button.
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.add_css_class("vacuum-controls");
    let mode_btn = gtk::Button::builder().css_classes(["vacuum-mode"]).build();
    let mode_inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mode_icon = gtk::Image::builder().pixel_size(22).build();
    let mode_name = label("", &["tile-name"]);
    mode_inner.append(&mode_icon);
    mode_inner.append(&mode_name);
    mode_btn.set_child(Some(&mode_inner));
    mode_btn.set_hexpand(true);
    controls.append(&mode_btn);
    let rep_btn = gtk::Button::builder().css_classes(["vacuum-repeats"]).build();
    controls.append(&rep_btn);
    let run_btn = gtk::Button::builder().css_classes(["vacuum-run", "accent"]).tooltip_text(t("Start")).build();
    if let Some(i) = look::mdi("mdi:play") {
        run_btn.set_icon_name(i);
    }
    controls.append(&run_btn);
    let show_mode = {
        let (modes, mode, mode_icon, mode_name, rep_btn, repeats, mode_btn) = (modes.clone(), mode.clone(), mode_icon.clone(), mode_name.clone(), rep_btn.clone(), repeats.clone(), mode_btn.clone());
        Rc::new(move || {
            let Some(m) = modes.get(mode.get()) else { return };
            mode_icon.set_icon_name(look::mdi(&m.icon));
            mode_name.set_label(&m.name);
            rep_btn.set_visible(m.repeats_type != "NONE" && m.max_repeats > 1);
            rep_btn.set_label(&format!("×{}", repeats.get()));
            mode_btn.set_sensitive(modes.len() > 1);
        })
    };
    show_mode();
    {
        let (ctx, modes, mode, sel, show_mode, redraw) = (ctx.clone(), modes.clone(), mode.clone(), sel.clone(), show_mode.clone(), redraw.clone());
        mode_btn.connect_clicked(move |_| {
            let opts: Vec<(usize, String)> = modes.iter().enumerate().map(|(i, m)| (i, m.name.clone())).collect();
            let (mode, sel, show_mode, redraw) = (mode.clone(), sel.clone(), show_mode.clone(), redraw.clone());
            widgets::choose(&ctx.win, t("Map mode"), None, opts, Some(mode.get()), move |i| {
                mode.set(i);
                *sel.borrow_mut() = Selection::default();
                show_mode();
                redraw();
            });
        });
    }
    {
        let (modes, mode, repeats, show_mode) = (modes.clone(), mode.clone(), repeats.clone(), show_mode.clone());
        rep_btn.connect_clicked(move |_| {
            let max = modes.get(mode.get()).map(|m| m.max_repeats).unwrap_or(1);
            repeats.set(if repeats.get() >= max { 1 } else { repeats.get() + 1 });
            show_mode();
        });
    }
    {
        let (ctx, modes, mode, sel, repeats, vac2, redraw) = (ctx.clone(), modes.clone(), mode.clone(), sel.clone(), repeats.clone(), vac.clone(), redraw.clone());
        run_btn.connect_clicked(move |_| {
            let Some(m) = modes.get(mode.get()) else { return };
            let selection = selection_value(m, &sel.borrow(), repeats.get());
            if selection.is_empty() {
                ctx.win.toast(match m.selection.as_str() {
                    "ROOM" => t("Tap the rooms to clean on the map first."),
                    "MANUAL_RECTANGLE" => t("Draw a zone on the map first."),
                    _ => t("Tap the map first."),
                });
                return;
            }
            if let Some((svc, data)) = service_call(m, &vac2, &selection, repeats.get()) {
                service(&ctx, &svc, data);
            }
            let _ = &redraw;
        });
    }
    let _ = modes.iter().any(|m| m.run_immediately);
    if !modes.is_empty() && calib.is_some() {
        root.append(&controls);
    }

    // The icons and the tiles, following the vacuum.
    let icons_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    icons_box.add_css_class("vacuum-icons");
    icons_box.set_homogeneous(true);
    root.append(&icons_box);
    let tiles_box = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(3).min_children_per_line(2).column_spacing(8).row_spacing(8).homogeneous(false).build();
    tiles_box.add_css_class("vacuum-tiles");
    root.append(&tiles_box);
    let device_entities: Vec<String> = live::active()
        .map(|c| {
            let dev = c.registry.borrow().get(&vac).and_then(|r| r.device_id.clone());
            c.registry.borrow().iter().filter(|(_, r)| dev.is_some() && r.device_id == dev).map(|(k, _)| k.clone()).collect()
        })
        .unwrap_or_default();
    let mut ids = vec![vac.clone()];
    ids.extend(device_entities.iter().filter(|i| i.starts_with("select.")).cloned());
    {
        let (ctx, cfg, vac, plat_v) = (ctx.clone(), cfg.clone(), vac.clone(), plat.clone());
        let (icons_box, tiles_box) = (icons_box.clone(), tiles_box.clone());
        let device_entities = device_entities.clone();
        let last = RefCell::new(String::new());
        follow(&root, ids.clone(), move || {
            let Some(e) = entity(&vac) else { return };
            let sig = format!("{}{:?}{}", e.state, e.attrs, device_entities.iter().filter_map(|i| entity(i)).map(|x| x.state).collect::<Vec<_>>().join(","));
            if *last.borrow() == sig {
                return;
            }
            last.replace(sig);
            fill_icons(&ctx, &cfg, &plat_v, &e, &device_entities, &icons_box);
            fill_tiles(&ctx, &cfg, &plat_v, &e, &tiles_box);
        });
    }
    root.upcast()
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["vacuum-icon", "flat"]).tooltip_text(tip).build();
    if let Some(i) = look::mdi(icon) {
        b.set_icon_name(i);
    }
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

/// The card's icons: its `icons` when set, else the vacuum's controls and the platform's menus.
fn fill_icons(ctx: &Rc<Ctx>, cfg: &Value, plat: &Value, e: &live::Entity, device: &[String], b: &gtk::Box) {
    widgets::clear(b);
    if let Some(list) = cfg["icons"].as_array().filter(|_| cfg["append_icons"].as_bool() != Some(true)) {
        for ic in list {
            if ic["type"] == "menu" {
                continue;
            }
            let btn = icon_button(ic["icon"].as_str().unwrap_or("mdi:help"), ic["tooltip"].as_str().unwrap_or(""));
            let (ctx, a, id) = (ctx.clone(), ic["tap_action"].clone(), e.id.clone());
            btn.connect_clicked(move |_| super::super::action::run(&ctx, &a, Some(&id)));
            b.append(&btn);
        }
        return;
    }
    let sup = e.supported();
    let id = e.id.clone();
    let add = |icon: &str, tip: &str, svc: &'static str| {
        let btn = icon_button(icon, tip);
        let (ctx, id) = (ctx.clone(), id.clone());
        btn.connect_clicked(move |_| service(&ctx, svc, json!({"entity_id": id})));
        b.append(&btn);
    };
    // VacuumEntityFeature: PAUSE 4, STOP 8, RETURN_HOME 16, FAN_SPEED 32, LOCATE 512, CLEAN_SPOT 1024, START 8192.
    let cleaning = matches!(e.state.as_str(), "cleaning" | "returning");
    if sup & 8192 != 0 && !cleaning {
        add("mdi:play", t("Start"), "vacuum.start");
    }
    if sup & 4 != 0 && cleaning {
        add("mdi:pause", t("Pause"), "vacuum.pause");
    }
    if sup & 8 != 0 && cleaning {
        add("mdi:stop", t("Stop"), "vacuum.stop");
    }
    if sup & 1024 != 0 {
        add("mdi:target-variant", t("Clean a spot"), "vacuum.clean_spot");
    }
    if sup & 512 != 0 {
        add("mdi:map-marker", t("Locate"), "vacuum.locate");
    }
    if sup & 16 != 0 && e.state != "docked" {
        add("mdi:home-map-marker", t("Return to base"), "vacuum.return_to_base");
    }
    if sup & 32 != 0 {
        if let Some(list) = e.attr("fan_speed_list").as_array().filter(|l| !l.is_empty()) {
            let opts: Vec<(String, String)> = list.iter().filter_map(|v| v.as_str()).map(|v| (v.to_string(), model::capitalise(&v.replace('_', " ")))).collect();
            let btn = icon_button("mdi:fan", t("Fan speed"));
            let (ctx, id, cur) = (ctx.clone(), id.clone(), e.attr_str("fan_speed").map(str::to_owned));
            btn.connect_clicked(move |_| {
                let (ctx2, id2) = (ctx.clone(), id.clone());
                widgets::choose(&ctx.win, t("Fan speed"), None, opts.clone(), cur.clone(), move |v| service(&ctx2, "vacuum.set_fan_speed", json!({"entity_id": id2, "fan_speed": v})));
            });
            b.append(&btn);
        }
    }
    // The platform's menus: selects of the same device (water volume, mop humidity, mode).
    for ic in plat["icons"].as_array().into_iter().flatten().filter(|i| i["type"] == "menu") {
        let re = ic["unique_id_regex"].as_str().unwrap_or("").trim_start_matches('^').trim_end_matches('$');
        let Some(sel) = device.iter().filter(|d| d.starts_with("select.")).find(|d| !re.is_empty() && d.contains(re.trim_start_matches('_'))) else { continue };
        let Some(se) = entity(sel) else { continue };
        let icon = ic["icon_mapping"][se.state.as_str()].as_str().or(ic["icon"].as_str()).unwrap_or("mdi:menu").to_string();
        let name = live::active().map(|c| c.name(sel)).unwrap_or_default();
        let btn = icon_button(&icon, &name);
        let opts: Vec<(String, String)> = se.attr("options").as_array().into_iter().flatten().filter_map(|v| v.as_str()).map(|v| (v.to_string(), model::capitalise(&v.replace('_', " ")))).collect();
        let (ctx, sel, cur) = (ctx.clone(), sel.clone(), se.state.clone());
        btn.connect_clicked(move |_| {
            let (ctx2, sel2) = (ctx.clone(), sel.clone());
            widgets::choose(&ctx.win, &name, None, opts.clone(), Some(cur.clone()), move |v| service(&ctx2, "select.select_option", json!({"entity_id": sel2, "option": v})));
        });
        b.append(&btn);
    }
}

/// English labels of the card's tiles (translated by HomeCtrl).
fn tile_label(id: &str) -> String {
    match id {
        "status" => t("Status").into(),
        "battery_level" => t("Battery").into(),
        "fan_speed" => t("Fan speed").into(),
        "water_volume" => t("Water volume").into(),
        "mop_pad_humidity" => t("Mop pad").into(),
        "cleaned_area" => t("Cleaned area").into(),
        "cleaning_time" => t("Cleaning time").into(),
        "cleaning_count" => t("Cleaning count").into(),
        "total_cleaned_area" => t("Total cleaned area").into(),
        "cleaning_mode" => t("Cleaning mode").into(),
        other => model::capitalise(&other.replace('_', " ")),
    }
}

fn unit_text(u: &str) -> String {
    match u {
        "unit.meter_squared_shortcut" => "m²".into(),
        "unit.minute_shortcut" => "min".into(),
        "unit.hour_shortcut" => "h".into(),
        "unit.meter_shortcut" => "m".into(),
        other => other.to_string(),
    }
}

fn tile(ctx: &Rc<Ctx>, label_text: &str, icon: &str, value: String, open: Option<String>) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.add_css_class("vacuum-tile");
    b.append(&label(label_text, &["caption", "dim-label"]));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if let Some(i) = look::mdi(icon) {
        row.append(&gtk::Image::builder().icon_name(i).pixel_size(18).build());
    }
    row.append(&label(&value, &["tile-name"]));
    b.append(&row);
    if let Some(id) = open {
        let ctx = ctx.clone();
        on_tap(&b, move || more_info(&ctx, &id));
    }
    b.upcast()
}

fn attr_text(v: &Value) -> String {
    match v {
        Value::Number(n) => n.as_f64().map(model::trim_num).unwrap_or_default(),
        Value::String(s) => s.replace('_', " "),
        Value::Bool(b) => if *b { t("On").into() } else { t("Off").into() },
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn fill_tiles(ctx: &Rc<Ctx>, cfg: &Value, plat: &Value, e: &live::Entity, fb: &gtk::FlowBox) {
    fb.remove_all();
    let mut list: Vec<gtk::Widget> = vec![];
    let custom = cfg["tiles"].as_array().cloned().unwrap_or_default();
    if custom.is_empty() || cfg["append_tiles"].as_bool() == Some(true) {
        if let Some(s) = e.attr_str("status") {
            list.push(tile(ctx, &tile_label("status"), "mdi:robot-vacuum", s.replace('_', " "), Some(e.id.clone())));
        }
        let battery = e.attr_f64("battery_level").or(e.attr_f64("battery"));
        if let Some(bl) = battery {
            let icon = e.attr_str("battery_icon").unwrap_or("mdi:battery").to_string();
            list.push(tile(ctx, &tile_label("battery_level"), &icon, format!("{}%", model::trim_num(bl)), Some(e.id.clone())));
        }
        if let Some(fs) = e.attr_str("fan_speed") {
            list.push(tile(ctx, &tile_label("fan_speed"), "mdi:fan", fs.replace('_', " "), Some(e.id.clone())));
        }
        for t_ in plat["tiles"]["from_attributes"].as_array().into_iter().flatten() {
            let Some(a) = t_["attribute"].as_str() else { continue };
            let v = e.attr(a);
            if v.is_null() {
                continue;
            }
            let unit = t_["unit"].as_str().map(unit_text).unwrap_or_default();
            let text = format!("{}{}", attr_text(v), if unit.is_empty() { String::new() } else { format!(" {unit}") });
            list.push(tile(ctx, &tile_label(t_["tile_id"].as_str().unwrap_or(a)), t_["icon"].as_str().unwrap_or("mdi:information-outline"), text, Some(e.id.clone())));
        }
    }
    for c in &custom {
        let src = c["entity"].as_str().unwrap_or(&e.id).to_string();
        let Some(x) = entity(&src) else { continue };
        let raw = match c["attribute"].as_str() {
            Some(a) => x.attr(a).clone(),
            None => Value::String(x.state.clone()),
        };
        let mut text = match (&raw, c["precision"].as_u64()) {
            (Value::Number(n), Some(p)) => format!("{:.*}", p as usize, n.as_f64().unwrap_or(0.0) * c["multiplier"].as_f64().unwrap_or(1.0)),
            (Value::String(s), Some(p)) if s.parse::<f64>().is_ok() => format!("{:.*}", p as usize, s.parse::<f64>().unwrap_or(0.0) * c["multiplier"].as_f64().unwrap_or(1.0)),
            _ => attr_text(&raw),
        };
        if let Some(u) = c["unit"].as_str() {
            text = format!("{text} {}", unit_text(u));
        }
        let label_text = c["label"].as_str().map(str::to_owned).unwrap_or_else(|| live::active().map(|cc| cc.name(&src)).unwrap_or_default());
        list.push(tile(ctx, &label_text, c["icon"].as_str().unwrap_or("mdi:information-outline"), text, Some(src)));
    }
    for w in list {
        fb.append(&w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration() {
        let pts = json!([{"vacuum": {"x": 0, "y": 0}, "map": {"x": 100, "y": 500}}, {"vacuum": {"x": 10000, "y": 0}, "map": {"x": 600, "y": 500}}, {"vacuum": {"x": 0, "y": 10000}, "map": {"x": 100, "y": 0}}]);
        let c = Calibration::new(&pts).unwrap();
        let (x, y) = c.vac(350.0, 250.0);
        assert!((x - 5000.0).abs() < 0.01 && (y - 5000.0).abs() < 0.01);
        let (mx, my) = c.map(5000.0, 5000.0);
        assert!((mx - 350.0).abs() < 0.01 && (my - 250.0).abs() < 0.01);
        let four = json!([{"vacuum": {"x": 0, "y": 0}, "map": {"x": 0, "y": 0}}, {"vacuum": {"x": 10, "y": 0}, "map": {"x": 100, "y": 0}}, {"vacuum": {"x": 10, "y": 10}, "map": {"x": 100, "y": 100}}, {"vacuum": {"x": 0, "y": 10}, "map": {"x": 0, "y": 100}}]);
        let c = Calibration::new(&four).unwrap();
        let (x, y) = c.vac(50.0, 50.0);
        assert!((x - 5.0).abs() < 0.01 && (y - 5.0).abs() < 0.01);
    }

    #[test]
    fn dreame_calls() {
        let plat = platform(Some("Tasshack/dreame-vacuum"));
        let cam = json!({"rooms": {"1": {"name": "Kitchen", "x0": 0, "y0": 0, "x1": 100, "y1": 100}}});
        let e = live::Entity { id: "camera.map".into(), state: "idle".into(), attrs: cam.as_object().unwrap().clone(), last_changed: 0.0, last_updated: 0.0 };
        let ms = modes(&json!({}), plat, Some(&e));
        assert_eq!(ms[0].selection, "ROOM");
        assert!(ms.iter().any(|m| m.selection == "MANUAL_RECTANGLE"));
        let s = Selection { picked: vec![0], ..Default::default() };
        let sel = selection_value(&ms[0], &s, 2);
        let (svc, data) = service_call(&ms[0], "vacuum.d", &sel, 2).unwrap();
        assert_eq!(svc, "dreame_vacuum.vacuum_clean_segment");
        assert_eq!(data, json!({"segments": ["1"], "repeats": 2, "entity_id": "vacuum.d"}));
        let zone = ms.iter().find(|m| m.selection == "MANUAL_RECTANGLE").unwrap();
        let s = Selection { zones: vec![[100.4, 900.0, 50.0, 20.0]], ..Default::default() };
        let (_, data) = service_call(zone, "vacuum.d", &selection_value(zone, &s, 1), 1).unwrap();
        assert_eq!(data["zone"], json!([[50, 20, 100, 900]]));
        let go = ms.iter().find(|m| m.selection == "MANUAL_POINT" && m.repeats_type == "NONE").unwrap();
        let s = Selection { points: vec![(1234.4, 567.6)], ..Default::default() };
        let (svc, data) = service_call(go, "vacuum.d", &selection_value(go, &s, 1), 1).unwrap();
        assert_eq!(svc, "dreame_vacuum.vacuum_goto");
        assert_eq!(data, json!({"x": 1234, "y": 568, "entity_id": "vacuum.d"}));
    }
}
