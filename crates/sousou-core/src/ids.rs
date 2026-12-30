//! Stable identifiers shared by the action / entrypoint / menu contract.
//!
//! These IDs are deliberately distinct newtypes: a page id must never be
//! silently passed where a button id or action id is expected. Serialization
//! is transparent (plain JSON string).

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_string(self) -> String {
                self.0
            }

            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_string())
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

string_id!(
    /// Stable semantic action id, e.g. `wallet.withdraw.request`.
    ActionId
);
/// Action ids: lowercase ASCII, digits, `_`, `.` and `-`; 1..=64 chars.
pub fn is_valid_action_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-'
        })
        && value
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_roundtrip_as_plain_strings() {
        let action = ActionId::new("wallet.withdraw.request");
        assert_eq!(
            serde_json::to_string(&action).unwrap(),
            "\"wallet.withdraw.request\""
        );
        assert_eq!(
            serde_json::from_str::<ActionId>("\"x.y\"").unwrap(),
            ActionId::new("x.y")
        );
    }

    #[test]
    fn id_format_rules() {
        assert!(is_valid_action_id("wallet.withdraw.request"));
        assert!(is_valid_action_id("hot.keywords.query"));
        assert!(!is_valid_action_id("Wallet.Withdraw"));
        assert!(!is_valid_action_id("wallet:withdraw"));
        assert!(!is_valid_action_id(""));

    }
}
