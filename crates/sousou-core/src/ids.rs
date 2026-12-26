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
string_id!(
    /// Independent page object id, e.g. `cmd:bot:start` or `page:hot`.
    /// `p:<button_key>` legacy derived ids are forbidden by contract.
    PageId
);
string_id!(
    /// Independent button object id. Only used for identity/layout, never for
    /// deriving a page id.
    ButtonId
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

/// Page ids: ASCII letters/digits plus `_`, `.`, `-`, `:`; 1..=64 chars.
/// The legacy `p:` prefix (derived from a button key) is explicitly rejected.
pub fn is_valid_page_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.starts_with("p:")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-' || b == b':')
}

/// Button ids use the same transport-safe alphabet as page ids, without the
/// legacy-page restriction.
pub fn is_valid_button_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-' || b == b':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_roundtrip_as_plain_strings() {
        let action = ActionId::new("wallet.withdraw.request");
        let page = PageId::new("cmd:bot:start");
        let button = ButtonId::new("btn:withdraw");
        assert_eq!(
            serde_json::to_string(&action).unwrap(),
            "\"wallet.withdraw.request\""
        );
        assert_eq!(serde_json::to_string(&page).unwrap(), "\"cmd:bot:start\"");
        assert_eq!(serde_json::to_string(&button).unwrap(), "\"btn:withdraw\"");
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

        assert!(is_valid_page_id("cmd:bot:start"));
        assert!(is_valid_page_id("page:hot"));
        assert!(!is_valid_page_id("p:nspFMd2yNKPG"));
        assert!(!is_valid_page_id(""));

        assert!(is_valid_button_id("btn:withdraw"));
        assert!(!is_valid_button_id("btn/withdraw"));
    }
}
