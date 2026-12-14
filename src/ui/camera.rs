// SPDX-License-Identifier: GPL-3.0-only
//! Cameras: a picture refreshed every few seconds on the dashboard, and a full screen with the live
//! MJPEG stream through Home Assistant (camera_proxy_stream works for every camera integration).
//! Pictures are only kept in memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api;
use crate::i18n::t;
use crate::live;
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

fn texture(bytes: Vec<u8>) -> Option<gtk::gdk::Texture> {
    gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
}

/// Loads a picture from the server (artwork, entity_picture) into `pic`.
pub fn load_picture(pic: &gtk::Picture, path: &str) {
    if path.is_empty() {
        pic.set_paintable(None::<&gtk::gdk::Paintable>);
        return;
    }
    let Some(session) = live::active().map(|c| c.session()) else { return };
    let (pic, path) = (pic.clone(), path.to_string());
    rt::spawn_local(async move {
        if let Ok(b) = rt::run(async move { api::ha::picture(&session, &path).await }).await {
            if let Some(tx) = texture(b) {
                pic.set_paintable(Some(&tx));
            }
        }
    });
}

/// Keeps `pic` showing camera `id`'s latest picture, every `secs` seconds while it's on screen.
pub fn keep_fresh(pic: &gtk::Picture, id: &str, secs: u32) {
    let busy = Rc::new(Cell::new(false));
    let refresh = {
        let (pic, id, busy) = (pic.clone(), id.to_string(), busy.clone());
        move || {
            if busy.get() || !pic.is_mapped() {
                return;
            }
            let Some(c) = live::active() else { return };
            if !c.connected() {
                return;
            }
            busy.set(true);
            let session = c.session();
            let (pic, id, busy) = (pic.clone(), id.clone(), busy.clone());
            rt::spawn_local(async move {
                let r = rt::run(async move { api::ha::camera_image(&session, &id).await }).await;
                busy.set(false);
                if let Ok(b) = r {
                    if let Some(tx) = texture(b) {
                        pic.set_paintable(Some(&tx));
                    }
                }
            });
        }
    };
    {
        let refresh = refresh.clone();
        pic.connect_map(move |_| refresh());
    }
    let weak = pic.downgrade();
    glib::timeout_add_seconds_local(secs, move || {
        if weak.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        refresh();
        glib::ControlFlow::Continue
    });
}

/// The full camera screen: live stream, or a still picture, with a button to switch.
pub fn open(win: &Window, id: &str) {
    let name = live::active().map(|c| c.name(id)).unwrap_or_else(|| id.to_string());
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let frame = gtk::Overlay::new();
    frame.add_css_class("camera-frame");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.set_margin_start(12);
    frame.set_margin_end(12);
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).vexpand(true).height_request(240).build();
    frame.set_child(Some(&pic));
    let spinner = adw::Spinner::builder().halign(gtk::Align::Center).valign(gtk::Align::Center).width_request(32).height_request(32).build();
    frame.add_overlay(&spinner);
    let error = gtk::Label::builder().wrap(true).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["on-dark"]).visible(false).build();
    error.set_margin_start(24);
    error.set_margin_end(24);
    frame.add_overlay(&error);
    body.append(&frame);
    let controls = gtk::Box::builder().spacing(10).halign(gtk::Align::Center).margin_bottom(20).build();
    let live_b = widgets::icon_label_button("camera-video-symbolic", t("Live"), &["chip"]);
    let still_b = widgets::icon_label_button("camera-photo-symbolic", t("Picture"), &["chip"]);
    let details = widgets::icon_label_button("dialog-information-symbolic", t("Details"), &["chip"]);
    controls.append(&live_b);
    controls.append(&still_b);
    controls.append(&details);
    body.append(&controls);
    let (page, _) = widgets::page(&name, Some(id), &body);
    let guard: Rc<RefCell<Option<rt::TaskGuard>>> = Rc::new(RefCell::new(None));
    let start_live = {
        let (pic, spinner, error, guard, id) = (pic.clone(), spinner.clone(), error.clone(), guard.clone(), id.to_string());
        move || {
            let Some(session) = live::active().map(|c| c.session()) else { return };
            spinner.set_visible(true);
            error.set_visible(false);
            let id = id.clone();
            let (tx, rx) = async_channel::bounded::<Result<Vec<u8>, String>>(2);
            let h = rt::rt().spawn(async move {
                match api::ha::camera_stream(&session, &id).await {
                    Ok(s) => {
                        futures_util::pin_mut!(s);
                        use futures_util::StreamExt;
                        while let Some(frame) = s.next().await {
                            if tx.send(Ok(frame)).await.is_err() {
                                return;
                            }
                        }
                        let _ = tx.send(Err(t("The stream ended.").to_string())).await;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.message())).await;
                    }
                }
            });
            guard.replace(Some(rt::TaskGuard::from_handle(h)));
            let (pic, spinner, error) = (pic.clone(), spinner.clone(), error.clone());
            rt::spawn_local(async move {
                while let Ok(m) = rx.recv().await {
                    match m {
                        Ok(frame) => {
                            if let Some(tx) = texture(frame) {
                                spinner.set_visible(false);
                                pic.set_paintable(Some(&tx));
                            }
                        }
                        Err(e) => {
                            spinner.set_visible(false);
                            error.set_label(&e);
                            error.set_visible(true);
                        }
                    }
                }
            });
        }
    };
    let still = {
        let (pic, spinner, error, guard, id) = (pic.clone(), spinner.clone(), error.clone(), guard.clone(), id.to_string());
        move || {
            guard.replace(None);
            let Some(session) = live::active().map(|c| c.session()) else { return };
            spinner.set_visible(true);
            error.set_visible(false);
            let (pic, spinner, error, id) = (pic.clone(), spinner.clone(), error.clone(), id.clone());
            rt::spawn_local(async move {
                let r = rt::run(async move { api::ha::camera_image(&session, &id).await }).await;
                spinner.set_visible(false);
                match r.map(texture) {
                    Ok(Some(tx)) => pic.set_paintable(Some(&tx)),
                    Ok(None) => {
                        error.set_label(t("Couldn't show the picture."));
                        error.set_visible(true);
                    }
                    Err(e) => {
                        error.set_label(&e.message());
                        error.set_visible(true);
                    }
                }
            });
        }
    };
    {
        let s = start_live.clone();
        live_b.connect_clicked(move |_| s());
    }
    {
        let s = still.clone();
        still_b.connect_clicked(move |_| s());
    }
    {
        let (w, id) = (win.clone(), id.to_string());
        details.connect_clicked(move |_| crate::ui::detail::open(&w, &id));
    }
    {
        let guard = guard.clone();
        page.connect_hidden(move |_| {
            guard.replace(None);
        });
    }
    {
        let s = start_live.clone();
        page.connect_shown(move |_| s());
    }
    win.push(&page);
}
