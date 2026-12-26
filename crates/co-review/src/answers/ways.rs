//! The ways from what a change changes up to where a person or a program comes in: which of them its author answers for,
//! and what its reviewers read of them.

use std::{
    collections::HashSet,
    fmt,
};

use co_callers::{
    Answer,
    Changed,
    Found,
    Kind,
    Reaches,
    Way,
};
use co_core::{
    Globs,
    PullRequestRef,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    AskedLine,
    AskedPlace,
    AskedPoint,
    SetName,
    traces::Reached,
};
use crate::{
    outside::{
        CallId,
        CallKind,
    },
    sets::WaysAsked,
};

/// How many callers of a way are named; those next to its two ends stand.
const NAMED: usize = 4;

/// Tells what the change of a pull request reaches.
pub trait Callers: fmt::Debug {
    /// What the change of `pr` at `head` reaches; none where nobody can follow it here.
    fn reaches(&self, pr: &PullRequestRef, head: &Sha) -> Option<Answer>;

    /// The names of the change of `pr` at `head` that are used outside the code, but for the files that `past` names; none
    /// where nobody can look here.
    fn uses(&self, pr: &PullRequestRef, head: &Sha, past: &Globs) -> Option<Found>;
}

/// Follows no change: the command has no clone of the repository.
#[derive(Clone, Copy, Debug)]
pub struct NoCallers;

impl Callers for NoCallers {
    fn reaches(&self, _: &PullRequestRef, _: &Sha) -> Option<Answer> {
        None
    }

    fn uses(&self, _: &PullRequestRef, _: &Sha, _: &Globs) -> Option<Found> {
        None
    }
}

/// A way that no test goes through, as the change was asked about it at one head.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedWay {
    /// Its entry point: known at a later head by its file, its kind and name, and the changed name. An earlier version
    /// reads these fields as a line's.
    #[serde(flatten)]
    entry: AskedLine,
    /// The callers on it, from the changed name up to the entry point.
    through: Vec<String>,
    /// Where a call on it goes through a trait or a closure, so that another code may be meant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unsure: Option<String>,
}

impl AskedWay {
    /// The way of `changed` as it is asked about.
    fn of(changed: &Changed, way: &Way) -> AskedWay {
        let kind = CallKind::entry(way.entry.kind);
        // The last step is the entry point itself, which has a place of its own.
        let callers = way
            .through
            .split_last()
            .map_or(&[][..], |(_, callers)| callers);
        let through = [&changed.name]
            .into_iter()
            .chain(callers.iter().map(|step| &step.name));
        let unsure = way.through.iter().find(|step| step.unsure);
        AskedWay {
            entry: AskedLine {
                id: CallId {
                    file: way.entry.at.file.clone(),
                    text: format!("{} from {}", way.entry.name, changed.name),
                    nth: 1,
                },
                of: kind,
                line: way.entry.at.line.try_into().unwrap_or(usize::MAX),
                says: None,
            },
            through: through.cloned().collect(),
            unsure: unsure.map(|step| step.at.to_string()),
        }
    }

    /// What it is known by at a later head.
    pub(crate) fn id(&self) -> &CallId {
        &self.entry.id
    }
}

impl fmt::Display for AskedWay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AskedLine { id, of, line, .. } = &self.entry;
        let (first, last) = self.through.split_at(self.through.len().min(NAMED) / 2);
        let last_named = &last[last.len().saturating_sub(NAMED / 2)..];
        let mut names: Vec<String> =
            first.iter().map(|name| format!("`{name}`")).collect();
        match last.len() - last_named.len() {
            0 => {}
            more => names.push(format!("{more} more")),
        }
        names.extend(last_named.iter().map(|name| format!("`{name}`")));
        let name = id.text.split(" from ").next().unwrap_or(&id.text);
        write!(
            f,
            "{} → {of} `{name}` at {}:{line}",
            names.join(" → "),
            id.file
        )?;
        match &self.unsure {
            Some(at) => write!(f, " (unsure at {at})"),
            None => Ok(()),
        }
    }
}

/// Why callers of a change may be missing from what is shown, for who reads it.
pub(crate) struct Lacks<'l>(pub(crate) &'l [String]);

impl fmt::Display for Lacks<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "Callers of the change may be missing here, so look for them in the code:"
        )?;
        self.0.iter().try_for_each(|why| writeln!(f, "- {why}"))
    }
}

impl CallKind {
    /// The kind of an entry point.
    pub(crate) fn entry(kind: Kind) -> CallKind {
        CallKind::fixed(match kind {
            Kind::Command => "command",
            Kind::Hook => "hook",
            Kind::Duty => "duty",
            Kind::Route => "route",
            Kind::Button => "button",
            Kind::FileForm => "file-form",
            Kind::Task => "task",
            Kind::Handler => "handler",
            Kind::Export => "exported-function",
            Kind::Public => "public-function",
            Kind::Deployment => "deployment",
        })
    }
}

/// What following a change came to at one head.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Followed {
    /// The ways that no test goes through and nobody is asked about, past the settings' number.
    #[serde(default)]
    pub(crate) past: usize,
    /// The ways that a test goes through.
    #[serde(default)]
    pub(crate) tested: usize,
    /// The changed functions that an entry point leads to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reached: Vec<Reached>,
    /// Why a way may be missing, a sentence each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) lacks: Vec<String>,
}

impl Followed {
    /// What `reaches` asks of the change's author by the settings `asked`, and what it leaves. A way that two changed names
    /// share is asked about once, with the name nearest to its entry point.
    pub(crate) fn of(
        reaches: &Reaches,
        asked: Option<&WaysAsked>,
    ) -> (Vec<AskedPoint>, Followed) {
        let most = asked.map_or(0, |asked| asked.most);
        let all = reaches.changed.iter();
        let mut ways: Vec<(&Changed, &Way)> = all
            .flat_map(|one| one.ways.iter().map(move |way| (one, way)))
            .collect();
        ways.sort_by_key(|(_, way)| way.through.len());
        let mut entries = HashSet::new();
        ways.retain(|(_, way)| {
            entries.insert((way.entry.kind, &way.entry.name, &way.entry.at.file))
        });
        let (tested, open): (Vec<_>, Vec<_>) =
            ways.into_iter().partition(|(_, way)| way.tested);
        let points = open.iter().take(most).zip(asked.into_iter().cycle());
        let points = points.map(|((changed, way), asked)| AskedPoint {
            set: SetName::ways(),
            place: AskedPlace::Way(AskedWay::of(changed, way)),
            questions: vec![asked.question.name.clone()],
        });
        let followed = Followed {
            past: asked.map_or(0, |_| open.len().saturating_sub(most)),
            tested: tested.len(),
            reached: Reached::all(reaches),
            lacks: reaches.lacks(),
        };
        (points.collect(), followed)
    }
}

impl fmt::Display for Followed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.past > 0 {
            writeln!(
                f,
                "{} more ways up have no test, and nobody is asked about them.",
                self.past
            )?;
        }
        Lacks(&self.lacks).fmt(f)
    }
}
