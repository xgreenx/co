//! The way a word or a press of the owner's comes in.

use serde::{Deserialize, Deserializer, Serialize};

use crate::Lenient;

/// The way a word or a press of the owner's came in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// From a device inside the company's own network.
    Inside,
    /// Over the internet, where the sign-in alone says who speaks. A line that names no way counts as this one.
    #[default]
    Internet,
}

impl Way {
    /// The way a stored field holds; [`Way::Internet`] for one this `co` does not know. It is for `deserialize_with`,
    /// beside `default`.
    pub fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Way, D::Error> {
        Lenient::deserialize(deserializer).map(|way: Lenient<Way>| way.into_option().unwrap_or_default())
    }

    /// What a reader of a word has to know of its way; none for one from inside.
    pub fn limits(self) -> Option<&'static str> {
        match self {
            Way::Inside => None,
            Way::Internet => Some("said over the internet: no yes to mainnet, a release, money or rights"),
        }
    }
}
