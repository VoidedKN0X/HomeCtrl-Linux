// SPDX-License-Identifier: GPL-3.0-only
//! Welcome and signing in: the server's local and remote addresses, then signing in through the
//! browser (Home Assistant's own login page, which also handles two-factor codes) or with a
//! long-lived access token. A self-signed certificate is only trusted after you confirm its
//! fingerprint.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::{self, ApiError, Session};
use crate::data::servers::{self, Server, Tokens};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

/// The first screen when no server is set up.
pub fn welcome(win: &Window) -> adw::NavigationPage {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 18);
    col.set_margin_start(24);
    col.set_margin_end(24);
    col.set_margin_top(48);
    col.set_margin_bottom(32);
    col.set_valign(gtk::Align::Center);
    let icon = gtk::Image::builder().icon_name(crate::APP_ICON).pixel_size(96).halign(gtk::Align::Start).build();
    col.append(&icon);
    col.append(&widgets::section("VKNXWORKS · CTRL"));
    col.append(&widgets::label(t("Your home, in your hand"), &["welcome-title"]));
    col.append(&widgets::label(t("HomeCtrl shows your Home Assistant exactly as it is: every dashboard and card, settings, add-ons and automations. Around it you get an encrypted sign-in, an app lock and your notifications."), &["dim-label"]));
    let add = widgets::strong_button(t("Add Home Assistant server"));
    add.set_margin_top(12);
    let w = win.clone();
    add.connect_clicked(move |_| open(&w, None));
    col.append(&add);
    col.append(&widgets::label(t("Nothing leaves this phone except to your own server. Your sign-in is kept encrypted in the keyring."), &["meta"]));
    let tv = adw::ToolbarView::new();
    let h = adw::HeaderBar::new();
    h.set_show_title(false);
    h.pack_start(&widgets::wordmark());
    tv.add_top_bar(&h);
    tv.set_content(Some(&widgets::scroll(&col)));
    adw::NavigationPage::builder().title("HomeCtrl").tag("home").child(&tv).build()
}

/// Normalises a typed address: adds http:// or https:// and drops a trailing slash.
pub fn normalise(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let with_scheme = if s.contains("://") { s.to_string() } else if s.ends_with(".ui.nabu.casa") || !s.contains(':') && s.contains('.') && !s.ends_with(".local") && s.parse::<std::net::IpAddr>().is_err() && !s.split('.').all(|p| p.parse::<u8>().is_ok()) {
        format!("https://{s}")
    } else if s.contains(':') {
        format!("http://{s}")
    } else {
        format!("http://{s}:8123")
    };
    let u = url::Url::parse(&with_scheme).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return None;
    }
    Some(u.as_str().trim_end_matches('/').to_string())
}

/// Asks whether to trust a self-signed certificate. `on` gets the fingerprint when trusted.
fn trust_dialog(win: &Window, info: &api::tls::CertInfo, on: impl Fn(Option<String>) + 'static) {
    let d = adw::AlertDialog::new(Some(t("Trust this certificate?")), Some(&f("{host} uses a certificate this phone doesn't trust. Only trust it if it's your own server and the fingerprint matches the one on your server.", &[("host", &info.host)])));
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if !info.subject.is_empty() {
        b.append(&widgets::label(&info.subject, &["meta"]));
    }
    b.append(&widgets::section(t("SHA-256 fingerprint")));
    let fp = gtk::Label::builder().label(api::tls::pretty(&info.sha256)).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).selectable(true).xalign(0.0).css_classes(["fingerprint"]).build();
    b.append(&fp);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("trust", t("Trust"))]);
    d.set_response_appearance("trust", adw::ResponseAppearance::Destructive);
    d.set_close_response("cancel");
    let sha = info.sha256.clone();
    d.connect_response(None, move |_, r| {
        on(if r == "trust" { Some(sha.clone()) } else { None });
    });
    d.present(Some(win.widget()));
}

