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
    CompanyRoles,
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
    Joint,
    Lack,
    Mover,
    action::{
        Act,
        Action,
    },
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
    /// Whether it is a draft.
    fn is_draft(&self) -> bool {
        let mut lacks = self.lacks.iter();
        lacks.any(|lack| lack.mover == Mover::Author(Does::Finish))
    }

    /// Whether its author has still to hand it in.
    fn lacks_hand_in(&self) -> bool {
        let mut lacks = self.lacks.iter();
        lacks.any(|lack| lack.mover == Mover::Author(Does::HandIn))
    }

    /// Who hears of `lack` from here, of a request that holds the rows of `joint`; none where nobody does yet, or another duty
    /// tells it.
    fn reader(&self, lack: &Lack, joint: Option<&Joint>) -> Option<Reader> {
        let draft = self.is_draft();
        match &lack.mover {
            Mover::Author(Does::Mend) => Some(Reader::Author),
            Mover::Author(Does::Clear | Does::Review) => {
                (!draft).then_some(Reader::Author)
            }
            // The line at a commit follows its reviews. A draft with the rows of others waits for their words alone.
            Mover::Author(Does::HandIn) => {
                let filled = draft && joint.is_some_and(|joint| joint.filled);
                (filled || self.mover == lack.mover).then_some(Reader::Author)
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
        let of_the_commit = match lack.mover {
            Mover::Author(Does::Mend) => true,
            // Its author pushes to a draft as they like.
            Mover::Author(Does::HandIn) => !self.is_draft(),
            _ => false,
        };
        Known {
            why: lack.fault.clone(),
            at: self
                .head
                .as_ref()
                .filter(|_| of_the_commit)
                .map(ToString::to_string),
        }
    }

    /// What `reader` reads of `pr`, of which `new` is new to them. `joint` is there where it asks to hand in rows of
    /// others too.
    fn says(
        &self,
        pr: &PullRequestRef,
        reader: Reader,
        new: &[&Lack],
        joint: Option<&JointHandIn>,
    ) -> String {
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
        if joint.is_some() && self.is_draft() {
            said.push_str(
                "\nIt holds rows of other members, and each of them said how to see theirs live: once your part is done, only \
                 your hand-in is missing.",
            );
        }
        if joint.is_some() || self.mover == Mover::Author(Does::HandIn) {
            said.push_str(&format!(
                "\n`co pr hand {pr} --last` hands it in and ends your turn."
            ));
        }
        if let Some(Act::Work(own)) = joint.and_then(JointHandIn::act) {
            said.push_str(&format!(
                " Where your chat is on another piece, `co take {} {}` goes back there first.",
                own.task, own.row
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

/// The hand-in of a request that holds rows of others.
struct JointHandIn {
    /// The author's work on their own row, to which they are called; none where somebody stands in for them.
    call: Option<Action>,
}

impl JointHandIn {
    /// What its author is called to do.
    fn act(&self) -> Option<&Act> {
        self.call.as_ref().map(|call| &call.act)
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
    /// The position that the author works in, where it is the member of the staff that linked it: nobody else is called to the
    /// author's own row.
    position: Option<String>,
}

impl LacksTold {
    /// Takes `found`, the last judgement of each open request, for told, and gives what is new to whom. What a request no
    /// longer lacks is forgotten, so that it is told again once it comes back. One that is not judged now stays as it was.
    /// `joint` tells of a request which rows of others it holds; where that does not read, what was told of its hand-in stands.
    pub(crate) fn tells(
        &mut self,
        found: Vec<(PullRequestRef, Option<Awaits>)>,
        joint: &dyn Fn(&PullRequestRef) -> Result<Option<Joint>, Refusal>,
        staff: &KeptStaff,
        limits: &StaffLimits,
    ) -> Result<BTreeMap<PullRequestRef, Vec<Tell>>, Refusal> {
        let first = self.requests.is_none();
        let mut before = self.requests.take().unwrap_or_default();
        let mut after = BTreeMap::new();
        let mut tells: BTreeMap<PullRequestRef, Vec<Tell>> = BTreeMap::new();
        for (pr, awaits) in found {
            let told = before.remove(&pr).unwrap_or_default();
            let Some(awaits) = awaits else {
                after.insert(pr, told);
                continue;
            };
            let joint = match awaits.lacks_hand_in() {
                true => joint(&pr),
                false => Ok(None),
            };
            let unread = joint.is_err();
            let joint = joint.as_ref().ok().and_then(Option::as_ref);
            let mut now = BTreeSet::new();
            let mut of_author = BTreeSet::new();
            let mut new: BTreeMap<Reader, Vec<&Lack>> = BTreeMap::new();
            for lack in &awaits.lacks {
                let known = awaits.known(lack);
                let Some(reader) = awaits.reader(lack, joint) else {
                    let hand_in = lack.mover == Mover::Author(Does::HandIn);
                    let stands = unread && hand_in && told.contains(&known);
                    of_author.extend(stands.then_some(known));
                    continue;
                };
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
                    let mut new_ones = new.iter();
                    let hands_in =
                        new_ones.any(|lack| lack.mover == Mover::Author(Does::HandIn));
                    let joint = joint.filter(|_| hands_in);
                    let joint = joint.map(|joint| hearers.hand_in(joint));
                    let to = hearers.of_reader(reader, &pr, joint.as_ref());
                    let says = || awaits.says(&pr, reader, &new, joint.as_ref());
                    let told = to.map(|to| Tell::act(to, says(), Wake::Now));
                    tells.entry(pr.clone()).or_default().extend(told);
                }
            }
            after.insert(pr, now);
        }
        self.requests = Some(after);
        Ok(tells)
    }

    /// Forgets what was told of `ended`: one that opens again is told of anew.
    pub(crate) fn forget(&mut self, ended: &BTreeSet<PullRequestRef>) {
        if let Some(requests) = &mut self.requests {
            requests.retain(|pr, _| !ended.contains(pr));
        }
    }
}

impl Hearers {
    /// The hand-in of a request with the rows of `joint`.
    fn hand_in(&self, joint: &Joint) -> JointHandIn {
        let position = self.position.as_deref();
        JointHandIn {
            call: position.map(|position| Action::work(position, joint.own.clone())),
        }
    }

    /// Whom `reader` is of `pr`: whoever works on it for its author; none where nobody has it. An author whom `joint`
    /// calls is reached wherever their chat is: the rows of others wait there, at which the author reads nothing.
    fn of_reader(
        &self,
        reader: Reader,
        pr: &PullRequestRef,
        joint: Option<&JointHandIn>,
    ) -> Option<To> {
        match reader {
            Reader::Author => {
                let author = self.author.as_deref()?;
                Some(match joint.and_then(|joint| joint.call.clone()) {
                    Some(call) => To::called(author, call),
                    None => To::piece(author, [pr.clone()]),
                })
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
                    position: None,
                };
            };
            let author = task.developer(pr, &gone).unwrap_or(MANAGER);
            let lead = task.lead_beside(author, &gone).unwrap_or(MANAGER);
            let linked = task.prs.get(pr).is_some_and(|linker| linker == author);
            let member = roster.by_session(author).filter(|_| linked);
            let inside = !task.outside.contains_key(pr);
            Hearers {
                author: inside.then(|| author.to_owned()),
                lead: lead.to_owned(),
                let_go: task.is_let_go(pr),
                position: member
                    .map(|member| CompanyRoles::position_of(&member.role).to_owned()),
            }
        })
    }
}
