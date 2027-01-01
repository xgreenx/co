//! How much work a row is, on one scale.

use std::{
    fmt,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};

/// How much work a row is: a number of [`Points::SCALE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "u8", try_from = "u8")]
pub struct Points(u8);

impl Points {
    /// The numbers a row's work is given in.
    pub const SCALE: [u8; 9] = [0, 1, 2, 3, 5, 8, 13, 21, 34];
    /// From how many points on a row is designed before anybody builds it.
    pub const DESIGNED: Points = Points(13);
    /// From how many on, where its `risk` names something.
    pub const DESIGNED_AT_RISK: Points = Points(8);
    /// The points of an ask, which is a piece of work without a row.
    pub const ONE: Points = Points(1);
}

/// A text or number off the scale.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is none of {scale}", scale = scale())]
pub struct OffScale(pub String);

/// The scale as a text lists it.
pub(crate) fn scale() -> String {
    Points::SCALE.map(|number| number.to_string()).join(", ")
}

impl TryFrom<u8> for Points {
    type Error = OffScale;

    fn try_from(number: u8) -> Result<Self, OffScale> {
        match Points::SCALE.contains(&number) {
            true => Ok(Points(number)),
            false => Err(OffScale(number.to_string())),
        }
    }
}

impl From<Points> for u8 {
    fn from(points: Points) -> u8 {
        points.0
    }
}

impl FromStr for Points {
    type Err = OffScale;

    fn from_str(text: &str) -> Result<Self, OffScale> {
        let on_scale = Points::SCALE
            .into_iter()
            .find(|number| number.to_string() == text);
        on_scale
            .map(Points)
            .ok_or_else(|| OffScale(text.to_owned()))
    }
}

impl fmt::Display for Points {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
