//! What the company's settings say of the index of one repository: the features that its code is compiled with, and how much
//! one build may take.

use crate::MAKER;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeSet,
    fmt::{
        self,
        Display,
        Formatter,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    ops::Not,
    str::FromStr,
    time::Duration,
};

/// What holds where the settings say nothing.
pub static USUAL: ReadBy = ReadBy {
    features: BTreeSet::new(),
    limits: Limits::USUAL,
    functions: false,
    target: None,
};

/// All of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadBy {
    /// The features that are on beside those that cargo has on by itself.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub features: BTreeSet<Feature>,
    /// How much one build may take.
    #[serde(default)]
    pub limits: Limits,
    /// Whether the code of its functions is kept beside the index, for the checks that follow a value or the order of calls. A
    /// build after a change takes about twice as long then.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub functions: bool,
    /// The system that another machine compiles it for, as the compiler names it; none where this one does, for its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl ReadBy {
    /// The [`MAKER`] of an index that is read so: another set of features tells of other code, and so does another system. One
    /// without the code of functions is made anew where that is asked for.
    pub(crate) fn maker(&self) -> String {
        if self.features.is_empty() && self.target.is_none() && !self.functions {
            return MAKER.to_owned();
        }
        let mut hash = DefaultHasher::new();
        if let Some(target) = &self.target {
            // No feature's name holds a blank.
            format!("for {target}").hash(&mut hash);
        }
        if self.functions {
            "with functions".hash(&mut hash);
        }
        for feature in &self.features {
            feature.to_string().hash(&mut hash);
        }
        format!("{MAKER}-{:016x}", hash.finish())
    }

    /// What the program `maker` compiled for, of this version or of one before: what follows the [`MAKER`] tells how it was set.
    pub(crate) fn compiled_for(&self, maker: &str) -> CompiledFor {
        let set = |maker: &str| {
            let digest = maker.split_once('-').map(|(_, digest)| digest);
            digest.unwrap_or_default().to_owned()
        };
        let said = set(maker);
        let here = ReadBy {
            target: None,
            ..self.clone()
        };
        match &self.target {
            _ if said == set(&here.maker()) => CompiledFor::Here,
            Some(target) if said == set(&self.maker()) => {
                CompiledFor::Other(target.clone())
            }
            _ => CompiledFor::Before(said),
        }
    }
}

/// The system that the code of an index was compiled for. Code for another is not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompiledFor {
    /// That of this machine.
    Here,
    /// Another, as the compiler names it.
    Other(String),
    /// What the settings of that build said, which are not those of now, by their digest.
    Before(String),
}

impl Display for CompiledFor {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            CompiledFor::Here => f.write_str("this machine's system"),
            CompiledFor::Other(target) => f.write_str(target),
            CompiledFor::Before(_) => f.write_str("the system of earlier settings"),
        }
    }
}

/// How much one build of an index may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// The time for one language's part of the code.
    pub part: Duration,
    /// How many MB the facts of its crates take together. Those of a workspace with 25 crates take 50.
    pub facts_mb: u64,
}

impl Limits {
    /// Those of a company that sets none.
    pub const USUAL: Limits = Limits {
        part: Duration::from_secs(30 * 60),
        facts_mb: 256,
    };

    /// The time for all of it: for Rust, for the scripts and for the contracts.
    pub fn whole(self) -> Duration {
        self.part.saturating_mul(3)
    }

    /// Whether they are those of a company that sets none.
    pub(crate) fn is_usual(&self) -> bool {
        *self == Limits::USUAL
    }

    /// Whether they let a build take more than `before` did.
    pub fn allow_more_than(self, before: Limits) -> bool {
        self.part > before.part || self.facts_mb > before.facts_mb
    }

    /// How many bytes the facts may take.
    pub(crate) fn facts(self) -> u64 {
        self.facts_mb.saturating_mul(1 << 20)
    }
}

impl Default for Limits {
    fn default() -> Limits {
        Limits::USUAL
    }
}

/// A feature of a package, by its name, or as `<package>/<name>` where that package alone is meant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Feature {
    package: Option<String>,
    name: String,
}

/// A text that names no feature.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} names no feature: write its name, or `<package>/<name>`")]
pub struct NoFeature(String);

impl Feature {
    /// Whether it means the feature `name` of `package`.
    pub(crate) fn is(&self, package: &str, name: &str) -> bool {
        self.name == name && self.package.as_ref().is_none_or(|of| of == package)
    }
}

impl FromStr for Feature {
    type Err = NoFeature;

    fn from_str(text: &str) -> Result<Feature, NoFeature> {
        let (package, name) = match text.split_once('/') {
            Some((package, name)) => (Some(package), name),
            None => (None, text),
        };
        // As cargo takes them. A name that begins with a sign could be a word of cargo's own.
        let is_name = |name: &str| {
            name.starts_with(|letter: char| letter.is_alphanumeric() || letter == '_')
                && name
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || "_-+.".contains(letter))
        };
        match is_name(name) && package.is_none_or(is_name) {
            true => Ok(Feature {
                package: package.map(str::to_owned),
                name: name.to_owned(),
            }),
            false => Err(NoFeature(text.to_owned())),
        }
    }
}

impl Display for Feature {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(package) = &self.package {
            write!(f, "{package}/")?;
        }
        f.write_str(&self.name)
    }
}

impl TryFrom<String> for Feature {
    type Error = NoFeature;

    fn try_from(text: String) -> Result<Feature, NoFeature> {
        text.parse()
    }
}

impl From<Feature> for String {
    fn from(feature: Feature) -> String {
        feature.to_string()
    }
}
