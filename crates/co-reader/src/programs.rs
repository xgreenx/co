//! The programs whose help a reader of notes may read.

use std::{
    fmt,
    sync::LazyLock,
};

use indexmap::IndexMap;
use serde::Deserialize;

/// The programs that everybody has.
#[expect(
    clippy::expect_used,
    reason = "every test of a command's help reads the file, which no user can change"
)]
static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    toml::from_str(include_str!("programs.toml")).expect("the file of this folder reads")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    program: Programs,
}

/// A program's name as a shell finds it on `PATH`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
struct Name(String);

/// A name that is a path, or an option of another program.
#[derive(Debug, thiserror::Error)]
#[error(
    "{0:?} names no program: letters, digits, `.`, `_` and `-`, the first one a letter or a digit"
)]
struct NoName(String);

impl TryFrom<String> for Name {
    type Error = NoName;

    fn try_from(name: String) -> Result<Name, NoName> {
        let plain = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c));
        match plain && name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            true => Ok(Name(name)),
            false => Err(NoName(name)),
        }
    }
}

/// How a program is asked about a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Asks {
    /// `help` before the command.
    Help,
    /// `-h` behind it.
    Short,
}

/// A program whose help is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Program {
    pub(crate) asks: Asks,
    /// The most words its command has.
    pub(crate) words: usize,
}

/// Programs by their names. They print as a sentence names them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Programs(IndexMap<Name, Program>);

impl Default for Programs {
    /// Those that everybody has.
    fn default() -> Programs {
        SHIPPED.program.clone()
    }
}

impl Programs {
    /// Those that everybody has with `own`, each in the place of the one of its name.
    pub(crate) fn with(own: Option<&Programs>) -> Programs {
        let mut programs = Programs::default();
        programs
            .0
            .extend(own.into_iter().flat_map(|own| own.0.clone()));
        programs
    }

    /// The one of `name`.
    pub(crate) fn named(&self, name: &str) -> Option<Program> {
        self.0
            .iter()
            .find_map(|(known, program)| (known.0 == name).then_some(*program))
    }
}

impl fmt::Display for Programs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = self.0.len().saturating_sub(1);
        for (at, Name(name)) in self.0.keys().enumerate() {
            f.write_str(match at {
                0 => "",
                _ if at == last => " or ",
                _ => ", ",
            })?;
            f.write_str(name)?;
        }
        Ok(())
    }
}
