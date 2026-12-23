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

    /// `sentence` as a reader gets it: one from outside the company's network says so first.
    pub fn tell(self, sentence: &str) -> String {
        match self {
            Way::Inside => sentence.to_owned(),
            Way::Internet => format!("Over the internet: {sentence}"),
        }
    }
}
