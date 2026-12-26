//! The way in to the owner's page: from the company's own network, or over the internet.

use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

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

/// What each way in has of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EachWay<T> {
    /// For what comes from the company's own network.
    pub inside: T,
    /// For what comes over the internet; none where nothing does.
    pub internet: Option<T>,
}

impl<T> EachWay<T> {
    /// What `way` has; none where nothing comes in by it.
    pub fn at(&self, way: Way) -> Option<&T> {
        match way {
            Way::Inside => Some(&self.inside),
            Way::Internet => self.internet.as_ref(),
        }
    }

    /// What `make` makes of each.
    pub fn try_map<U, E>(
        &self,
        make: impl Fn(&T) -> Result<U, E>,
    ) -> Result<EachWay<U>, E> {
        Ok(EachWay {
            inside: make(&self.inside)?,
            internet: self.internet.as_ref().map(&make).transpose()?,
        })
    }
}

impl Way {
    /// The way a stored field holds; [`Way::Internet`] for one this `co` does not know. It is for `deserialize_with`,
    /// beside `default`.
    pub fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Way, D::Error> {
        Lenient::deserialize(deserializer)
            .map(|way: Lenient<Way>| way.into_option().unwrap_or_default())
    }

    /// `sentence` as a reader gets it: one from outside the company's network says so first.
    pub fn tell(self, sentence: &str) -> String {
        match self {
            Way::Inside => sentence.to_owned(),
            Way::Internet => format!("Over the internet: {sentence}"),
        }
    }
}
