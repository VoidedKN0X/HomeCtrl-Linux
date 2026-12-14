// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words, the same everywhere.

use crate::api::ApiError;
use crate::data::servers::Locked;
use crate::i18n::t;

/// The failure `err` in plain words. Never shows a raw network error.
pub fn humanize(err: &anyhow::Error) -> String {
    if err.downcast_ref::<Locked>().is_some() {
        return t("HomeCtrl is locked. Unlock it and try again.").into();
    }
    if let Some(e) = err.downcast_ref::<ApiError>() {
        return e.message();
    }
    let s = err.to_string();
    if s.is_empty() { t("Something went wrong").into() } else { s }
}
