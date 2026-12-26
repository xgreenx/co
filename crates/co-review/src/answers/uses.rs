//! The names that a change takes away or alters and that scripts, workflows and texts use: its author is asked about each.

use std::fmt;

use co_callers::{NameKind, Used};
use serde::{Deserialize, Serialize};

use super::{AskedLine, AskedPlace, AskedPoint, SetName};
use crate::outside::{CallId, CallKind};
use crate::sets::UsesAsked;

/// How many of the lines that use a name are told.
const TOLD: usize = 3;

/// A name that is used, as the change was asked about it at one head.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedUse {
    /// Its declaration: known at a later head by its file, the name and its type. An earlier version reads these fields as
    /// a line's.
    #[serde(flatten)]
    declared: AskedLine,
    /// The name.
    name: String,
    /// Whether the change takes it away.
    gone: bool,
    /// The first lines that use it, as `<repository> <file>:<line>`, without the repository where that is the change's own.
    used: Vec<String>,
    /// How many others do.
    #[serde(default)]
    more: usize,
}

impl AskedUse {
    fn of(used: &Used) -> AskedUse {
        let kind = CallKind::fixed(match used.kind {
            NameKind::Command => "command",
            NameKind::Option => "option",
            NameKind::Field => "field",
            NameKind::Word => "word",
        });
        let lines = used.uses.iter().take(TOLD).map(|one| match &one.repo {
            Some(repo) => format!("{repo} {}", one.at),
            None => one.at.to_string(),
        });
        AskedUse {
            declared: AskedLine {
                id: CallId {
                    file: used.at.file.clone(),
                    text: format!("{} of {}", used.name, used.of),
                    nth: 1,
                },
                of: kind,
                line: used.at.line.try_into().unwrap_or(usize::MAX),
            },
            name: used.name.clone(),
            gone: used.gone,
            used: lines.collect(),
            more: used.uses.len().saturating_sub(TOLD),
        }
    }

    /// What it is known by at a later head.
    pub(crate) fn id(&self) -> &CallId {
        &self.declared.id
    }

    /// What the settings `asked` ask about `used`, those first that the change takes away, and how many are left out.
    pub(crate) fn asked(used: &[Used], asked: &UsesAsked) -> (Vec<AskedPoint>, usize) {
        let (gone, altered): (Vec<_>, Vec<_>) = used.iter().partition(|used| used.gone);
        let first = gone.into_iter().chain(altered).take(asked.most);
        let points = first.map(|used| AskedPoint {
            set: SetName::uses(),
            place: AskedPlace::Use(AskedUse::of(used)),
            questions: vec![asked.question.name.clone()],
        });
        (points.collect(), used.len().saturating_sub(asked.most))
    }
}

impl fmt::Display for AskedUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AskedLine { id, of, line } = &self.declared;
        let is = if self.gone { "gone" } else { "altered" };
        write!(f, "the {of} `{}` ({}:{line}) is {is}, and used in ", self.name, id.file)?;
        for (at, used) in self.used.iter().enumerate() {
            write!(f, "{}{used}", if at == 0 { "" } else { ", " })?;
        }
        match self.more {
            0 => Ok(()),
            more => write!(f, " and {more} more: `co callers uses --name {}`", self.name),
        }
    }
}
