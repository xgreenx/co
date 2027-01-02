//! How far a plan row is, and what has to happen next: worked out from how the row stands and from its requests.

use std::fmt;

use co_core::{
    At,
    Group,
    PullRequestRef,
    TEAM_LEAD,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Comes,
    Does,
    Mover,
    OwnerCell,
    RowState,
    Wait,
    WordLack,
};
use crate::{
    called::called,
    steps::{
        OpenStep,
        Steps,
    },
};

/// How far a row is, from what stands still to what is almost done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The owner's stop holds it.
    Stopped,
    /// It cannot go on until something else has come, or a person holds it.
    Waiting,
    /// Nobody began it.
    NotStarted,
    /// Its member works on it.
    Working,
    /// A request of it lacks an approve or the end of its checks.
    InReview,
    /// Its requests are approved, and their checks passed.
    ReadyToMerge,
    /// Its requests merged, and the program that serves lacks one of them.
    Unreleased,
    /// Its requests merged, and nothing here tells whether one of them serves.
    Merged,
    /// All that merged of it serves, and its member has not ended it yet.
    Live,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Stopped => "stopped",
            Stage::Waiting => "waiting",
            Stage::NotStarted => "not started",
            Stage::Working => "working",
            Stage::InReview => "in review",
            Stage::ReadyToMerge => "ready to merge",
            Stage::Unreleased => "merged, waits for a version",
            Stage::Merged => "merged",
            Stage::Live => "live",
        })
    }
}

/// A request linked to a row, neither closed nor taken off it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowRequest {
    /// Its link.
    pub pr: PullRequestRef,
    /// How it stands.
    pub stands: Requested,
}

/// How a row's request stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requested {
    /// It is open and its author still writes it.
    Draft,
    /// It is a finished draft that waits for a place among the ready ones of its repository.
    InLine,
    /// It is another member's, who took this row's change in and has to finish the request, or to mend or answer something
    /// there.
    TakenIn {
        /// Whether it is a draft.
        draft: bool,
    },
    /// It is open for its reviewers.
    Open(Mover),
    /// It merged.
    Merged(Served),
}

impl Requested {
    /// This, for a row whose change another member took into the request: what its author has to do there is not work of the
    /// row's own member.
    #[must_use]
    pub fn taken_in(self) -> Requested {
        match self {
            Requested::Draft | Requested::InLine => Requested::TakenIn { draft: true },
            Requested::Open(Mover::Author(_)) => Requested::TakenIn { draft: false },
            stands => stands,
        }
    }
}

/// Whether what serves holds a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    /// It does.
    Held,
    /// No serving version has it yet.
    Lacking,
    /// Nothing here tells: a site, a service or a contract is deployed after its merge.
    Untold,
}

/// What has to happen next for a row to go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// The owner lifts the stop; then this comes.
    Lift(Box<Next>),
    /// What it waits for comes, or who holds it lets it go.
    Come(Wait),
    /// Somebody begins it, in words.
    Begin(String),
    /// Its member opens a request.
    Write,
    /// Its member builds this step: what merged so far serves, and more is to come.
    Build(OpenStep),
    /// Its member makes a draft ready.
    Finish,
    /// A place among the ready requests of its repository is free.
    Place,
    /// Whoever took its change into a request of theirs finishes, mends or answers that.
    Theirs,
    /// Its member mends a check that failed.
    Mend,
    /// Its member takes in the branch that a request goes into, with which it conflicts.
    Solve,
    /// Its member hands a request in.
    HandIn,
    /// Its member answers the changes a reviewer asks for.
    Answer,
    /// These groups approve; any reviewer, where none is named.
    Approve(Vec<Group>),
    /// The checks end.
    Check,
    /// What keeps back its merge alone passes, in words.
    Rests(String),
    /// It is merged.
    Merge,
    /// A version that holds it serves.
    Serve,
    /// It ends by itself, or its member goes on with its next part: nobody can tell which version holds it.
    Confirm,
    /// It is live and ends by itself, or its member goes on with its next part.
    Look,
}

/// What the owner reads of how a row stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerWords {
    /// The words.
    pub says: String,
    /// Whether they end where a list of what the row waits for follows.
    pub lists: bool,
}

