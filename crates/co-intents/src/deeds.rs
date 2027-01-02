//! The steps that a check can name: a call, the making of a type, and the setting or the reading of a field. What a check
//! looks for, what has to run before or behind a place, and what a value comes from are the same steps.

use crate::{
    facts::Call,
    program::{
        Program,
        Spot,
    },
    text::Does,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

impl Does {
    /// The places that do this to what has the path.
    pub(crate) fn places(self, program: &Program<'_>, path: &str) -> Vec<Spot> {
        match self {
            Self::Call => program.callers(path),
            Self::Make => program.makers(path),
            Self::Set => program.setters(path),
            Self::Read => program.readers(path),
        }
    }
}

/// A step with all places of the code that do it.
pub(crate) struct Deed<'f> {
    pub(crate) does: Does,
    /// The paths of the functions, the types or the fields that it is about.
    pub(crate) of: BTreeSet<&'f str>,
    /// The places that do it, for each body that has one.
    at: BTreeMap<usize, BTreeSet<Spot>>,
    /// The places that may do it: where a field that was lent may be changed.
    perhaps: BTreeMap<usize, BTreeSet<Spot>>,
}

impl<'f> Deed<'f> {
    pub(crate) fn new(program: &Program<'f>, does: Does, of: BTreeSet<&'f str>) -> Self {
        let by_body = |list: &dyn Fn(&str) -> Vec<Spot>| {
            let mut all: BTreeMap<usize, BTreeSet<Spot>> = BTreeMap::new();
            for spot in of.iter().flat_map(|path| list(path)) {
                all.entry(spot.body).or_default().insert(spot);
            }
            all
        };
        let at = by_body(&|path| does.places(program, path));
        let perhaps = match does {
            Does::Set => by_body(&|path| {
                let lent = program.lenders(path).into_iter();
                lent.flat_map(|spot| program.changes(spot).at).collect()
            }),
            Does::Call | Does::Make | Does::Read => BTreeMap::new(),
        };
        Self {
            does,
            of,
            at,
            perhaps,
        }
    }

    /// Whether it is the running of the function with this path.
    pub(crate) fn runs(&self, path: &str) -> bool {
        match self.does {
            Does::Call | Does::Make => self.of.contains(path),
            Does::Set | Does::Read => false,
        }
    }

    /// Whether the call is of one of its functions.
    pub(crate) fn is_called(&self, call: &Call<&str>) -> bool {
        self.runs(call.to) || self.runs(call.real)
    }

    /// The bodies that do it themselves.
    pub(crate) fn bodies(&self) -> impl Iterator<Item = usize> {
        self.at.keys().copied()
    }

    /// The bodies that may do it themselves.
    pub(crate) fn bodies_perhaps(&self) -> impl Iterator<Item = usize> {
        self.perhaps.keys().copied()
    }

    /// Where a body does it.
    pub(crate) fn within(&self, body: usize) -> impl Iterator<Item = Spot> {
        self.at.get(&body).into_iter().flatten().copied()
    }

    /// Where a body may do it.
    pub(crate) fn perhaps_within(&self, body: usize) -> impl Iterator<Item = Spot> {
        self.perhaps.get(&body).into_iter().flatten().copied()
    }
}
