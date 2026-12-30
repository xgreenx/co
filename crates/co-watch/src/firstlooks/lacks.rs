//! What the author of a request, and whoever merges it by hand, hear of its judgement: once for each thing that they
//! clear, all that is new in one message, with what else keeps the request.
//!
//! What another duty tells with more than the judgement knows is left to it: a conflict, a review, a round of reviews.
//! What passes by itself is told to nobody.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    MANAGER,
    PullRequestRef,
    Refusal,
    ShortSha as _,
    StaffLimits,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_store::{
    Does,
    Lack,
    Mover,
    roster::Absent,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Tell,
        To,
    },
    mergelooks::Awaits,
};

/// What was told of each open request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LacksTold {
    /// By request, what of its last judgement its readers know. None before the first pass, which takes all that stands
    /// for told.
    requests: Option<BTreeMap<PullRequestRef, BTreeSet<Known>>>,
}

/// One thing that its reader knows of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Known {
    /// Its fault, without what changes while that stands.
    why: String,
    /// The commit, where a new one that has the same fault is news.
    at: Option<String>,
}

/// Who reads of a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reader {
    Author,
    /// Whoever merges it by hand.
    Merger,
    /// The managers, who merge by hand what the settings leave to them alone.
    Manager,
}

impl Awaits {
    /// Who hears of `lack` from here; none where nobody does yet, or another duty tells it.
    fn reader(&self, lack: &Lack) -> Option<Reader> {
        let draft = self
            .lacks
            .iter()
            .any(|lack| lack.mover == Mover::Author(Does::Finish));
        match &lack.mover {
            Mover::Author(Does::Mend) => Some(Reader::Author),
            Mover::Author(Does::Clear | Does::Review) => {
                (!draft).then_some(Reader::Author)
            }
            // The line at a commit follows its reviews.
            Mover::Author(Does::HandIn) => {
                (self.mover == lack.mover).then_some(Reader::Author)
            }
            // A line that leaves the merge to a person was an ask of theirs from the start.
            Mover::Merger => {
                (self.silent && self.mover == lack.mover).then_some(Reader::Merger)
            }
            Mover::Manager => {
                let mut theirs =
                    self.lacks.iter().filter(|one| one.mover == Mover::Manager);
                (self.silent
                    && self.mover == lack.mover
                    && theirs.all(|one| one.unoffered))
                .then_some(Reader::Manager)
            }
            Mover::Author(Does::Finish | Does::Solve | Does::Answer)
            | Mover::Reviewers(_)
            | Mover::Lead
            | Mover::Holder
            | Mover::Owner
            | Mover::Nobody(_) => None,
        }
    }

    /// `lack` as its reader knows it.
    fn known(&self, lack: &Lack) -> Known {
        let of_the_commit =
            matches!(lack.mover, Mover::Author(Does::Mend | Does::HandIn));
        Known {
            why: lack.fault.clone(),
            at: self
                .head
                .as_ref()
                .filter(|_| of_the_commit)
                .map(ToString::to_string),
        }
    }

    /// What `reader` reads of `pr`, of which `new` is new to them.
    fn says(&self, pr: &PullRequestRef, reader: Reader, new: &[&Lack]) -> String {
        let at = self.head.as_ref();
        let short = at.map_or_else(String::new, |sha| format!(" at {}", sha.short_sha()));
        let list = |lacks: &mut dyn Iterator<Item = &Lack>| -> String {
            let one = |lack: &Lack| {
                format!("\n- {}", lack.why.trim_end().replace('\n', "\n  "))
            };
            lacks.map(one).collect()
        };
        let mut said = match reader {
            Reader::Author => format!("{pr}{short} waits for you:"),
            Reader::Merger | Reader::Manager => format!(
                "{pr}{short} waits for you to merge it by hand: `co pr merge {pr} --at {}`",
                at.map_or_else(|| "<head>".to_owned(), ToString::to_string)
            ),
        };
        said.push_str(&list(&mut new.iter().copied()));
        if self.mover == Mover::Author(Does::HandIn) {
            said.push_str(&format!(
                "\n`co pr hand {pr} --last` hands it in and ends your turn."
            ));
        }
        let rest = list(&mut self.lacks.iter().filter(|lack| !new.contains(lack)));
        if !rest.is_empty() {
            said.push_str("\nBeside that:");
            said.push_str(&rest);
        }
        said
    }
}