/// Where a row stands: what comes next, and how many of its requests merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stood {
    /// What comes next, which says the stage.
    pub next: Next,
    /// How many of its requests merged.
    pub merged: usize,
    /// How many requests it has.
    pub requests: usize,
    /// When something of it last changed; none before anything did.
    pub moved: Option<At>,
    /// Whether it waits for something else first, whatever its own requests need.
    pub waits: bool,
}

impl Next {
    /// What comes next for an open row in `state` with these requests and `steps`. One that waits goes by a request of its
    /// own while one is open.
    pub fn of(
        state: &RowState<'_>,
        requests: &[RowRequest],
        steps: Option<&Steps>,
    ) -> Next {
        let going = requests
            .iter()
            .any(|one| !matches!(one.stands, Requested::Merged(_)));
        match state {
            RowState::Held(words) => Next::Come(Wait::State(words.clone())),
            RowState::Waits { wait, .. } if !going => Next::Come(wait.clone()),
            RowState::Ready(who) => Next::by_requests(requests, steps)
                .unwrap_or_else(|| Next::Begin(Next::begun_by(who.as_ref()))),
            RowState::Waits { .. }
            | RowState::Taken(_)
            | RowState::InReview { .. }
            | RowState::Done
            | RowState::Dropped => {
                Next::by_requests(requests, steps).unwrap_or(Next::Write)
            }
        }
    }

    /// Who begins a row whose owner cell reads `who`.
    fn begun_by(who: Option<&OwnerCell<'_>>) -> String {
        match who {
            Some(OwnerCell::Free(role)) => format!("any free {role} may begin it"),
            Some(OwnerCell::Wish(name) | OwnerCell::Took { by: name, .. }) => {
                format!("{name} may begin it")
            }
            Some(OwnerCell::Only(names)) => {
                format!("only {} may begin it", names.join(" or "))
            }
            None => "its plan names nobody who may begin it".to_owned(),
        }
    }

    /// The words for the owner. They name no work of a member's, such as to tell that a hold is over, and leave what the
    /// row waits for to the list behind them.
    pub fn for_owner(&self) -> OwnerWords {
        let whole = |says| OwnerWords { says, lists: false };
        match self {
            Next::Lift(next) => OwnerWords {
                says: format!("Stopped by you. Before that {}", next.stood()),
                lists: matches!(**next, Next::Come(Wait::For(_))),
            },
            Next::Come(Wait::For(_)) => OwnerWords {
                says: "waits for".to_owned(),
                lists: true,
            },
            Next::Come(wait @ Wait::State(_)) => whole(wait.to_string()),
            Next::Come(Wait::Word { lacks, .. }) => {
                let all = |is: fn(&WordLack) -> bool| lacks.iter().all(is);
                let says = if all(WordLack::is_the_owners) {
                    "waits for your answer on what it does otherwise than you said"
                } else if lacks.iter().any(WordLack::is_read_first) {
                    "waits until a second reader has held it against your words"
                } else if all(WordLack::is_asked) {
                    "waits until a second person has said whether older words of yours settle what it does otherwise"
                } else {
                    "waits until its lead has said what it does otherwise than you said"
                };
                whole(says.to_owned())
            }
            Next::Build(step) => whole(format!(
                "is being written, step {} of {}",
                step.number, step.all
            )),
            next => whole(next.to_string()),
        }
    }

