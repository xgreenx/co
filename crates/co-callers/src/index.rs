//! The index: each piece of code that runs, and who names it.

use crate::{
    Kind,
    Place,
    Source,
};
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Not,
};

/// The number of the form below, raised with each change of a field: a file of another form is passed over.
pub(crate) const FORM: u32 = 2;

/// Who calls whom at one commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// The commit.
    pub(crate) commit: Sha,
    /// Each function, constant and type, by its file and line.
    pub(crate) items: Vec<Item>,
    /// The traits whose types are entry points, with what they are: a change may add one.
    pub(crate) traits: Vec<(String, Kind)>,
    /// The folder of each crate that holds a program or that one of the repository uses.
    pub(crate) used: BTreeSet<String>,
    /// The files of the modules that are compiled for tests alone, without their ending.
    pub(crate) test_modules: BTreeSet<String>,
    /// What is missing from it wherever a change stands, a sentence each.
    #[serde(default)]
    pub(crate) gaps: Vec<String>,
    /// The packages in the repository that are no members of its workspace, by their folders: none of their code was read.
    /// None where nothing was compiled.
    #[serde(default)]
    pub(crate) outside: Option<BTreeMap<String, String>>,
    /// Who made it, by the place where it was kept.
    #[serde(skip)]
    pub(crate) source: Source,
}

/// A function, a constant or a type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    /// Its name below its package.
    pub(crate) name: String,
    /// Where its name stands.
    pub(crate) at: Place,
    /// Its first line, its comment's.
    pub(crate) first: u32,
    /// Its last line.
    pub(crate) last: u32,
    /// Whether it is a type or a trait, so that whoever names it may meet the change.
    pub(crate) is_type: bool,
    /// Whether it is a test, or serves tests alone.
    pub(crate) test: bool,
    /// What a person or a program knows it as.
    pub(crate) entry: Option<(Kind, String)>,
    /// Whether the compiler left it out: it is for another system, or under a feature that is off.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub(crate) off: bool,
    /// Whether a test starts at this entry point.
    pub(crate) tested: bool,
    /// Who names it.
    pub(crate) callers: Vec<Call>,
}

/// A place that names an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Call {
    /// The number of the item that does.
    pub(crate) by: u32,
    /// The line.
    pub(crate) line: u32,
    /// How sure it is that this item is meant.
    pub(crate) how: How,
}

/// How a caller names an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum How {
    /// By itself.
    Named,
    /// By the trait it belongs to, so that another type may be meant.
    Trait,
    /// By a bare word: one on a new line, which the index has not read, or one that several items bear.
    Word,
    /// By a type: that is what changed, or its trait is another repository's, whose code calls the function.
    Type,
}

impl How {
    /// How far the caller stands from the item.
    pub(crate) fn steps(self) -> u32 {
        match self {
            How::Named | How::Trait | How::Word => 1,
            How::Type => 3,
        }
    }

    /// Its place among several calls of one caller: the surest first.
    pub(crate) fn rank(self) -> (u32, bool) {
        (self.steps(), self.unsure())
    }

    /// Whether another code may be meant.
    pub(crate) fn unsure(self) -> bool {
        self != How::Named
    }
}

/// The most letters of a name that others wrote.
const LONGEST: usize = 240;

/// A name that others wrote.
trait Cut {
    /// Its letters and the signs that stand in a name, a type, a route or a path, as many as a name may have.
    fn cut(&mut self);
}

impl Cut for String {
    fn cut(&mut self) {
        let stays = |letter: &char| {
            letter.is_alphanumeric() || (' '..='~').contains(letter) && *letter != '\\'
        };
        if self.chars().count() > LONGEST || !self.chars().all(|letter| stays(&letter)) {
            *self = self.chars().filter(stays).take(LONGEST).collect();
        }
    }
}

impl Index {
    /// The index with each name cut: other people wrote them, and members read them in a question.
    pub(crate) fn cut(mut self) -> Index {
        let cut = |mut name: String| {
            name.cut();
            name
        };
        for item in &mut self.items {
            item.name.cut();
            item.at.file.cut();
            if let Some((_, known)) = &mut item.entry {
                known.cut();
            }
        }
        self.traits.iter_mut().for_each(|(name, _)| name.cut());
        self.gaps.iter_mut().for_each(Cut::cut);
        self.used = self.used.into_iter().map(cut).collect();
        self.test_modules = self.test_modules.into_iter().map(cut).collect();
        self.outside = self.outside.map(|outside| {
            let outside = outside.into_iter();
            outside
                .map(|(folder, package)| (cut(folder), cut(package)))
                .collect()
        });
        self
    }

    /// The commit it tells of.
    pub fn commit(&self) -> &Sha {
        &self.commit
    }

    /// Takes in `part`, what another reader found in the same commit.
    pub(crate) fn join(&mut self, part: Index) {
        let before = u32::try_from(self.items.len()).unwrap_or(u32::MAX);
        self.items.extend(part.items.into_iter().map(|mut item| {
            for call in &mut item.callers {
                call.by = call.by.saturating_add(before);
            }
            item
        }));
        for one in part.traits {
            if !self.traits.contains(&one) {
                self.traits.push(one);
            }
        }
        self.used.extend(part.used);
        self.test_modules.extend(part.test_modules);
        self.gaps.extend(part.gaps);
        if let Some(outside) = part.outside {
            self.outside.get_or_insert_default().extend(outside);
        }
    }

    /// The index as a file holds it.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The index that `bytes` hold.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Index> {
        serde_json::from_slice(bytes)
    }
}
