// SPDX-License-Identifier: GPL-3.0-only
//! "Forgot PIN?": everything behind the lock goes first, the app lock last.
//!
//! That a reset has started is written down first, in a file that survives HomeCtrl being killed, and
//! HomeCtrl starts again: nothing of the old run (open connections, Home Assistant's page, copies in
//! memory) can write anything back. The erasing happens at that start, before a window shows, and is
//! done again at the next one if it was cut off. The lock is only taken off when everything is gone.
//! Only HomeCtrl's own folders and keyring items are touched; Home Assistant itself isn't.
//! Signing out at the servers is tried first; where that fails (the sign-in is sealed with the PIN)
//! everything here still goes, and HomeCtrl says so ([take_notice]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::data::{guard, keys, lock, prefs, servers};

/// A server couldn't be told; said once in the window.
static NOTICE: AtomicBool = AtomicBool::new(false);
/// The last try left something behind (the lock screen says so).
static FAILED: AtomicBool = AtomicBool::new(false);
/// What the marker says once every server ended its sign-in.
const SIGNED_OUT: &[u8] = b"signed out";
const MARKER: &str = "reset-started";

fn marker() -> PathBuf {
    prefs::dir().join(MARKER)
}

/// Makes a new or removed file in [dir] survive a power cut.
fn sync_dir(dir: &Path) {
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Test builds: CTRL_TEST_RESET_KILL=<step> ends the app at that step, with no chance to tidy up.
fn test_kill(step: &str) {
    if crate::hook!("CTRL_TEST_RESET_KILL").as_deref() == Ok(step) {
        std::process::abort();
    }
}

/// Ends the sign-in at every server whose sign-in can be read without the PIN. True when nothing is
/// left valid there.
async fn sign_out_everywhere() -> bool {
    let list = servers::list();
    // (A server missing from a damaged list can't be told.)
    let mut all = crate::intact::complete(&servers::path());
    for s in list {
        match servers::tokens(&s.id) {
            Ok(t) if !t.refresh_token.is_empty() => {
                let Some(session) = crate::api::session(&s.id) else {
                    all = false;
                    continue;
                };
                all &= session.connect().await.is_ok() && crate::api::ha::revoke(&session, &t.refresh_token).await;
            }
            // (An access token made by hand is only ended in Home Assistant itself.)
            Ok(t) => all &= t.access_token.is_empty(),
            Err(_) => all = false,
        }
    }
    all
}

/// Writes down that everything has to go, and starts HomeCtrl again to do it. Only returns when
/// that didn't work; nothing has changed then.
pub async fn start() {
    if guard::write_private(&marker(), b"1").is_err() {
        return;
    }
    sync_dir(&prefs::dir());
    let out = crate::rt::run(async { tokio::time::timeout(std::time::Duration::from_secs(10), sign_out_everywhere()).await }).await;
    if matches!(out, Ok(true)) {
        let _ = guard::write_private(&marker(), SIGNED_OUT);
    }
    test_kill("started");
    use std::os::unix::process::CommandExt;
    let _ = std::process::Command::new(crate::exe_path()).exec();
    let _ = std::fs::remove_file(marker());
}

/// The right PIN (or finger) was given after all: what's left stays.
pub fn cancel() {
    if marker().exists() {
        let _ = std::fs::remove_file(marker());
    }
    FAILED.store(false, Ordering::SeqCst);
}

/// True once after a reset that couldn't sign out at every server.
pub fn take_notice() -> bool {
    NOTICE.swap(false, Ordering::SeqCst)
}

pub fn failed() -> bool {
    FAILED.load(Ordering::SeqCst)
}

/// At the start, before anything else: finishes a reset that was started. Without one, nothing.
pub fn finish() {
    let Ok(said) = std::fs::read(marker()) else { return };
    end_children();
    if !erase() {
        FAILED.store(true, Ordering::SeqCst);
        return;
    }
    test_kill("erased");
    if !lock::disable() {
        FAILED.store(true, Ordering::SeqCst);
        return;
    }
    // ([erase] saw that they can go. The lock is off, and nothing of yours is left but these.)
    let _ = std::fs::remove_file(prefs::path());
    crate::intact::forget(&prefs::dir());
    NOTICE.store(said != SIGNED_OUT, Ordering::SeqCst);
    test_kill("unlocked");
    let _ = std::fs::remove_file(marker());
    sync_dir(&prefs::dir());
}

unsafe extern "C" {
    fn kill(pid: std::ffi::c_int, sig: std::ffi::c_int) -> std::ffi::c_int;
    fn waitpid(pid: std::ffi::c_int, status: *mut std::ffi::c_int, options: std::ffi::c_int) -> std::ffi::c_int;
}

/// The old run's own helper processes (the web view's) are still this process's children after it
/// started itself again, and could write while they close: they end first.
fn end_children() {
    let me = std::process::id();
    let Ok(rd) = std::fs::read_dir("/proc") else { return };
    for pid in rd.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<i32>().ok())) {
        if parent_of(&std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default()) == Some(me) {
            unsafe {
                kill(pid, 9);
                waitpid(pid, std::ptr::null_mut(), 0);
            }
        }
    }
}