    /// How the row stood before the owner's stop, in words for the owner.
    fn stood(&self) -> String {
        let words = match self {
            Next::Lift(next) => return next.stood(),
            Next::Come(Wait::State(state)) => return format!("it was {state}"),
            Next::Rests(why) => return format!("it was approved: {why}"),
            Next::Build(step) => {
                return format!(
                    "it was being written, step {} of {}",
                    step.number, step.all
                )
            }
            Next::Approve(groups) if !groups.is_empty() => {
                return format!(
                    "it waited for the approval of {}",
                    Next::approvers(groups)
                );
            }
            Next::Come(Wait::For(_)) => "it waited for",
            Next::Come(Wait::Word { .. }) => {
                "it waited for what it does otherwise than you said"
            }
            Next::Begin(_) => "nobody had begun it",
            Next::Write => "it was being written",
            Next::Finish => "it was a draft, not finished yet",
            Next::Place => {
                "it was finished and waited for a place among the requests in review"
            }
            Next::Theirs => {
                "it was finished and went on with the request that took it in"
            }
            Next::Mend => "a check had failed, and it was being mended",
            Next::Solve => {
                "it conflicted with the branch it goes into, and that was being solved"
            }
            Next::HandIn => "its member was about to hand it in",
            Next::Answer => "a reviewer had asked for changes, and they were being made",
            Next::Approve(_) => "it waited for a reviewer to approve its newest version",
            Next::Check => "it was approved, and its checks still ran",
            Next::Merge => "it was approved, to be merged next",
            Next::Serve => "it was merged and waited for the next version of co",
            Next::Confirm => "it was merged, to end by itself",
            Next::Look => "it was live",
        };
        words.to_owned()
    }

    /// Who approves for `groups`: `a developer and an architect or a team lead`.
    fn approvers(groups: &[Group]) -> String {
        let one = |role: &String| {
            let name = called(role).to_string();
            let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            format!("{article} {name}")
        };
        let group =
            |group: &Group| group.iter().map(one).collect::<Vec<_>>().join(" or ");
        groups.iter().map(group).collect::<Vec<_>>().join(" and ")
    }

    /// This, for a row that the owner's stop holds.
    #[must_use]
    pub fn stopped(self) -> Next {
        match self {
            Next::Lift(_) => self,
            next => Next::Lift(Box::new(next)),
        }
    }

    /// What `requests` need next, the one furthest behind first, and once all merged and none waits for a version, what
    /// `steps` have still to build; none without any request.
    fn by_requests(requests: &[RowRequest], steps: Option<&Steps>) -> Option<Next> {
        let next = requests
            .iter()
            .map(|one| Next::from(&one.stands))
            .min_by_key(Next::rank)?;
        Some(match (next, steps.and_then(Steps::to_build)) {
            (Next::Confirm | Next::Look, Some(step)) => Next::Build(step),
            (next, _) => next,
        })
    }

    /// The order in which a row's requests say what comes next.
    fn rank(&self) -> u8 {
        match self {
            Next::Solve => 0,
            Next::Mend => 1,
            Next::Answer => 2,
            Next::Approve(_) => 3,
            Next::HandIn => 4,
            Next::Check => 5,
            Next::Rests(_) => 6,
            Next::Merge => 7,
            Next::Finish => 8,
            Next::Place => 9,
            Next::Theirs => 10,
            Next::Serve => 11,
            Next::Confirm => 12,
            Next::Look => 13,
            Next::Lift(_)
            | Next::Come(_)
            | Next::Begin(_)
            | Next::Write
            | Next::Build(_) => 14,
        }
    }

    /// The stage of a row that needs this next.
    pub fn stage(&self) -> Stage {
        match self {
            Next::Lift(_) => Stage::Stopped,
            Next::Come(_) | Next::Place | Next::Rests(_) => Stage::Waiting,
            Next::Begin(_) => Stage::NotStarted,
            Next::Write | Next::Build(_) | Next::Finish | Next::Mend | Next::Solve => {
                Stage::Working
            }
            Next::Answer
            | Next::Approve(_)
            | Next::HandIn
            | Next::Check
            | Next::Theirs => Stage::InReview,
            Next::Merge => Stage::ReadyToMerge,
            Next::Serve => Stage::Unreleased,
            Next::Confirm => Stage::Merged,
            Next::Look => Stage::Live,
        }
    }
}

impl From<&Mover> for Next {
    fn from(mover: &Mover) -> Next {
        match mover {
            Mover::Author(Does::Finish) => Next::Finish,
            Mover::Author(Does::Solve) => Next::Solve,
            Mover::Author(Does::Mend) => Next::Mend,
            Mover::Author(Does::Answer) => Next::Answer,
            Mover::Author(Does::Clear | Does::Review | Does::HandIn) => Next::HandIn,
            Mover::Reviewers(groups) => Next::Approve(groups.clone()),
            Mover::Lead => Next::Approve(vec![vec![TEAM_LEAD.to_owned()]]),
            Mover::Holder => {
                Next::Rests("is held by a member, who lets it go".to_owned())
            }
            Mover::Nobody(
                comes @ (Comes::Lift | Comes::Other(_) | Comes::Answer | Comes::Base),
            ) => Next::Rests(comes.to_string()),
            Mover::Nobody(Comes::Checks | Comes::Lints | Comes::GitHub) => Next::Check,
            Mover::Nobody(Comes::Merge)
            | Mover::Merger
            | Mover::Manager
            | Mover::Owner => Next::Merge,
        }
    }
}

