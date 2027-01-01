//! What a mistake in a row would cost, as its `risk` cell names it.

use std::{
    collections::BTreeSet,
    fmt,
    str::FromStr,
};

use thiserror::Error;

/// The column of what a row touches that a mistake in it would cost dearly.
pub const RISK: &str = "risk";
/// The cell of a row that touches none of it.
const NONE: &str = "none";

/// Something that a mistake costs dearly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Touch {
    /// Money, which a contract moves too.
    Money,
    /// Keys.
    Keys,
    /// How somebody signs in.
    SignIn,
    /// What is nobody else's to read.
    PrivateData,
    /// A format that two programs share.
    SharedFormat,
}

impl Touch {
    /// All of them.
    pub const ALL: [Touch; 5] = [
        Touch::Money,
        Touch::Keys,
        Touch::SignIn,
        Touch::PrivateData,
        Touch::SharedFormat,
    ];

    /// Its name in a cell.
    fn name(self) -> &'static str {
        match self {
            Touch::Money => "money",
            Touch::Keys => "keys",
            Touch::SignIn => "sign-in",
            Touch::PrivateData => "private data",
            Touch::SharedFormat => "shared format",
        }
    }

    /// Whether a security auditor is who finds a mistake in it.
    fn is_audited(self) -> bool {
        self != Touch::SharedFormat
    }
}

impl fmt::Display for Touch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a row touches of it, which may be nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Risk(BTreeSet<Touch>);

/// A cell that names something else.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{0}` is none of {names}, or `{NONE}`", names = Risk::names())]
pub struct RiskError(String);

impl Risk {
    /// What a cell may name, as a text lists it.
    pub fn names() -> String {
        Touch::ALL.map(Touch::name).join(", ")
    }

    /// Whether the row touches any of it.
    pub fn is_any(&self) -> bool {
        !self.0.is_empty()
    }

    /// Whether it touches something that a security auditor reads.
    pub fn is_audited(&self) -> bool {
        self.0.iter().any(|touch| touch.is_audited())
    }

    /// What `cell` says; none where it says nothing.
    pub(crate) fn of_cell(cell: &str) -> Result<Option<Risk>, RiskError> {
        match cell.trim() {
            "" | "-" | "–" | "—" => Ok(None),
            named => named.parse().map(Some),
        }
    }
}

impl FromStr for Risk {
    type Err = RiskError;

    fn from_str(text: &str) -> Result<Risk, RiskError> {
        if text.trim().eq_ignore_ascii_case(NONE) {
            return Ok(Risk::default());
        }
        let touch = |name: &str| {
            let name = name.trim();
            let mut all = Touch::ALL.into_iter();
            all.find(|touch| touch.name().eq_ignore_ascii_case(name))
                .ok_or_else(|| RiskError(name.to_owned()))
        };
        text.split(',')
            .map(touch)
            .collect::<Result<_, _>>()
            .map(Risk)
    }
}