/// Finds the server, asking to trust its certificate when needed. Returns the session.
async fn reach(win: &Window, draft: Rc<RefCell<Server>>) -> Result<Rc<Session>, ApiError> {
    for _ in 0..3 {
        let probe = {
            let srv = draft.borrow().clone();
            rt::run(async move {
                let s = Session::new(srv, None, false);
                s.connect().await.map(|u| (u, s))
            })
            .await
        };
        match probe {
            Ok((_, s)) => return Ok(Rc::new(s)),
            Err(ApiError::UntrustedCertificate) | Err(ApiError::PinMismatch) => {
                // Which address failed: the first https one without a pin.
                let urls = draft.borrow().urls();
                let mut asked = false;
                for u in urls.iter().filter(|u| u.starts_with("https://")) {
                    let u2 = u.clone();
                    let info = rt::run(async move { tokio::task::spawn_blocking(move || api::tls::fetch_cert(&u2)).await.map_err(|e| anyhow::anyhow!("{e}")).and_then(|r| r) }).await;
                    let Ok(info) = info else { continue };
                    let key = api::pin_key(&url::Url::parse(u).expect("url"));
                    if draft.borrow().pins.get(&key) == Some(&info.sha256) {
                        continue;
                    }
                    let (tx, rx) = async_channel::bounded::<Option<String>>(1);
                    trust_dialog(win, &info, move |sha| {
                        let _ = tx.try_send(sha);
                    });
                    let got = rx.recv().await.ok().flatten();
                    match got {
                        Some(sha) => {
                            draft.borrow_mut().pins.insert(key, sha);
                            asked = true;
                        }
                        None => return Err(ApiError::UntrustedCertificate),
                    }
                    break;
                }
                if !asked {
                    return Err(ApiError::UntrustedCertificate);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(ApiError::UntrustedCertificate)
}

/// The sign-in screen; for `existing` server id to sign in again (keeping its settings).
pub fn open(win: &Window, existing: Option<&str>) {
    let old = existing.and_then(servers::get);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&widgets::page_title(if old.is_some() { t("Sign in again") } else { t("Add server") }));
    let g = widgets::Group::new(Some(t("Addresses"))).with_footer(t("HomeCtrl tries the local address first and uses the remote one when it can't be reached. One of them is enough."));
    let local = widgets::entry_row(t("Local address"), old.as_ref().map(|s| s.internal_url.as_str()).unwrap_or(""));
    local.set_input_purpose(gtk::InputPurpose::Url);
    let remote = widgets::entry_row(t("Remote address"), old.as_ref().map(|s| s.external_url.as_str()).unwrap_or(""));
    remote.set_input_purpose(gtk::InputPurpose::Url);
    g.add(&local);
    g.add(&remote);
    col.append(&g.root);
    let hint = widgets::label(t("For example http://homeassistant.local:8123 at home and https://ha.example.com from anywhere."), &["meta"]);
    hint.set_margin_start(32);
    hint.set_margin_end(32);
    hint.set_margin_top(6);
    col.append(&hint);
    let status = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).visible(false).css_classes(["banner"]).build();
    col.append(&status);
    let actions = gtk::Box::new(gtk::Orientation::Vertical, 10);
    actions.set_margin_start(16);
    actions.set_margin_end(16);
    actions.set_margin_top(18);
    let browser = widgets::strong_button(t("Sign in"));
    actions.append(&browser);
    let token_g = widgets::Group::new(Some(t("Long-lived access token"))).with_footer(t("Make one in Home Assistant: your profile › Security › Long-lived access tokens."));
    let token = adw::PasswordEntryRow::builder().title(t("Access token")).build();
    token_g.add(&token);
    token_g.root.add_css_class("flush-group");
    token_g.set_visible(false);
    let token_b = widgets::secondary_button(t("Use an access token instead"));
    actions.append(&token_b);
    actions.append(&token_g.root);
    let token_go = widgets::strong_button(t("Sign in with the token"));
    token_go.set_visible(false);
    actions.append(&token_go);
    let cancel = widgets::secondary_button(t("Cancel"));
    cancel.set_visible(false);
    actions.append(&cancel);
    col.append(&actions);
    let (page, _) = widgets::page(t("Home Assistant"), None, &widgets::scroll(&col));
    {
        let (token_g, token_go, token_b) = (token_g.clone(), token_go.clone(), token_b.clone());
        token_b.clone().connect_clicked(move |_| {
            token_g.set_visible(true);
            token_go.set_visible(true);
            token_b.set_visible(false);
        });
    }
    let flow_guard: Rc<RefCell<Option<rt::TaskGuard>>> = Rc::new(RefCell::new(None));
    let show = {
        let status = status.clone();
        move |text: &str, kind: &str| {
            for k in ["error", "info", "warning"] {
                status.remove_css_class(k);
            }
            status.add_css_class(kind);
            status.set_label(text);
            status.set_visible(!text.is_empty());
        }
    };
    let busy = {
        let (browser, token_go, token_b, cancel, local, remote) = (browser.clone(), token_go.clone(), token_b.clone(), cancel.clone(), local.clone(), remote.clone());
        move |on: bool, cancellable: bool| {
            browser.set_sensitive(!on);
            token_go.set_sensitive(!on);
            token_b.set_sensitive(!on);
            local.set_sensitive(!on);
            remote.set_sensitive(!on);
            cancel.set_visible(on && cancellable);
        }
    };
    {
        let (flow_guard, busy, show) = (flow_guard.clone(), busy.clone(), show.clone());
        cancel.connect_clicked(move |_| {
            flow_guard.replace(None);
            busy(false, false);
            show("", "info");
        });
    }
    {
        let flow_guard = flow_guard.clone();
        page.connect_hidden(move |_| {
            flow_guard.replace(None);
        });
    }
    // Builds the server from the fields; None (with a message) when they don't make sense.
    let draft_of = {
        let (local, remote, show, old) = (local.clone(), remote.clone(), show.clone(), old.clone());
        move || -> Option<Server> {
            let (l, r) = (local.text(), remote.text());
            let ln = normalise(&l);
            let rn = normalise(&r);
            if l.trim().is_empty() && r.trim().is_empty() {
                show(t("Enter the address of your Home Assistant server."), "error");
                return None;
            }
            if !l.trim().is_empty() && ln.is_none() || !r.trim().is_empty() && rn.is_none() {
                show(t("That doesn't look like an address. Try http://homeassistant.local:8123"), "error");
                return None;
            }
            // Plain HTTP only reaches a server on your own network (N1): on a public address the sign-in
            // would cross the internet readable. An address this server already had keeps working.
            let had = |u: &str| old.as_ref().is_some_and(|o| o.internal_url == u || o.external_url == u);
            if [&ln, &rn].into_iter().flatten().any(|u| u.starts_with("http://") && !crate::data::guard::plain_http_ok(u) && !had(u)) {
                show(t("An http:// address only works on your home network (like http://homeassistant.local:8123). For an address on the internet use https://, or your sign-in would travel unencrypted."), "error");
                return None;
            }
            let mut s = old.clone().unwrap_or_else(|| Server { id: uuid::Uuid::new_v4().to_string(), sensor_interval_min: 15, ..Default::default() });
            s.internal_url = ln.unwrap_or_default();
            s.external_url = rn.unwrap_or_default();
            Some(s)
        }
    };
    // Saves the signed-in server and shows it.
    let finish = {
        let (w, show, busy) = (win.clone(), show.clone(), busy.clone());
        move |draft: Server, tokens: Tokens, session: Rc<Session>| {
            let (w, show, busy) = (w.clone(), show.clone(), busy.clone());
            busy(true, false);
            show(t("Signing in…"), "info");
            rt::spawn_local(async move {
                let s2 = session.clone();
                let cfg = {
                    let srv = s2.server();
                    let tk = tokens.clone();
                    rt::run(async move {
                        let s = Session::new(srv, Some(tk), false);
                        api::ha::config(&s).await
                    })
                    .await
                };
                match cfg {
                    Ok(cfg) => {
                        let mut s = draft.clone();
                        if s.name.is_empty() {
                            s.name = cfg["location_name"].as_str().unwrap_or("").to_string();
                        }
                        s.ha_version = cfg["version"].as_str().unwrap_or("").to_string();
                        // A new sign-in starts without the old session's leftovers. Sealed first: when the
                        // keyring doesn't work, a server that was already here stays as it is.
                        let (s2, tk) = (s.clone(), tokens.clone());
                        let sealed = rt::run(async move { tokio::task::spawn_blocking(move || servers::seal_tokens(&s2, &tk)).await.map_err(|e| anyhow::anyhow!("{e}")).and_then(|r| r) }).await;
                        busy(false, false);
                        match sealed {
                            Ok(v) => s.secret = v,
                            Err(e) => {
                                show(&crate::ui::util::humanize(&e), "error");
                                return;
                            }
                        }
                        if !servers::save_signed_in(&s) {
                            show(t("Couldn't save your sign-in. Is the phone's storage full?"), "error");
                            return;
                        }
                        servers::reload();
                        servers::set_active(&s.id);
                        crate::api::forget_sessions();
                        crate::live::restart_all();
                        // A new sign-in starts with clean pages (it may be another user).
                        crate::ui::shell::forget(&s.id);
                        crate::ui::shell::use_active();
                        crate::app::background_changed();
                        w.toast(&f("Signed in to {name}", &[("name", &s.title())]));
                        w.nav().pop_to_tag("home");
                    }
                    Err(e) => {
                        busy(false, false);
                        show(&e.message(), "error");
                    }
                }
            });
        }
    };
    {
        let (w, draft_of, show, busy, finish) = (win.clone(), draft_of.clone(), show.clone(), busy.clone(), finish.clone());
        browser.connect_clicked(move |_| {
            let Some(draft) = draft_of() else { return };
            busy(true, true);
            show(t("Looking for your server…"), "info");
            let (w, show, busy, finish) = (w.clone(), show.clone(), busy.clone(), finish.clone());
            let draft = Rc::new(RefCell::new(draft));
            rt::spawn_local(async move {
                let session = match reach(&w, draft.clone()).await {
                    Ok(s) => s,
                    Err(e) => {
                        busy(false, false);
                        show(&e.message(), "error");
                        return;
                    }
                };
                let Some(base) = session.current_base() else { return };
                show("", "info");
                // Home Assistant's own sign-in page, inside HomeCtrl; it comes back with a code.
                let (tx, rx) = async_channel::bounded::<Result<String, String>>(1);
                let srv = draft.borrow().clone();
                web_sign_in(&w, &srv, base.as_str().trim_end_matches('/'), tx);
                let code = match rx.recv().await {
                    Ok(Ok(c)) => c,
                    Ok(Err(e)) => {
                        busy(false, false);
                        show(&e, if e.is_empty() { "info" } else { "error" });
                        return;
                    }
                    Err(_) => {
                        busy(false, false);
                        return;
                    }
                };
                show(t("Signing in…"), "info");
                let mut d = draft.borrow().clone();
                d.auth = "oauth".into();
                d.client_id = crate::web::CLIENT_ID.to_string();
                let client_id = d.client_id.clone();
                let srv = d.clone();
                let tokens = rt::run(async move {
                    let s = Session::new(srv, None, false);
                    s.connect().await?;
                    api::ha::exchange_code(&s, &code, &client_id).await
                })
                .await;
                busy(false, false);
                match tokens {
                    Ok(tk) => finish(d, tk, session),
                    Err(e) => show(&e.message(), "error"),
                }
            });
        });
    }
    {
        let (w, draft_of, show, busy, token, finish) = (win.clone(), draft_of.clone(), show.clone(), busy.clone(), token.clone(), finish.clone());
        token_go.connect_clicked(move |_| {
            let Some(draft) = draft_of() else { return };
            let tk = token.text().trim().to_string();
            if tk.len() < 20 {
                show(t("Paste the long-lived access token you made in Home Assistant."), "error");
                return;
            }
            busy(true, false);
            show(t("Looking for your server…"), "info");
            let (w, show, busy, finish) = (w.clone(), show.clone(), busy.clone(), finish.clone());
            let draft = Rc::new(RefCell::new(draft));
            rt::spawn_local(async move {
                let session = match reach(&w, draft.clone()).await {
                    Ok(s) => s,
                    Err(e) => {
                        busy(false, false);
                        show(&e.message(), "error");
                        return;
                    }
                };
                let mut d = draft.borrow().clone();
                d.auth = "token".into();
                d.client_id.clear();
                busy(false, false);
                finish(d, Tokens { access_token: tk, refresh_token: String::new(), expires_at: 0 }, session);
            });
        });
    }
    win.push(&page);
}

/// Home Assistant's own sign-in page for `server` at `base`, inside HomeCtrl (password, two-factor
/// codes, whatever the server asks). Only the server's addresses load; when it comes back with
/// the code, `done` gets it and that address is never loaded. Nothing the page stored is kept (the
/// web view's session lives in memory only). Leaving the page sends an empty error.
fn web_sign_in(win: &Window, server: &Server, base: &str, done: async_channel::Sender<Result<String, String>>) {
    use webkit6::prelude::*;
    let origins = crate::web::origins(server);
    let state = hex::encode(rand::random::<[u8; 16]>());
    let session = webkit6::NetworkSession::new_ephemeral();
    session.set_tls_errors_policy(webkit6::TLSErrorsPolicy::Fail);
    let settings = webkit6::Settings::new();
    settings.set_enable_developer_extras(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_allow_file_access_from_file_urls(false);
    settings.set_allow_universal_access_from_file_urls(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    let view = webkit6::WebView::builder().network_session(&session).settings(&settings).hexpand(true).vexpand(true).build();
    let (page, _) = widgets::page(t("Sign in to Home Assistant"), None, &view);
    let finished = Rc::new(std::cell::Cell::new(false));
    // The code, or the reason it didn't work; once.
    let finish = {
        let (finished, done, w, page) = (finished.clone(), done.clone(), win.clone(), page.clone());
        move |r: Result<String, String>| {
            if finished.replace(true) {
                return;
            }
            let _ = done.try_send(r);
            if w.nav().visible_page().as_ref() == Some(&page) {
                w.pop();
            }
        }
    };
    {
        let (origins, state, finish) = (origins.clone(), state.clone(), finish.clone());
        view.connect_decide_policy(move |_, decision, kind| {
            if !matches!(kind, webkit6::PolicyDecisionType::NavigationAction | webkit6::PolicyDecisionType::NewWindowAction) {
                return false;
            }
            let Some(uri) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()).and_then(|a| a.request()).and_then(|r| r.uri()) else { return false };
            match crate::web::main(&uri, &origins) {
                crate::web::Main::Server if kind == webkit6::PolicyDecisionType::NavigationAction => false,
                crate::web::Main::Callback => {
                    decision.ignore();
                    finish(crate::web::callback_code(&uri, &state).ok_or_else(|| t("Signing in didn't work. Try again in HomeCtrl.").to_string()));
                    true
                }
                // The sign-in page stays on the server: its links to other websites aren't followed here.
                _ => {
                    decision.ignore();
                    true
                }
            }
        });
    }
    {
        let (pins, session, finish) = (server.pins.clone(), session.clone(), finish.clone());
        view.connect_load_failed_with_tls_errors(move |v, uri, cert, _| {
            let Ok(u) = url::Url::parse(uri) else { return true };
            let der = cert.certificate().map(|b| b.to_vec()).unwrap_or_default();
            let ok = pins.get(&api::pin_key(&u)).is_some_and(|p| !der.is_empty() && api::tls::sha256(&der).eq_ignore_ascii_case(p));
            if ok && let Some(host) = u.host_str() {
                session.allow_tls_certificate_for_host(cert, host);
                v.load_uri(uri);
            } else {
                finish(Err(api::ApiError::UntrustedCertificate.message()));
            }
            true
        });
    }
    {
        let finish = finish.clone();
        view.connect_load_failed(move |_, _, _, err| {
            if !err.matches(webkit6::NetworkError::Cancelled) && !err.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange) {
                finish(Err(err.message().to_string()));
            }
            true
        });
    }
    view.connect_permission_request(|_, r| {
        r.deny();
        true
    });
    view.connect_context_menu(|_, _, _| true);
    {
        let (finished, done) = (finished.clone(), done.clone());
        page.connect_hidden(move |_| {
            if !finished.replace(true) {
                let _ = done.try_send(Err(String::new()));
            }
        });
    }
    view.load_uri(&crate::web::authorize_url(base, &state));
    win.push(&page);
}