impl From<&Requested> for Next {
    fn from(stands: &Requested) -> Next {
        match stands {
            Requested::Draft => Next::Finish,
            Requested::InLine => Next::Place,
            Requested::TakenIn { .. } => Next::Theirs,
            Requested::Open(mover) => Next::from(mover),
            Requested::Merged(Served::Lacking) => Next::Serve,
            Requested::Merged(Served::Untold) => Next::Confirm,
            Requested::Merged(Served::Held) => Next::Look,
        }
    }
}

impl fmt::Display for Next {
    /// What comes next and who does it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Next::Lift(next) => write!(
                f,
                "goes on once the owner lifts the stop; it stood at: {}: {next}",
                next.stage()
            ),
            Next::Come(wait) if wait.is_followed() => write!(f, "{wait}"),
            Next::Come(wait) => write!(f, "{wait}; {}", wait.ended_by()),
            Next::Begin(ready) => f.write_str(ready),
            Next::Write => f.write_str("is being written"),
            Next::Build(step) => {
                write!(f, "its next step is being written: {}", step.text)
            }
            Next::Finish => f.write_str("is a draft that its member finishes"),
            Next::Place => {
                f.write_str("is finished, waits for a place among the requests in review")
            }
            Next::Theirs => {
                f.write_str("is finished, goes on with the request that took it in")
            }
            Next::Mend => f.write_str("a check failed, which its member mends"),
            Next::Solve => f.write_str(
                "conflicts with the branch it goes into, which its member takes in",
            ),
            Next::HandIn => f.write_str("its member hands it in"),
            Next::Rests(why) => f.write_str(why),
            Next::Answer => {
                f.write_str("its member makes the changes that a reviewer asked for")
            }
            Next::Approve(groups) if groups.is_empty() => {
                f.write_str("waits for a reviewer to approve its newest version")
            }
            Next::Approve(groups) => {
                write!(f, "waits for the approval of {}", Next::approvers(groups))
            }
            Next::Check => f.write_str("is approved, its checks still run"),
            Next::Merge => f.write_str("is approved, is merged next"),
            Next::Serve => f.write_str("is merged, waits for the next version of co"),
            Next::Confirm => f.write_str("is merged and ends by itself"),
            Next::Look => f.write_str("is live and ends by itself"),
        }
    }
}

impl Stood {
    /// Where an open row in `state` stands with these requests and `steps`, which last changed at `moved`.
    pub fn of(
        state: &RowState<'_>,
        requests: &[RowRequest],
        steps: Option<&Steps>,
        moved: Option<At>,
    ) -> Stood {
        let merged = requests
            .iter()
            .filter(|one| matches!(one.stands, Requested::Merged(_)));
        Stood {
            next: Next::of(state, requests, steps),
            merged: merged.count(),
            requests: requests.len(),
            moved,
            waits: matches!(state, RowState::Waits { .. }),
        }
    }

    /// Whether it leaves the member of a row with these `requests` something to do. One that waits doesn't. A draft among
    /// them does until its member hands it in, whatever another waits for.
    pub fn writes(&self, requests: &[RowRequest]) -> bool {
        if self.waits {
            return false;
        }
        match self.next {
            Next::Begin(_)
            | Next::Write
            | Next::Build(_)
            | Next::Mend
            | Next::Solve
            | Next::Finish
            | Next::HandIn
            | Next::Answer => true,
            Next::Lift(_) | Next::Come(_) => false,
            Next::Place
            | Next::Theirs
            | Next::Approve(_)
            | Next::Check
            | Next::Rests(_)
            | Next::Merge
            | Next::Serve
            | Next::Confirm
            | Next::Look => requests.iter().any(|one| one.stands == Requested::Draft),
        }
    }
}
