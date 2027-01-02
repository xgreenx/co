//! Names for steps that count as one: a list that stands beside the checks.

use crate::text::{
    Misread,
    Name,
    Step,
    Words,
    Wrong,
};
use std::collections::BTreeMap;

/// The words that begin something else where a group may stand: none of them begins a name.
const BEGIN: [&str; 20] = [
    "a", "after", "an", "arg", "call", "const", "fn", "group", "in", "make", "match",
    "maybe", "names", "not", "read", "reads", "result", "set", "then", "way",
];
/// The words that go on behind a group: a name holds none.
const GO_ON: [&str; 3] = ["gave", "here", "or"];

/// The groups of a list, each a name with the steps that it stands for, those of a group above it among them.
///
/// ```text
/// group lasting write
/// call of fs::write or call of fs::rename
/// set of Store.tip
///
/// group slow call
/// lasting write or call of Command::output
/// ```
#[derive(Debug, Default)]
pub struct Groups(BTreeMap<String, Vec<Step>>);

/// A group whose lines are still read.
struct Draft {
    /// The word `group`.
    at: Name,
    name: String,
    steps: Vec<Step>,
}

impl Groups {
    /// The groups of a text. What stands behind a `#` is left out.
    pub fn read(text: &str) -> Result<Self, Misread> {
        let mut groups = Self::default();
        let mut open: Option<Draft> = None;
        for (at, line) in text.lines().enumerate() {
            let mut words = Words::of(at + 1, line, &groups);
            if let Some(at) = words.takes_named("group") {
                let next = Draft {
                    name: words.group_name()?,
                    at,
                    steps: Vec::new(),
                };
                if let Some(draft) = open.replace(next) {
                    groups.put(draft)?;
                }
                continue;
            }
            let Some((first, _)) = words.peek() else {
                continue;
            };
            let Some(draft) = &mut open else {
                return Err(first.wrong(Wrong::Ungrouped));
            };
            draft.steps.extend(words.a_step()?);
            words.end()?;
        }
        if let Some(draft) = open {
            groups.put(draft)?;
        }
        Ok(groups)
    }

    fn put(&mut self, draft: Draft) -> Result<(), Misread> {
        let Draft { at, name, steps } = draft;
        if steps.is_empty() {
            return Err(at.wrong(Wrong::Stepless));
        }
        if self.0.contains_key(&name) {
            return Err(at.wrong(Wrong::Twice(name)));
        }
        self.0.insert(name, steps);
        Ok(())
    }

    /// The steps of the group with this name.
    pub(crate) fn steps(&self, name: &str) -> Option<&[Step]> {
        self.0.get(name).map(Vec::as_slice)
    }

    /// The names of all.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

impl Words<'_> {
    /// The name of a group, which takes the rest of its line.
    fn group_name(&mut self) -> Result<String, Misread> {
        let mut said = Vec::new();
        while let Some(word) = self.next() {
            let plain = |sign: char| sign.is_alphanumeric() || "-_".contains(sign);
            let one = word.said.as_str();
            let taken = GO_ON.contains(&one) || (said.is_empty() && BEGIN.contains(&one));
            if taken || !one.chars().all(plain) {
                return Err(word.wrong(Wrong::Taken(word.said.clone())));
            }
            said.push(word.said);
        }
        match said.is_empty() {
            true => Err(self.nothing("the group's name")),
            false => Ok(said.join(" ")),
        }
    }
}
