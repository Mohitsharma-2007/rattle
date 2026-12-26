// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What the provider says about a person: their name and their email address.
//!
//! Owns: reading the standard claims (OpenID Connect Core 1.0, section 5.1) and joining those of the ID token with
//! those of the userinfo answer.
//! Never absorbs: the request for that answer, and who the person is: that is the ID token's subject.

use json::Value;

/// A name and an email address, each `None` when the provider does not tell it: the person said no, the scope did
/// not ask, or there is none.
#[derive(Clone, PartialEq, Eq)]
pub struct Profile {
    /// The full name, as the person wants it shown.
    pub name: Option<String>,
    pub email: Option<String>,
    /// Whether the provider checked that `email` is the person's. Only `Some(true)` says that it did.
    pub email_verified: Option<bool>,
}

/// Shows nothing about the person, so a log line cannot.
impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Profile(hidden)")
    }
}

impl Profile {
    /// Reads the claims that `claim` finds by name. One that is empty or of another type counts as missing.
    pub(crate) fn read<'v>(claim: impl Fn(&str) -> Option<&'v Value>) -> Profile {
        let text = |name| claim(name).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string);
        let email = text("email");
        let verified = match claim("email_verified") {
            Some(Value::Bool(verified)) => Some(*verified),
            // Some providers write it as text.
            Some(Value::String(verified)) => match verified.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            _ => None,
        };
        Profile { name: text("name"), email_verified: verified.filter(|_| email.is_some()), email }
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.name.is_some() && self.email.is_some()
    }

    /// Fills what is missing from `other`. An address keeps the word of whoever named it: that one source checked an
    /// address says nothing about the address of the other.
    pub(crate) fn or(self, other: Profile) -> Profile {
        let (email, email_verified) = match self.email {
            Some(email) => (Some(email), self.email_verified),
            None => (other.email, other.email_verified),
        };
        Profile { name: self.name.or(other.name), email, email_verified }
    }
}
