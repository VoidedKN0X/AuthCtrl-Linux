// SPDX-License-Identifier: GPL-3.0-only
//! AuthCtrl's core, without the GTK app around it: one-time codes, the Aegis vault format, the
//! importers and exporters, icon packs. Ported from the Android app's `core` package with its
//! unit tests.

pub mod aegis;
pub mod argon2;
pub mod arrange;
pub mod codec;
pub mod crypto;
pub mod iconpacks;
pub mod importers;
pub mod json;
pub mod migration;
pub mod otp;
pub mod qr;
pub mod uri;
pub mod zip;

/// A secret, file or link that can't be read, or settings that can't make a code.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatError(pub String);

impl FormatError {
    pub fn new(msg: impl Into<String>) -> FormatError {
        FormatError(msg.into())
    }
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FormatError {}

#[cfg(test)]
mod format_tests;
