// SPDX-License-Identifier: GPL-3.0-only
pub mod calm;
pub mod inview;
pub mod room;
pub mod fit;
pub mod unreadable;
pub mod cover;
pub mod lock;
pub mod release;
pub mod server;
pub mod settings;
pub mod shell;
pub mod signin;
#[cfg(feature = "testhooks")]
pub mod soak;
pub mod touchtext;
pub mod util;
// Shared with the other Ctrl apps.
#[allow(dead_code)]
pub mod widgets;
pub mod window;
pub mod you;

use window::Window;

/// Opens what a notification, a desktop action, a homectrl:// link or HOMECTRL_PAGE points at:
/// a screen of HomeCtrl ("you", "settings", "server[/<id>]", "add-server", "signin", "app-lock")
/// or, inside Home Assistant's pages, "entity/<id>", "dashboard/<url_path>[/<view>]",
/// "notifications", "energy", "history", … (`crate::web::target`).
pub fn open_target(win: &Window, target: &str) {
    if crate::data::lock::enabled() && !crate::data::lock::is_open() {
        lock::open_after_unlock(target);
        return;
    }
    use crate::web::Target;
    let Some(t) = crate::web::target(target) else { return };
    match t {
        Target::Native(screen) => match screen.as_str() {
            "settings" => settings::open(win),
            "add-server" => signin::open(win, if target.trim_matches('/') == "signin" { crate::data::servers::active().map(|s| s.id) } else { None }.as_deref()),
            "app-lock" => lock::pin_request(win, lock::Request::Enable, || {}),
            s if s.starts_with("server/") => server::open(win, s.trim_start_matches("server/")),
            _ => you::open(win),
        },
        t => {
            // A notification names its server ("notifications/<id>"): that server's pages open.
            if t == Target::Notifications
                && let Some((_, sid)) = target.trim_matches('/').split_once('/')
                && crate::data::servers::get(sid).is_some()
                && crate::data::servers::active().is_none_or(|a| a.id != sid)
            {
                crate::data::servers::set_active(sid);
            }
            win.nav().pop_to_tag("home");
            shell::open(t);
        }
    }
}