/// The parent in a line of /proc/<pid>/stat: "12 (a name) S 7 …" gives 7.
fn parent_of(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// Whether the settings can go too, which happens last: a folder or phone that takes no writing is found out
/// while the lock is still on.
fn can_go(file: &Path) -> bool {
    match std::fs::read(file) {
        Ok(b) => crate::intact::write(file, &b).is_ok(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Deletes what is in [dir] except [keep]. True when nothing else is left.
fn empty(dir: &Path, keep: &[&str]) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return !dir.exists() };
    let mut ok = true;
    for e in rd.flatten() {
        if keep.iter().any(|k| e.file_name() == *k) {
            continue;
        }
        // (A link is removed itself, not what it points to.)
        let r = if e.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
        ok &= r.is_ok();
    }
    sync_dir(dir);
    ok
}

/// The servers and their sign-in, what Home Assistant's pages stored, which notifications were shown,
/// and the background start. The lock's own state stays until all of it is gone (the settings go after
/// that).
fn erase() -> bool {
    let data = gtk::glib::user_data_dir().join(prefs::folder());
    let autostart = crate::notify::autostart_file();
    let ok = can_go(&prefs::path()) & empty(&prefs::dir(), &["lock.json", "lock.json.copy", "lock.json.tries", "lock.json.writer", "settings.json", MARKER]) & empty(&data, &[]) & empty(&prefs::cache_dir(), &[]) & (std::fs::remove_file(&autostart).is_ok() || !autostart.exists());
    if ok {
        keys::delete(keys::CREDENTIALS);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empties_but_keeps() {
        let d = std::env::temp_dir().join(format!("homectrl-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("own/web/x-1/data")).unwrap();
        std::fs::create_dir_all(d.join("other")).unwrap();
        for f in ["own/lock.json", "own/web/x-1/data/a.bin", "own/servers.json", "other/kept.txt"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        std::os::unix::fs::symlink(d.join("other"), d.join("own/link")).unwrap();
        assert!(empty(&d.join("own"), &["lock.json"]));
        assert_eq!(std::fs::read_dir(d.join("own")).unwrap().count(), 1);
        assert!(d.join("other/kept.txt").exists(), "what a link points to stays");
        assert!(empty(&d.join("not-there"), &[]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_that_cant_go_keep_the_lock() {
        let d = std::env::temp_dir().join(format!("homectrl-can-go-{}", std::process::id()));
        std::fs::create_dir_all(d.join("folder.json")).unwrap();
        std::fs::write(d.join("settings.json"), "{}").unwrap();
        assert!(can_go(&d.join("settings.json")) && can_go(&d.join("none.json")));
        assert!(!can_go(&d.join("folder.json")), "what can't be read or written can't be promised to go");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parents() {
        assert_eq!(parent_of("12 (WebKitNetwork) S 7 12 12 0"), Some(7));
        assert_eq!(parent_of("12 (odd) name) R 8 1"), Some(8));
        assert_eq!(parent_of(""), None);
    }
}