/// Who hears of what a request lacks.
struct Hearers {
    /// Its author, or who mends it in their place; none for one outside the staff, whom nobody here writes to.
    author: Option<String>,
    /// Who merges it by hand.
    lead: String,
    /// Whether it went with its rows to whoever is free: the member who takes it hears then what its author clears.
    let_go: bool,
}

impl LacksTold {
    /// Takes `found`, the last judgement of each open request, for told, and gives what is new to whom. What a request no
    /// longer lacks is forgotten, so that it is told again once it comes back. One that is not judged now stays as it was.
    pub(crate) fn tells(
        &mut self,
        found: Vec<(PullRequestRef, Option<Awaits>)>,
        staff: &KeptStaff,
        limits: &StaffLimits,
    ) -> Result<Vec<Tell>, Refusal> {
        let first = self.requests.is_none();
        let mut before = self.requests.take().unwrap_or_default();
        let mut after = BTreeMap::new();
        let mut tells = Vec::new();
        for (pr, awaits) in found {
            let told = before.remove(&pr).unwrap_or_default();
            let Some(awaits) = awaits else {
                after.insert(pr, told);
                continue;
            };
            let mut now = BTreeSet::new();
            let mut of_author = BTreeSet::new();
            let mut new: BTreeMap<Reader, Vec<&Lack>> = BTreeMap::new();
            for lack in &awaits.lacks {
                let Some(reader) = awaits.reader(lack) else {
                    continue;
                };
                let known = awaits.known(lack);
                if !told.contains(&known) {
                    new.entry(reader).or_default().push(lack);
                }
                match reader {
                    Reader::Author => of_author.insert(known),
                    Reader::Merger | Reader::Manager => now.insert(known),
                };
            }
            if !of_author.is_empty() || !new.is_empty() {
                let hearers = Hearers::of(&pr, staff, limits)?;
                // Whoever takes it knows nothing of what its author was told.
                match hearers.let_go {
                    true => drop(new.remove(&Reader::Author)),
                    false => now.append(&mut of_author),
                }
                for (reader, new) in new.into_iter().filter(|_| !first) {
                    let to = hearers.of_reader(reader, &pr);
                    let says = || awaits.says(&pr, reader, &new);
                    tells.extend(to.map(|to| Tell::act(to, says(), Wake::Now)));
                }
            }
            after.insert(pr, now);
        }
        self.requests = Some(after);
        Ok(tells)
    }
}

impl Hearers {
    /// Whom `reader` is of `pr`: whoever works on it for its author; none where nobody has it.
    fn of_reader(&self, reader: Reader, pr: &PullRequestRef) -> Option<To> {
        match reader {
            Reader::Author => {
                let author = self.author.as_deref()?;
                Some(To::piece(author, [pr.clone()]))
            }
            Reader::Merger => Some(To::from(&self.lead)),
            Reader::Manager => Some(To::from(MANAGER)),
        }
    }

    /// Those of `pr`.
    fn of(
        pr: &PullRequestRef,
        staff: &KeptStaff,
        limits: &StaffLimits,
    ) -> Result<Hearers, Refusal> {
        staff.read(|index, roster| {
            let gone: Absent = roster.gone(limits);
            let Some(task) = index.task_of(&pr.into()).ok().flatten() else {
                return Hearers {
                    author: Some(MANAGER.to_owned()),
                    lead: MANAGER.to_owned(),
                    let_go: false,
                };
            };
            let author = task.developer(pr, &gone).unwrap_or(MANAGER);
            let lead = task.lead_beside(author, &gone).unwrap_or(MANAGER);
            let inside = !task.outside.contains_key(pr);
            Hearers {
                author: inside.then(|| author.to_owned()),
                lead: lead.to_owned(),
                let_go: task.is_let_go(pr),
            }
        })
    }
}
