// SPDX-License-Identifier: GPL-3.0-only
//! Keys kept in the keyring (gnome-keyring through org.freedesktop.secrets), the Linux
//! stand-in for the Android Keystore: the credentials key that seals saved access and refresh
//! tokens and mobile app registrations, and the app lock's pepper and fingerprint keys.
//! A test instance (HOMECTRL_TEST=1) uses its own items (application com.vknxworks.HomeCtrl.Test).
//! Each is 32 random bytes, made the first time and never replaced.

use std::collections::HashMap;
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine;
use rand::RngCore;

static CACHE: Mutex<Option<HashMap<&'static str, [u8; 32]>>> = Mutex::new(None);

pub const CREDENTIALS: &str = "credentials-key";
pub const LOCK_PEPPER: &str = "lock-pepper";
pub const LOCK_BIOMETRIC: &str = "lock-biometric";

fn attrs(kind: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", crate::app_id()), ("kind", kind)])
}

fn label(kind: &str) -> String {
    format!("{} {kind}", if crate::test_mode() { "HomeCtrl (test)" } else { "HomeCtrl" })
}

async fn keyring() -> Option<oo7::Keyring> {
    let kr = oo7::Keyring::new().await.ok()?;
    let _ = kr.unlock().await;
    Some(kr)
}

/// How long a keyring call may take: a keyring that never answers (a stuck unlock prompt, no
/// secret service) must not hang the window.
const WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Runs `fut` to completion from any thread (the GTK main thread or a Tokio worker), giving up
/// (None) after [WAIT].
fn block<T: Send + 'static>(fut: impl std::future::Future<Output = Option<T>> + Send + 'static) -> Option<T> {
    let fut = async move { tokio::time::timeout(WAIT, fut).await.ok().flatten() };
    if tokio::runtime::Handle::try_current().is_ok() {
        // A runtime of its own: the shared one may have every worker waiting on the keyring.
        std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime").block_on(fut)).join().expect("keyring thread")
    } else {
        crate::rt::rt().block_on(fut)
    }
}

static GETTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The key `kind`, made (and stored) the first time when `create`. None when the keyring can't be used.
pub fn get(kind: &'static str, create: bool) -> Option<[u8; 32]> {
    // One lookup at a time: two stores loading at once must not each make (and store) a key.
    let _one_at_a_time = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(kind).copied())) {
        return Some(k);
    }
    crate::debug(&format!("keys: asking the keyring for {kind}"));
    let key = block(async move {
        let kr = keyring().await?;
        crate::debug("keys: keyring open");
        if let Ok(items) = kr.search_items(&attrs(kind)).await
            && let Some(item) = items.first()
                && let Ok(s) = item.secret().await {
                    let b = base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).ok()?;
                    if b.len() == 32 {
                        let mut k = [0u8; 32];
                        k.copy_from_slice(&b);
                        return Some(k);
                    }
                }
        if !create {
            return None;
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        let v = base64::engine::general_purpose::STANDARD.encode(k);
        kr.create_item(&label(kind), &attrs(kind), v.into_bytes(), true).await.ok()?;
        Some(k)
    })?;
    crate::debug("keys: got it");
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new).insert(kind, key);
    }
    Some(key)
}

/// Deletes the key `kind` (turning the app lock off, fingerprint unlock off).
pub fn delete(kind: &'static str) {
    if let Ok(mut c) = CACHE.lock()
        && let Some(m) = c.as_mut() {
            m.remove(kind);
        }
    block(async move {
        if let Some(kr) = keyring().await {
            let _ = kr.delete(&attrs(kind)).await;
        }
        Some(())
    });
}

/// AES-256-GCM with a random 12-byte nonce in front.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = iv.to_vec();
    out.extend(cipher.encrypt(aes_gcm::Nonce::from_slice(&iv), plain).expect("encrypt"));
    out
}

pub fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 12 + 16 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(aes_gcm::Nonce::from_slice(&data[..12]), &data[12..]).ok()
}

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// A saved secret, encrypted with the credentials key ("" stays "").
pub fn encrypt_secret(plain: &str) -> anyhow::Result<String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let key = get(CREDENTIALS, true).ok_or_else(|| anyhow::anyhow!("{}", crate::i18n::t("Couldn't open the keyring to keep your sign-in safe.")))?;
    Ok(b64(&seal(&key, plain.as_bytes())))
}

/// The saved secret; "" when it can't be decrypted.
pub fn decrypt_secret(enc: &str) -> String {
    if enc.is_empty() {
        return String::new();
    }
    let Some(key) = get(CREDENTIALS, false) else { return String::new() };
    unb64(enc).and_then(|d| open(&key, &d)).and_then(|p| String::from_utf8(p).ok()).unwrap_or_default()
}
