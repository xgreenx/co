//! A member's next moves on open tasks, the asks it owes an answer, the closed tasks it owes its answer on and its
//! move PRs red at their head: what `co next` prints, each task read as the owner watch reads it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Beginning as _,
    Body,
    Build,
    ChangeName,
    CompanyRoles,
    DecisionId,
    DifferenceId,
    FindingId,
    MANAGER,
    Minute,
    NoteId,
    OneLine as _,
    PrState,
    PullRequestRef,
    Refusal,
    Refuses,
    StaffLimits,
    SubjectError,
    TEAM_LEAD,
    TaskId,
    company::OWNER,
    daemon::Route,
};
use co_github::{
    ByPr,
    Gh,
};
use co_ledger::{
    decisions::{
        Because,
        Difference,
        DifferencePlans,
        DifferenceStates,
        KeptLedger,
        Ledger,
        Mark,
        Moment,
        OrderWords,
        People,
        Saying,
        Scales,
        Source,
    },
    notes::{
        self,
        Notes,
    },
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::KeptStaff,
    msg::{
        acted::LeftOf,
        taken::{
            ByMember,
            TakenBy,
            Takers,
        },
    },
    question::{
        RaisedRoute,
        Waiting,
        Waits,
    },
    queue::{
        HeldPr,
        HoldsRoute,
        Item,
        OpenRoute,
    },
};
use co_store::{
    Mover,
    Movers,
    OrderWord,
    Row,
    Wait,
    Waits as RowWaits,
    WordLack,
    action::Action,
    order::Subtask,
    raised::TaskQuestions,
    roster::{
        Absent,
        Roster,
        RosterError,
    },
    settings::Settings,
    spec::{
        Building,
        Spec,
    },
    stamp::UtcDay as _,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        ByThread,
        Carries,
        MergeState,
        Merger,
        Merges,
        Moves,
        Needs,
        Of,
        Step,
        Task,
        TaskFile,
        Tasks,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    conflicts::{
        Conflicts,
        ConflictsTold,
    },
    duty::{
        PassError,
        Records,
    },
    standings::{
        OpenRequests,
        PERIOD,
        Told,
        ToldBy,
    },
    unjudged::Unjudged,
};

/// Tells the questions that a member can take on.
pub trait WaitingQuestions: Send + Sync {
    /// Each research that a question of somebody else waits at, that nobody works on and that the member of `session` is free
    /// for, the one that waits longest first.
    fn unanswered(&self, session: &str) -> Result<Vec<Action>, Refusal>;
}

/// `watch.next`: what waits on the caller.
pub struct NextRoute;

impl Route for NextRoute {
    const NAME: &'static str = "watch.next";
    type Ask = ();
    type Answer = Next;
    const WRITES: bool = false;
}

/// The daemon's answer to [`NextRoute`], from what it keeps: it asks GitHub nothing.
pub struct Nexts {
    /// The store.
    pub store: Arc<ReadStore>,
    /// The tasks as the daemon keeps them.
    pub staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    pub settings: Settings,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// Whose move each open request waits for.
    pub movers: Arc<dyn Movers>,
    /// The members' holds on pull requests.
    pub holds: Arc<dyn Answer<HoldsRoute>>,
    /// The caller's open items.
    pub items: Arc<dyn Answer<OpenRoute>>,
    /// The tasks' questions.
    pub questions: Arc<dyn Waits>,
    /// Those that hold a task's moves.
    pub raised: Arc<dyn Answer<RaisedRoute>>,
    /// The decisions.
    pub ledger: KeptLedger,
    /// Who has the caller's messages.
    pub taken: Arc<dyn Takers>,
    /// The questions that nobody works on.
    pub unanswered: Arc<dyn WaitingQuestions>,
    /// The duties' records, for the conflicts.
    pub records: Records,
}

impl Answer<NextRoute> for Nexts {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Next, Refusal> {
        let items = self.items.answer(asking, ())?;
        let conflicts = self.records.told::<Conflicts<Gh>>().inspect_err(|error| {
            tracing::warn!(%error, "co_watch::next::Nexts::answer: the conflicts were not read");
        });
        let ledger = self.ledger.read().inspect_err(|error| {
            tracing::warn!(%error, "co_watch::next::Nexts::answer: the decisions were not read");
        });
        let told = self.standings.told();
        let set = self.settings.now();
        let reads = Reads {
            ledger: ledger.as_ref().ok().map(|read| &*read.ledger),
            store: &self.store,
            staff: Some(&self.staff),
            limits: &set.limits,
            build: &set.build,
            asks_word: set.config.routing.asks_word,
            told: Some(told.by(&set.config)),
            movers: Some(&*self.movers),
            conflicts: conflicts.as_ref().ok(),
            holds: &|prs| self.holds.answer(asking, prs),
            questions: &|tasks| self.raised.answer(asking, tasks),
        };
        let next = Next::of(asking.session.as_str(), &reads, items)?;
        let next = next.asked(self.questions.waiting(asking.member.as_str()));
        let unanswered = self.unanswered.unanswered(asking.member.as_str());
        let unanswered = unanswered.inspect_err(|error| {
            tracing::warn!(%error, "co_watch::next::Nexts::answer: the questions that nobody works on were not read");
        });
        let unjudged = self.unjudged(asking).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_watch::next::Nexts::answer: the notes that wait were not read");
            Vec::new()
        });
        Ok(Next {
            unjudged,
            taken: self.taken.taken(asking.member.as_str())?,
            unanswered: unanswered.unwrap_or_default(),
            ..next
        })
    }
}

impl Nexts {
    /// The notes that wait too long, for a team lead alone.
    fn unjudged(&self, asking: &Asking) -> Result<Vec<LateNote>, PassError> {
        let roster = self.store.roster()?;
        let leads = roster
            .by_session(asking.member.as_str())
            .is_some_and(|member| CompanyRoles::position_of(&member.role) == TEAM_LEAD);
        if !leads {
            return Ok(Vec::new());
        }
        let now = self.store.now();
        let readings = self.records.told::<Unjudged>()?.unwrap_or_default();
        let spent = readings.spent == Some(now.utc_day());
        Ok(LateNote::of(&Notes::of(&*self.store)?, spent, now))
    }
}

/// A move a member owes on an open task, on one of its changes or on the task itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MoveLine", into = "MoveLine")]
pub struct Move {
    /// The task's id.
    pub task: String,
    /// The change, by its PR where it has one; none for a move on the task itself.
    pub pr: Option<ChangeName>,
    /// Why it is the member's: each reason the owner watch gives.
    pub why: Vec<String>,
}

/// A move on the wire.
#[derive(Serialize, Deserialize)]
struct MoveLine {
    task: String,
    /// The PR's link or the change's number; empty for a move on the task itself.
    pr: String,
    /// Each reason, that name before it, joined by `; `.
    why: String,
}

impl From<Move> for MoveLine {
    fn from(Move { task, pr, why }: Move) -> MoveLine {
        let link = pr.as_ref().map(|pr| format!("{pr}: ")).unwrap_or_default();
        MoveLine {
            task,
            why: format!("{link}{}", why.join(&format!("; {link}"))),
            pr: pr.map(|pr| pr.to_string()).unwrap_or_default(),
        }
    }
}

impl TryFrom<MoveLine> for Move {
    type Error = SubjectError;

    /// A reason on the task itself may hold a `; ` of its own, so such a line reads as one.
    fn try_from(MoveLine { task, pr, why }: MoveLine) -> Result<Move, SubjectError> {
        if pr.is_empty() {
            return Ok(Move {
                task,
                pr: None,
                why: vec![why],
            });
        }
        let (link, next) = (format!("{pr}: "), format!("; {pr}: "));
        let whys = why.strip_prefix(&link).unwrap_or(&why);
        Ok(Move {
            task,
            why: whys.split(&next).map(str::to_owned).collect(),
            pr: Some(pr.parse()?),
        })
    }
}

/// What GitHub did not tell of a PR, so `co next` cannot say whether it waits on the member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unknown {
    /// Its merge state, which says whether its merge or its author moves next.
    Merge,
    /// The files it changes, which say whose merge it is.
    Files,
    /// Who holds it, which says whether anybody merges it.
    Holds,
    /// How CI stands at its head.
    Ci,
    /// Which earlier verdicts count at its head, which says whose move it is.
    Carry,
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unknown::Merge => "GitHub did not tell its merge state, so its move may be another's",
            Unknown::Files => "GitHub did not list its files, so whose merge it is is not known",
            Unknown::Holds => "its holds were not read, so whether it may merge is not known",
            Unknown::Ci => "GitHub did not tell how CI stands at its head",
            Unknown::Carry => "GitHub did not tell which earlier verdicts count, so whose move it is is not known",
        })
    }
}

/// A PR of an open task whose state GitHub did not tell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    /// The task's id.
    pub task: String,
    /// The PR.
    pub pr: PullRequestRef,
    /// What GitHub did not tell.
    pub unknown: Unknown,
}

/// An open PR that conflicts with its base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflicting {
    /// The task's id.
    pub task: String,
    /// The PR.
    pub pr: PullRequestRef,
    /// Who mends it, by name.
    pub author: String,
    /// When the conflict was seen first.
    pub since: Timestamp,
}

impl fmt::Display for Conflicting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let since = Minute(self.since);
        write!(
            f,
            "{}: {}, {} mends it, since {since} UTC",
            self.task, self.pr, self.author
        )
    }
}

/// The features of a task that no row builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unbuilt {
    /// The task's id.
    pub task: String,
    /// Their names, in the order of its `spec.md`.
    pub features: Vec<String>,
}

impl fmt::Display for Unbuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unbuilt { task, features } = self;
        write!(
            f,
            "{task}: {}: give each a row that names it",
            features.join(", ")
        )
    }
}

/// A decision of which nobody has said yet what it asks to be built.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaid {
    /// The task that recorded it.
    pub task: String,
    /// The decision.
    pub id: DecisionId,
    /// What it settles.
    pub settles: String,
}

impl fmt::Display for Unsaid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unsaid { task, id, settles } = self;
        write!(
            f,
            "{task}: {id}: {settles}: co decision work {id} --feature <none or names>, or --features <file>"
        )
    }
}

/// An order of the owner's with sentences that have no place yet: what becomes of them is not said, or a further decision was to
/// take them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unplaced {
    /// The order.
    pub order: DecisionId,
    /// The numbers of the sentences that somebody has to give a place.
    pub sentences: Vec<usize>,
    /// The differences that get their sentences a place once a second person confirms the older decision behind each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unconfirmed: Vec<DifferenceId>,
}

impl fmt::Display for Unplaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unplaced {
            order,
            sentences,
            unconfirmed,
        } = self;
        write!(f, "{order}")?;
        if !sentences.is_empty() {
            let numbers: Vec<String> =
                sentences.iter().map(ToString::to_string).collect();
            write!(
                f,
                ", sentences {}: `co decision word {order}` with `--settled`, `--no-wish` or `--not-built`, or a feature that \
                 builds them by `co decision work`. `co decision show {order}` has the words",
                numbers.join(", ")
            )?;
        }
        for id in unconfirmed {
            write!(
                f,
                "; {id} waits for a second person, who says whether older words settle its sentence: give that one no other \
                 place meanwhile"
            )?;
        }
        Ok(())
    }
}

/// A line of the owner's words in a task's intake that no decision holds, and that two people did not call plain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undecided {
    /// The task whose intake holds it.
    pub task: String,
    /// The line, as a decision cites it.
    pub source: String,
    /// The owner's words on it.
    pub words: String,
    /// The word that it holds no decision, which waits for a second person; none while nobody said why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

/// How many characters of the owner's words an undecided line shows: the line in the intake holds the rest.
const UNDECIDED_SHOWN: usize = 100;

impl fmt::Display for Undecided {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Undecided {
            task,
            source,
            words,
            mark,
        } = self;
        write!(
            f,
            "{task}: {source}: \"{}\"",
            words.first_words(UNDECIDED_SHOWN)
        )?;
        match mark {
            Some(mark) => write!(f, ": {mark}; it waits for a second person"),
            None => Ok(()),
        }
    }
}

/// A line of the owner's words that somebody said holds no decision, waiting for the member to confirm it as the second
/// person, with all that the member reads for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marked {
    /// The task whose intake holds it.
    pub task: String,
    /// The line, as a decision cites it.
    pub source: String,
    /// The owner's words on it, whole.
    pub words: String,
    /// The word that waits.
    pub mark: Mark,
    /// The owner's words of the decision it is said to confirm; none where it names none, or one whose words
    /// `co decision show` gives to its members alone.
    #[serde(default)]
    pub beside: Option<String>,
}

impl fmt::Display for Marked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Marked {
            task,
            source,
            words,
            mark,
            beside,
        } = self;
        write!(f, "{task}: {source}: \"{words}\": {mark}")?;
        match (beside, &mark.because) {
            (Some(beside), _) => write!(f, ", \"{beside}\"")?,
            (None, Because::Confirms(id)) => write!(f, ", co decision show {id}")?,
            (None, _) => {}
        }
        write!(
            f,
            "; co decision confirm {source}, or tell {} what it decides",
            mark.by
        )
    }
}

/// Who a member is to the words of a task that wait for a second person.
#[derive(Clone, Copy)]
struct Second<'s> {
    /// The member's name.
    name: &'s str,
    /// The name of the task's lead; none where it has none.
    lead: Option<&'s str>,
    /// Whether the member is that lead.
    leads: bool,
    /// Whether the member manages the task.
    manages: bool,
    /// Whether the member is a manager: the standing one, or of any open task.
    manager: bool,
}

impl Second<'_> {
    /// Whether the member confirms the word of `by`, none in a line older than the recorder: as the task's lead what
    /// somebody else said; as a manager what the lead said, or what another said where the task has no lead.
    fn confirms(self, by: Option<&str>) -> bool {
        by != Some(self.name)
            && match (self.leads, self.lead) {
                (true, _) => true,
                (false, Some(lead)) => self.manager && by == Some(lead),
                (false, None) => self.manager && by.is_some(),
            }
    }
}

/// A decision that asks for nothing to be built, waiting for the member to confirm it as the second person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unconfirmed {
    /// The task that recorded it.
    pub task: String,
    /// The decision.
    pub id: DecisionId,
    /// What it settles.
    pub settles: String,
    /// Who said it asks for nothing; none in a line older than the recorder.
    pub by: Option<String>,
}

impl fmt::Display for Unconfirmed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unconfirmed {
            task,
            id,
            settles,
            by,
        } = self;
        let by = by
            .as_deref()
            .map(|by| format!(" by {by}"))
            .unwrap_or_default();
        write!(
            f,
            "{task}: {id}: {settles}: said to ask for nothing{by}; co decision confirm {id}, or co decision work {id} \
             --features <file>"
        )
    }
}

/// A member's next moves, the questions and asks waiting on it, the answers it owes on what it
/// learned, its move PRs red at their head, and the PRs
/// GitHub did not tell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Next {
    /// The open questions it answers, and its own that wait too long: those first.
    #[serde(default)]
    pub questions: Vec<Waiting>,
    /// The moves, task by task in id order, each in the order the owner watch lists them.
    pub moves: Vec<Move>,
    /// The asks it owes an answer, as its queue holds them: each an [`Item::Ask`].
    pub asks: Vec<Item>,
    /// The closed tasks it has not said yet what it learned on, as its queue holds them.
    pub learned: Vec<TaskId>,
    /// The PRs at their merge turn that wait on a hold, on the tasks it manages and among those it wrote.
    #[serde(default)]
    pub held: Vec<Halted>,
    /// Its move PRs whose CI at their head failed on a check that ran.
    pub red: Vec<PullRequestRef>,
    /// The PRs whose move or CI GitHub did not tell.
    pub unread: Vec<Unread>,
    /// The conflicts of its own requests and of those of the tasks it leads.
    #[serde(default)]
    pub conflicts: Vec<Conflicting>,
    /// Whether nobody could say which requests conflict.
    #[serde(default)]
    pub conflicts_unread: bool,
    /// How far what GitHub told is behind; none while it is fresh.
    #[serde(default)]
    pub behind: Option<Behind>,
    /// Those of the tasks it leads.
    #[serde(default)]
    pub unbuilt: Vec<Unbuilt>,
    /// Those of the tasks it leads.
    #[serde(default)]
    pub unsaid: Vec<Unsaid>,
    /// Those it confirms as the second person: as the lead what a manager said, as a manager what the lead said.
    #[serde(default)]
    pub unconfirmed: Vec<Unconfirmed>,
    /// The differences from orders that an older decision of the owner's is said to settle, which it confirms as the second person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older: Vec<DifferenceId>,
    /// As a manager: those that nobody is left to confirm, so that the owner has to be asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unseconded: Vec<DifferenceId>,
    /// The findings of the separate reader that are called no difference, which it confirms as the second person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<FindingId>,
    /// As a manager: those that nobody is left to confirm.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lone_findings: Vec<FindingId>,
    /// The owner's lines said to hold no decision that it confirms as the second person.
    #[serde(default)]
    pub marked: Vec<Marked>,
    /// The owner's lines in the intake of the tasks it manages that no decision holds, without those of `marked`.
    #[serde(default)]
    pub undecided: Vec<Undecided>,
    /// Who has a message of its own and says no more to it, of the last while.
    #[serde(default)]
    pub taken: Vec<TakenBy>,
    /// The open rows that it took and can go on with now, and for which no request shows yet that they were begun.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<Subtask>,
    /// The open rows that it took and that wait for nothing but its own question to the owner about a point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resting: Vec<Resting>,
    /// The rows of the tasks it leads that rest until the word on the owner's orders behind them is whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unworded: Vec<Resting>,
    /// For a manager: the owner's orders with a sentence that has no place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unplaced: Vec<Unplaced>,
    /// The researches of its role where a question waits that nobody works on, while it is free for one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unanswered: Vec<Action>,
    /// For a team lead: the notes that wait for their reader for a day, or because the day's dollars are spent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unjudged: Vec<LateNote>,
    /// The rows that others took in the last while on the tasks it leads, or manages where nobody leads them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowTaken>,
    /// The owner's hold line while one stands; none while work goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
}

/// How long a note waits for its reader before a team lead hears of it.
const LATE: SignedDuration = SignedDuration::from_hours(24);

/// A note that its reader has not read yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateNote {
    /// The note.
    pub id: NoteId,
    /// Since when it waits.
    pub since: At,
    /// Whether it waits for the next day, as the readings of this one cost all that they may.
    pub spent: bool,
    /// The message it rests on, which a team lead may not be able to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl LateNote {
    /// Those of `notes` that a team lead hears of at `now`; `spent` where no reading begins today any more.
    fn of(notes: &Notes, spent: bool, now: Timestamp) -> Vec<LateNote> {
        let late = notes.waiting().map(|standing| LateNote {
            id: standing.note.id,
            since: standing
                .moved
                .as_ref()
                .map_or(standing.note.at, |moved| moved.at),
            spent,
            message: match &standing.note.form.source {
                notes::Source::Message { id, .. } => Some(id.clone()),
                _ => None,
            },
        });
        let is_late =
            |one: &LateNote| spent || now.duration_since(one.since.into()) >= LATE;
        late.filter(is_late).collect()
    }
}

impl fmt::Display for LateNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LateNote {
            id,
            since,
            spent,
            message,
        } = self;
        write!(f, "{id} waits for its reader since {since}: ")?;
        match (spent, message) {
            (true, _) => write!(
                f,
                "the readings of today cost all that they may, so it is read tomorrow"
            ),
            (false, None) => write!(f, "`co memory read {id}` reads it by hand"),
            (false, Some(message)) => write!(
                f,
                "whoever may open {message} reads it by hand, by `co memory read {id}`"
            ),
        }
    }
}

/// A row that rests until its member asks the owner about a point that it would build otherwise than he said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resting {
    /// The row.
    pub row: Subtask,
    /// What it waits for, with the command that ends it, in words.
    pub wait: String,
}

/// A row that a member took in the last while, for whoever leads its task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowTaken {
    /// The row.
    pub row: Subtask,
    /// Who took it, by name.
    pub by: String,
}

impl RowTaken {
    /// How long a take is shown.
    const SHOWN: Duration = Duration::from_secs(60 * 60);

    /// Those of `task` that `member`, one of `roster` above their takers, is shown at `now`.
    fn of(task: &Task, member: &str, roster: &Roster, now: At) -> Vec<RowTaken> {
        let since = now - RowTaken::SHOWN;
        let events = task.events.iter().rev();
        let taken = events
            .take_while(|event| event.at >= since)
            .filter_map(|event| match &event.body {
                Body::Taken(taken) => Some(&**taken),
                _ => None,
            })
            .filter(|taken| task.above(roster, &taken.member).contains(&member));
        let mut taken: Vec<RowTaken> = taken
            .filter_map(|taken| {
                let task = task.id.parse().ok()?;
                let row = Row::id_of(&taken.row).to_owned();
                Some(RowTaken {
                    row: Subtask { task, row },
                    by: taken.name.clone(),
                })
            })
            .collect();
        taken.reverse();
        taken
    }
}

impl fmt::Display for RowTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} by {}", self.row, self.by)
    }
}

/// How far what GitHub told of the open requests is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Behind {
    /// Nothing is read yet.
    Starting,
    /// The last whole read is this many minutes old.
    Minutes(i64),
    /// The last whole read of some of them is this many minutes old, and the others are read.
    Part(i64),
    /// Some of them were never read whole, and the others are read.
    Untold,
}

impl Behind {
    /// The age that is told: a minute past the one that every look which came through stays under.
    const LATE: Duration = PERIOD.saturating_add(Duration::from_secs(60));

    /// How far `told` is behind at `now`.
    pub fn of(told: &Told, now: Timestamp) -> Option<Behind> {
        let Some(at) = told.at() else {
            return Some(Behind::Starting);
        };
        let late = |at: Timestamp| {
            let age = now.duration_since(at);
            (age.unsigned_abs() >= Behind::LATE).then(|| age.as_mins())
        };
        late(at)
            .map(Behind::Minutes)
            .or_else(|| told.lacks_some().then_some(Behind::Untold))
            .or_else(|| late(told.oldest()?).map(Behind::Part))
    }
}

impl fmt::Display for Behind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Behind::Starting => f.write_str(
                "unread: the open requests on GitHub: the daemon has just started and still reads them, so a move may be \
                 missing here",
            ),
            Behind::Minutes(minutes) => write!(f, "what GitHub told of the open requests is {minutes} minutes old"),
            Behind::Part(minutes) => write!(f, "what GitHub told of some open requests is {minutes} minutes old"),
            Behind::Untold => f.write_str(
                "unread: some open requests on GitHub, where a limit is used up or a read failed, so a move may be missing \
                 here",
            ),
        }
    }
}

/// A PR at its merge turn that a member holds back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halted {
    /// The task's id.
    pub task: String,
    /// The hold.
    pub hold: HeldPr,
}

/// Why `co next` has nothing to print.
#[derive(Debug, Error)]
pub enum NextError {
    /// The store did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Who confirms an older decision did not read.
    #[error("the second person of an older decision: {0}")]
    Older(Refusal),
    /// The staff's roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// Nobody told the questions of the open tasks, or the tasks that the daemon keeps did not read.
    #[error(transparent)]
    Questions(#[from] Refusal),
    /// The session is no member.
    #[error(
        "session {0} is neither on the staff nor a member of an open task, so nothing waits on it"
    )]
    Stranger(String),
}

impl Refuses for NextError {}

/// What `co next` reads besides the member's queue: the company's store and what GitHub last told, none for a store
/// whose PRs GitHub does not hold.
pub struct Reads<'r> {
    /// The company's store.
    pub store: &'r ReadStore,
    /// The tasks as the daemon keeps them; none where `store` is read for them.
    pub staff: Option<&'r KeptStaff>,
    /// What the members never take, which says who is off.
    pub limits: &'r StaffLimits,
    /// The settings' folder: the projects, and the tasks whose texts stay with their members.
    pub build: &'r Build,
    /// Whether the company's settings ask for a word on the owner's orders.
    pub asks_word: bool,
    /// What GitHub last told of the open requests, with the settings that tell which reviews each needs.
    pub told: Option<ToldBy<'r>>,
    /// Whose move each open request waits for; none where nobody judges them.
    pub movers: Option<&'r dyn Movers>,
    /// The requests that conflict with their base; none where the record of them did not read.
    pub conflicts: Option<&'r ConflictsTold>,
    /// The decisions; none where they did not read.
    pub ledger: Option<&'r Ledger>,
    /// The holds that stand on the PRs asked, or why nobody tells them.
    pub holds: &'r dyn Fn(Vec<PullRequestRef>) -> Result<Vec<HeldPr>, Refusal>,
    /// The questions asked in some tasks.
    pub questions: &'r dyn Fn(Vec<TaskId>) -> Result<TaskQuestions, Refusal>,
}

impl Reads<'_> {
    /// The requests of `task` whose conflict the author was told of and that are `member`'s to mend, or all where it leads
    /// the task.
    fn conflicting(
        &self,
        task: &Task,
        member: &str,
        Around { roster, gone, .. }: &Around<'_>,
    ) -> Vec<Conflicting> {
        let leads = task.lead(gone) == Some(member);
        let conflicts = task
            .unsettled_prs()
            .filter_map(|pr| {
                Some((pr, self.conflicts?.of(pr)?, task.developer(pr, gone)?))
            })
            .filter(|(_, conflict, _)| !conflict.untold);
        conflicts
            .filter(|(pr, _, author)| leads || *author == member && !task.is_let_go(*pr))
            .map(|(pr, conflict, author)| Conflicting {
                task: task.id.clone(),
                pr: pr.clone(),
                author: roster
                    .by_session(author)
                    .map_or(author, |author| &author.name)
                    .to_owned(),
                since: conflict.since,
            })
            .collect()
    }

    /// The decisions of `task` of which nobody has said yet what they ask to be built.
    fn unsaid(&self, task: &Task) -> Vec<Unsaid> {
        let decisions = self
            .ledger
            .into_iter()
            .flat_map(|ledger| ledger.unsaid(&task.id));
        decisions
            .map(|decision| Unsaid {
                task: task.id.clone(),
                id: decision.id,
                settles: decision.settles.clone(),
            })
            .collect()
    }

    /// The owner's lines in the intake of `task` that no decision holds, sorted into `next`: those that wait for
    /// `second` to confirm that they hold none, and the others where that member manages the task. None where the
    /// decisions did not read.
    fn undecided(
        &self,
        task: &Task,
        second: Second<'_>,
        next: &mut Next,
    ) -> Result<(), NextError> {
        let reads = |ledger: &&Ledger| {
            second.manages || (second.leads || second.manager) && ledger.waits(&task.id)
        };
        let Some(ledger) = self.ledger.filter(reads) else {
            return Ok(());
        };
        let sayings = Saying::all(&self.store.text(&task.id, TaskFile::Intake)?);
        for saying in ledger.undecided(&task.id, &sayings) {
            let Some(line) = Source::intake(&task.id, saying.number) else {
                continue;
            };
            let mark = ledger.mark(&line);
            let (task, source) = (task.id.clone(), line.to_string());
            let words = saying.words.one_line();
            match mark.filter(|mark| second.confirms(Some(&mark.by))) {
                Some(mark) => next.marked.push(Marked {
                    beside: ledger
                        .beside(mark, &task)
                        .map(|decision| decision.words.one_line()),
                    task,
                    source,
                    words,
                    mark: mark.clone(),
                }),
                None if second.manages => next.undecided.push(Undecided {
                    task,
                    source,
                    words,
                    mark: mark.cloned(),
                }),
                None => {}
            }
        }
        Ok(())
    }

    /// Names in `next` the differences that wait for `member` as the second person, where the owner's answers are `states`, and to a
    /// `manager` those that nobody is left for. One whose second person does not read is left out, and the log says so.
    fn older(
        &self,
        tasks: &[Arc<Task>],
        (member, manager): (&str, bool),
        states: &DifferenceStates,
        next: &mut Next,
    ) -> Result<(), NextError> {
        let Some(ledger) = self.ledger.filter(|_| self.asks_word) else {
            return Ok(());
        };
        let waiting = ledger.unconfirmed_differences().into_iter();
        let waiting: Vec<&Difference> =
            waiting.filter_map(|id| ledger.difference(id)).collect();
        if waiting.is_empty() {
            return Ok(());
        }
        let people = People::load(self.store, self.build).map_err(NextError::Older)?;
        let plans = DifferencePlans::of(
            ledger,
            tasks,
            |id| self.store.plan(id),
            waiting.iter().copied(),
        )
        .map_err(NextError::Older)?;
        let projects = OrderWords::<Ledger, ReadStore>::projects(self.build);
        let moment = Moment::at(self.store, self.store.now().utc_day());
        let scales = Scales {
            ledger,
            moment: &moment,
            projects: &projects,
        };
        for one in waiting {
            let rows = ledger.touched_works(one, &plans);
            if !scales.is_unconfirmed(one, &rows, states)
                || !ledger.is_needed(one, &plans, &moment)
            {
                continue;
            }
            let mut candidates = match scales.candidates(one, &rows, &people) {
                Ok(candidates) => candidates,
                Err(error) => {
                    tracing::warn!(id = %one.id, %error, "who confirms an older decision does not read");
                    continue;
                }
            };
            // Whether anybody is left is a manager's to know. The others need no text read but for themselves.
            if !manager {
                candidates.retain(|one| one == member);
            }
            let seconds = scales.readers(one, candidates, &people);
            if seconds.iter().any(|second| second == member) {
                next.older.push(one.id);
            } else if manager && seconds.is_empty() {
                next.unseconded.push(one.id);
            }
        }
        Ok(())
    }

    /// Names in `next` the findings called no difference that wait for `member` as the second person, where `words` say what the rows
    /// of `open` lack by the owner's answers `states`, and to a `manager` those that nobody is left for.
    fn findings(
        &self,
        (open, words): (&[&Task], &OrderWords<'_, &Ledger, ReadStore>),
        (member, manager): (&str, bool),
        states: &DifferenceStates,
        next: &mut Next,
    ) -> Result<(), NextError> {
        let Some(ledger) = self.ledger.filter(|_| words.holds_rows()) else {
            return Ok(());
        };
        let called = ledger.unseconded();
        let tasks: BTreeSet<&str> = called.into_values().map(TaskId::as_str).collect();
        let mut people = None;
        for task in open.iter().filter(|task| tasks.contains(task.id.as_str())) {
            let plan = self.store.plan(&task.id)?;
            let lacks = words.lacks(&task.id, &plan, Some(states));
            let waiting = lacks.values().flatten().filter_map(|lack| match lack {
                WordLack::Unseconded(id) => Some(*id),
                _ => None,
            });
            for id in waiting {
                let (Some((read, finding)), Some((_, by))) =
                    (ledger.finding(id), ledger.explained(id))
                else {
                    continue;
                };
                let people = match &people {
                    Some(people) => people,
                    None => people.insert(
                        People::load(self.store, self.build).map_err(NextError::Older)?,
                    ),
                };
                let seconds = ledger
                    .seconds_of(finding, (by, &read.row.row), self.store, people)
                    .map_err(NextError::Older)?;
                if seconds.iter().any(|second| second == member) {
                    next.findings.push(id);
                } else if manager && seconds.is_empty() {
                    next.lone_findings.push(id);
                }
            }
        }
        Ok(())
    }

    /// The decisions of `task` that ask for nothing to be built and wait for `second` to confirm them.
    fn unconfirmed(&self, task: &Task, second: Second<'_>) -> Vec<Unconfirmed> {
        let decisions = self
            .ledger
            .into_iter()
            .flat_map(|ledger| ledger.unconfirmed(&task.id));
        decisions
            .filter(|(_, by)| second.confirms(*by))
            .map(|(decision, by)| Unconfirmed {
                task: task.id.clone(),
                id: decision.id,
                settles: decision.settles.clone(),
                by: by.map(str::to_owned),
            })
            .collect()
    }
}

/// An ask that waits on the member's answer.
struct Unanswered<'i>(&'i Item);

impl fmt::Display for Unanswered<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Item::Ask { id, from, left, .. } => {
                write!(f, "ask: {id} from {from}, unanswered{}", LeftOf(left))
            }
            Item::Unread { .. } | Item::Learned { .. } => Ok(()),
        }
    }
}

impl Next {
    /// The questions and the asks that wait on the member's answer, a line each as `co next` prints them, the late
    /// questions first.
    pub fn asked_of_it(&self) -> Vec<String> {
        let mut questions: Vec<&Waiting> = self
            .questions
            .iter()
            .filter(|question| question.mine)
            .collect();
        questions.sort_by_key(|question| !question.late);
        let asks = self.asks.iter().map(|ask| Unanswered(ask).to_string());
        questions
            .into_iter()
            .map(ToString::to_string)
            .chain(asks)
            .collect()
    }

    /// What waits on `member`, a session: its moves on each open task, as the owner watch reads them, with the verdicts
    /// a merge of main carried; the asks and owed answers of its `queue`; and its move PRs whose CI at their head
    /// failed on a check that ran. A PR GitHub did not tell of is unread, never passed or nobody's move.
    pub fn of(
        member: &str,
        reads: &Reads<'_>,
        queue: Vec<Item>,
    ) -> Result<Next, NextError> {
        let tasks = match reads.staff {
            Some(staff) => staff.read(|index, _| index.shared())?,
            None => reads.store.tasks()?.tasks,
        };
        let roster = reads.store.roster()?;
        let around = Around {
            gone: roster.gone(reads.limits),
            roster,
            store: reads.store,
        };
        let open: Vec<&Task> = tasks
            .iter()
            .map(|task| &**task)
            .filter(|task| task.open())
            .collect();
        let joined = |task: &&Task| task.members.contains_key(member);
        if around.roster.by_session(member).is_none() && !open.iter().any(joined) {
            return Err(NextError::Stranger(member.to_owned()));
        }
        let manager = around
            .roster
            .by_session(member)
            .is_some_and(|one| one.role == MANAGER)
            || open.iter().any(|task| task.managed_by(member));
        let told = reads.told.map(ToldBy::told);
        let mut carry = told.map(Told::carried);
        let needs: &dyn Needs = reads.told.as_ref().map_or(&ByThread, |told| told);
        let gone = &around.gone;
        let merging = Merging::read(reads, member, gone, &tasks, (&mut carry, needs));
        let mut next = Next {
            conflicts_unread: reads.conflicts.is_none(),
            behind: told.and_then(|told| Behind::of(told, reads.store.now())),
            hold: around.roster.hold.as_ref().map(ToString::to_string),
            ..Next::default()
        };
        for item in queue {
            match item {
                Item::Ask { .. } => next.asks.push(item),
                Item::Learned { task } => next.learned.push(task),
                Item::Unread { .. } => {}
            }
        }
        let ids: Vec<TaskId> = open
            .iter()
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = (reads.questions)(ids)?;
        // Without the decisions nobody knows which row rests, so none is named.
        let none = Ledger::default();
        let words = reads.ledger.map(|ledger| {
            let ledger = if reads.asks_word { ledger } else { &none };
            let projects = OrderWords::<Ledger, ReadStore>::projects(reads.build);
            OrderWords::of(ledger, projects, reads.store, reads.store.now())
                .with_reader(reads.build)
        });
        if let Some(words) = &words {
            (next.own, next.resting) = around.own(&tasks, member, &questions, words)?;
            if let Some(states) = questions.differences() {
                reads.older(&tasks, (member, manager), states, &mut next)?;
                reads.findings((&open, words), (member, manager), states, &mut next)?;
            }
            if let Some(states) = questions.differences().filter(|_| manager) {
                let open = words.open_orders(states).into_iter();
                let unplaced = open.map(|open| Unplaced {
                    order: open.order.id,
                    sentences: open.sentences,
                    unconfirmed: open.unconfirmed,
                });
                next.unplaced = unplaced.collect();
            }
        }
        for task in &open {
            let rows = around.rows(task, member)?;
            let moves = Moves {
                gone,
                rows: &rows,
                merges: &merging,
                questions: &questions,
                now: reads.store.now().into(),
            };
            let owners = task.turns(&mut carry).by(needs).next_owners(&moves);
            let on = owners.on.get(member).into_iter().flatten();
            // What went on to whoever is free is no move of its author's.
            let is_theirs = |pr: &ChangeName| {
                task.self_reviewer(pr) != Some(member) || !task.is_let_go(pr)
            };
            let on = on.filter(|(pr, _)| pr.as_ref().is_none_or(is_theirs));
            next.moves.extend(on.map(|(pr, why)| Move {
                task: task.id.clone(),
                pr: pr.clone(),
                why: why.iter().cloned().collect(),
            }));
            next.conflicts
                .extend(reads.conflicting(task, member, &around));
            next.rows.extend(RowTaken::of(
                task,
                member,
                &around.roster,
                reads.store.now().into(),
            ));
            if task.lead(gone) == Some(member) {
                next.unbuilt.extend(around.unbuilt(task, &tasks)?);
                if let Some(words) = &words {
                    let unworded = around.unworded(task, words, &questions)?;
                    next.unworded.extend(unworded);
                }
                next.unsaid.extend(reads.unsaid(task));
            }
            let roster = &around.roster;
            let name = |session| {
                roster
                    .by_session(session)
                    .map_or(session, |one| one.name.as_str())
            };
            let lead = task.lead(gone);
            let managed = task.managed_by(member);
            let second = Second {
                name: name(member),
                lead: lead.map(name),
                leads: lead == Some(member),
                manages: managed,
                manager,
            };
            next.unconfirmed.extend(reads.unconfirmed(task, second));
            reads.undecided(task, second, &mut next)?;
            next.held.extend(
                merging
                    .held
                    .iter()
                    .filter(|(pr, _)| {
                        managed || task.developer(*pr, gone) == Some(member)
                    })
                    .filter(|(pr, _)| task.prs.contains_key(*pr))
                    .flat_map(|(_, holds)| holds)
                    .map(|hold| Halted {
                        task: task.id.clone(),
                        hold: hold.clone(),
                    }),
            );
            if joined(task) {
                next.unread.extend(merging.unread(task));
                next.unread.extend(owners.unread.iter().map(|pr| Unread {
                    task: task.id.clone(),
                    pr: pr.clone(),
                    unknown: Unknown::Carry,
                }));
            }
        }
        if let Some(told) = told {
            next.read_ci(told);
        }
        // One line says it of all.
        if next.behind == Some(Behind::Starting) {
            next.unread.clear();
        }
        Ok(next)
    }

    /// These moves with the open `questions` among them; the ask that carries one stands there no second time.
    pub fn asked(self, questions: Vec<Waiting>) -> Next {
        let mut asks = self.asks;
        asks.retain(|ask| {
            !matches!(ask, Item::Ask { id, .. } if questions.iter().any(|question| question.mine && question.ask == *id))
        });
        Next {
            questions,
            asks,
            ..self
        }
    }

    /// Reads CI at the head of each PR a move is on: red where a check that ran failed, unread where GitHub did not
    /// tell.
    fn read_ci(&mut self, told: &Told) {
        let mut on: BTreeMap<&PullRequestRef, &str> = BTreeMap::new();
        for one in &self.moves {
            if let Some(pr) = one.pr.as_ref().and_then(ChangeName::pull_request) {
                on.entry(pr).or_insert(one.task.as_str());
            }
        }
        let (mut red, mut unread) = (Vec::new(), Vec::new());
        for (pr, task) in on {
            match told.of(pr).and_then(|standing| standing.ci.as_ref()) {
                Some(ci) if ci.red() => red.push(pr.clone()),
                Some(_) => {}
                None => unread.push(Unread {
                    task: task.to_owned(),
                    pr: pr.clone(),
                    unknown: Unknown::Ci,
                }),
            }
        }
        self.red = red;
        self.unread.extend(unread);
    }
}

/// `co next`: one line a question that waits too long, move, question, ask, owed answer, hold, red PR, conflict or unread
/// PR, or a line saying so when there is none; then one line of who has which message of its own.
impl fmt::Display for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let none =
            self.moves.is_empty() && self.asks.is_empty() && self.learned.is_empty();
        let none = none
            && self.unbuilt.is_empty()
            && self.unsaid.is_empty()
            && self.unconfirmed.is_empty()
            && self.older.is_empty()
            && self.unseconded.is_empty()
            && self.findings.is_empty()
            && self.lone_findings.is_empty()
            && self.marked.is_empty()
            && self.undecided.is_empty();
        let none = none
            && self.questions.is_empty()
            && self.conflicts.is_empty()
            && self.held.is_empty();
        let none = none && self.own.is_empty() && self.resting.is_empty();
        let none = none && self.unworded.is_empty() && self.unplaced.is_empty();
        let none = none && self.unanswered.is_empty() && self.unjudged.is_empty();
        let read =
            self.unread.is_empty() && !self.conflicts_unread && self.behind.is_none();
        if none && self.red.is_empty() && read {
            writeln!(
                f,
                "nothing waits on you; the watcher wakes you when something does"
            )?;
        }
        let (late, early): (Vec<_>, Vec<_>) =
            self.questions.iter().partition(|question| question.late);
        for question in late {
            writeln!(f, "{question}")?;
        }
        for m in &self.moves {
            let on = m.pr.as_ref().map(|pr| format!(" {pr}")).unwrap_or_default();
            writeln!(f, "move: {}{on}: {}", m.task, m.why.join("; "))?;
        }
        for question in early {
            writeln!(f, "{question}")?;
        }
        for ask in &self.asks {
            writeln!(f, "{}", Unanswered(ask))?;
        }
        for Subtask { task, row } in &self.own {
            writeln!(
                f,
                "yours: {task}/{row}: `co take {task} {row}` goes on with it"
            )?;
        }
        for Resting { row, wait } in &self.resting {
            writeln!(f, "yours: {row} {wait}")?;
        }
        for action in &self.unanswered {
            writeln!(
                f,
                "a question waits: {action}: `co take {action}` takes it on"
            )?;
        }
        for task in &self.learned {
            writeln!(
                f,
                "learned: {task}: say what you learned (co memory learned {task} <N-… or nothing>)"
            )?;
        }
        for unsaid in &self.unsaid {
            writeln!(f, "what to build: {unsaid}")?;
        }
        for unconfirmed in &self.unconfirmed {
            writeln!(f, "confirm: {unconfirmed}")?;
        }
        for id in &self.older {
            writeln!(
                f,
                "confirm: {id}: an older decision is said to settle it: `co decision show {} --said` prints the texts, \
                 `co decision confirm {id}` answers",
                id.order
            )?;
        }
        for id in &self.unseconded {
            writeln!(
                f,
                "ask: {id}: nobody is left to confirm that an older decision settles it: `co decision word {}` asks {OWNER}",
                id.order
            )?;
        }
        for id in &self.findings {
            writeln!(
                f,
                "confirm: {id}: what a separate reader found is called no difference: `co decision show {} --said` prints the texts, \
                 `co decision confirm {id}` answers",
                id.order
            )?;
        }
        for id in &self.lone_findings {
            writeln!(
                f,
                "ask: {id}: nobody is left to confirm that it is no difference: `co decision word {} --otherwise \"f{}: …\"` asks \
                 {OWNER}",
                id.order, id.number
            )?;
        }
        for unplaced in &self.unplaced {
            writeln!(f, "no place: {unplaced}")?;
        }
        for Resting { row, wait } in &self.unworded {
            writeln!(f, "no work yet: {row} {wait}")?;
        }
        for unbuilt in &self.unbuilt {
            writeln!(f, "nobody builds: {unbuilt}")?;
        }
        for note in &self.unjudged {
            writeln!(f, "note: {note}")?;
        }
        for Halted { task, hold } in &self.held {
            writeln!(f, "held: {task}: {hold}")?;
        }
        for pr in &self.red {
            writeln!(f, "CI red: {pr}")?;
        }
        for conflict in &self.conflicts {
            writeln!(f, "conflict: {conflict}")?;
        }
        if self.conflicts_unread {
            writeln!(f, "unread: the conflicts of the open requests")?;
        }
        if let Some(behind) = self.behind {
            writeln!(f, "{behind}")?;
        }
        for unread in &self.unread {
            writeln!(
                f,
                "unread: {} {}: {}",
                unread.task, unread.pr, unread.unknown
            )?;
        }
        if !self.taken.is_empty() {
            writeln!(f, "taken: {}", ByMember(&self.taken))?;
        }
        if !self.rows.is_empty() {
            let rows: Vec<String> = self.rows.iter().map(RowTaken::to_string).collect();
            writeln!(f, "rows taken: {}", rows.join(", "))?;
        }
        // Last, for a long list must not push the rest out of sight.
        for marked in &self.marked {
            writeln!(f, "confirm: {marked}")?;
        }
        for undecided in &self.undecided {
            writeln!(f, "undecided: {undecided}")?;
        }
        if self.undecided.iter().any(|line| line.mark.is_none()) {
            writeln!(
                f,
                "undecided, each: co decision add … --source <line>, or co decision none <line> --because <question, \
                 confirms P-… or rule <where>>"
            )?;
        }
        Ok(())
    }
}

/// What a task's owners are read against besides its events: the staff's roster and the files of its folder.
struct Around<'s> {
    roster: Arc<Roster>,
    /// Who runs no task.
    gone: Absent,
    store: &'s ReadStore,
}

impl Around<'_> {
    /// The open rows of `tasks` that `member` took, that no request is for and that wait for nothing, by the answers of
    /// `questions`; then those, with a request or without, that wait for their member's question to the owner alone.
    fn own<T: Tasks + ?Sized>(
        &self,
        tasks: &[Arc<Task>],
        member: &str,
        questions: &TaskQuestions,
        words: &OrderWords<'_, &Ledger, T>,
    ) -> Result<(Vec<Subtask>, Vec<Resting>), StoreError> {
        let (mut own, mut resting) = (Vec::new(), Vec::new());
        let Some(member) = self.roster.by_session(member) else {
            return Ok((own, resting));
        };
        let may_hold = words.holds_rows();
        let has_none =
            |task: &Task, row: &str| task.requests_of(row, Of::Any).next().is_none();
        let may_rest = |task: &Task, row: &str| {
            may_hold || task.points_changed().any(|(changed, ..)| changed == row)
        };
        // The plans are read only where one may be open: an ended row's take stands in the log too.
        let may_name = |task: &&Arc<Task>| {
            let mut takes = task.row_takes.iter();
            task.open()
                && takes.any(|(row, take)| {
                    take.name == member.name
                        && (has_none(task, row) || may_rest(task, row))
                })
        };
        let named: Vec<&Arc<Task>> = tasks.iter().filter(may_name).collect();
        if named.is_empty() {
            return Ok((own, resting));
        }
        let waits = RowWaits::of(tasks, |id| self.store.plan(id), questions, words)?;
        for task in named {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let rows = waits
                .rows(&task.id)
                .iter()
                .filter(|row| row.open() && task.is_taken_by(row, &member.name));
            for row in rows {
                let wait = waits.wait(&task.id, row);
                let rests = waits.rests(&task.id, row);
                let is_unbegun = has_none(task, row.id());
                let row = Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                match wait {
                    None if is_unbegun => own.push(row),
                    Some(wait)
                        if Some(&wait) == rests.as_ref()
                            || matches!(wait, Wait::Word { .. }) =>
                    {
                        resting.push(Resting {
                            row,
                            wait: wait.to_string(),
                        })
                    }
                    _ => {}
                }
            }
        }
        Ok((own, resting))
    }

    /// The rows of `task` that rest until the word on the owner's orders behind them is whole.
    fn unworded<T: Tasks + ?Sized>(
        &self,
        task: &Task,
        words: &OrderWords<'_, &Ledger, T>,
        questions: &TaskQuestions,
    ) -> Result<Vec<Resting>, StoreError> {
        // No plan is read where no order keeps a row.
        let Some(id) = task
            .id
            .parse::<TaskId>()
            .ok()
            .filter(|_| words.holds_rows())
        else {
            return Ok(Vec::new());
        };
        let plan = self.store.plan(&task.id)?;
        let mut lacks = words.lacks(&task.id, &plan, questions.differences());
        let rows = plan.every().iter().filter_map(|row| {
            let wait = Wait::word(&id, row, lacks.remove(row.id())?)?;
            let Wait::Word { row, .. } = &wait else {
                return None;
            };
            Some(Resting {
                row: row.clone(),
                wait: wait.to_string(),
            })
        });
        Ok(rows.collect())
    }

    /// The open rows of a task's plan at execution when `member` can receive the idle-rows move; none otherwise.
    fn rows(&self, task: &Task, member: &str) -> Result<Vec<Row>, StoreError> {
        if task.step() != Step::Execution
            || !task
                .holding(&[TEAM_LEAD, MANAGER], &self.gone)
                .contains(&member)
        {
            return Ok(Vec::new());
        }
        Ok(self.store.plan(&task.id)?.open_rows())
    }

    /// The features of `task`, one of `tasks`, that no row builds; none before its execution, whose plan gives them
    /// their rows, and none of a file that does not read, which every write of it refuses.
    fn unbuilt(
        &self,
        task: &Task,
        tasks: &[Arc<Task>],
    ) -> Result<Option<Unbuilt>, NextError> {
        if task.step() < Step::Execution {
            return Ok(None);
        }
        let spec: Spec = self
            .store
            .text(&task.id, TaskFile::Spec)?
            .parse()
            .unwrap_or_default();
        let features =
            Building::unbuilt(&task.id, &spec, || Ok(tasks), |id| self.store.plan(id))?;
        Ok((!features.is_empty()).then(|| Unbuilt {
            task: task.id.clone(),
            features,
        }))
    }
}

/// What GitHub and the merge table tell the owner watch: the merge state of each PR at its merge turn, and who merges
/// it, by the files it changes.
#[derive(Default)]
struct Merging {
    states: ByPr<MergeState>,
    /// The holds on each open one somebody holds: it is nobody's to merge.
    held: BTreeMap<PullRequestRef, Vec<HeldPr>>,
    /// Who merges each open one of the asker's tasks to manage, where GitHub listed its files.
    mergers: BTreeMap<PullRequestRef, Merger>,
    /// The PRs at their merge turn GitHub did not tell all of, each with what.
    untold: BTreeMap<PullRequestRef, Unknown>,
    /// Whose move each one is that was judged and did not change since: nothing else of these is asked.
    movers: BTreeMap<PullRequestRef, Mover>,
}

impl Merging {
    /// The merge states of the open `tasks`' PRs at their merge turn, as `reads.told` has them; none without it. A PR
    /// whose turn the carry cannot tell is not at it: its task's owners tell it unread. A PR's state moves its developer
    /// and its task's managers alone, so it is told where `member`, with the staff but `gone`, is one of them, and whose
    /// merge it is where it manages the task.
    fn read<C: Carries + ?Sized>(
        reads: &Reads<'_>,
        member: &str,
        gone: &Absent,
        tasks: &[Arc<Task>],
        (carry, needs): (&mut C, &dyn Needs),
    ) -> Merging {
        let mut merging = Merging::default();
        if let Some(movers) = reads.movers {
            let open = tasks.iter().filter(|task| task.open());
            let judged = open
                .flat_map(|task| task.unsettled_prs())
                .filter_map(|pr| Some((pr.clone(), movers.current(pr)?)));
            merging.movers.extend(judged);
        }
        let Some(told) = reads.told.map(ToldBy::told) else {
            return merging;
        };
        let mut at_merge = Vec::new();
        for task in tasks.iter().map(|task| &**task).filter(|task| task.open()) {
            let managed = task.managed_by(member);
            let mut turns = task.turns(carry).by(needs);
            for pr in task.unsettled_prs() {
                if !managed && task.developer(pr, gone) != Some(member)
                    || merging.movers.contains_key(pr)
                {
                    continue;
                }
                let Ok(Some(turn)) = turns.turn(pr) else {
                    continue
                };
                if turn.is_complete()
                    && let Ok(said) = turns.said(
                        pr,
                        turn.sha.as_ref(),
                        tasks.iter().map(|task| &**task),
                    )
                {
                    at_merge.push((pr.clone(), turn.sha, managed.then_some(said)));
                }
            }
        }
        let holds = (reads.holds)(at_merge.iter().map(|(pr, ..)| pr.clone()).collect()).inspect_err(|error| {
            tracing::warn!(%error, "co_watch::next::Merging::read: the holds were not read");
        });
        for (pr, head, said) in at_merge {
            let merge = told.of(&pr).and_then(|standing| standing.merge.as_ref());
            let Some(merge) = merge.filter(|merge| merge.head == head) else {
                merging.untold.insert(pr, Unknown::Merge);
                continue;
            };
            merging.states.insert(pr.clone(), merge.state.clone());
            if merge.state.state != PrState::Open {
                continue;
            }
            let Ok(holds) = &holds else {
                merging.untold.insert(pr, Unknown::Holds);
                continue;
            };
            let on: Vec<HeldPr> =
                holds.iter().filter(|hold| hold.pr == pr).cloned().collect();
            if !on.is_empty() {
                merging.held.insert(pr, on);
                continue;
            }
            let Some(said) = said else { continue };
            match merge.merger.filter(|_| merge.said == said) {
                Some(merger) => {
                    merging.mergers.insert(pr, merger);
                }
                None => {
                    merging.untold.insert(pr, Unknown::Files);
                }
            }
        }
        merging
    }

    /// The PRs of `task` at their merge turn GitHub did not tell all of.
    fn unread(&self, task: &Task) -> Vec<Unread> {
        task.linked_prs()
            .filter_map(|pr| Some((pr, self.untold.get(pr)?)))
            .map(|(pr, unknown)| Unread {
                task: task.id.clone(),
                pr: pr.clone(),
                unknown: *unknown,
            })
            .collect()
    }
}

impl Merges for Merging {
    /// The owner where the merge table makes it his; else the manager, who merges the company's on their authors' merge
    /// lines.
    fn owner(&self, pr: &PullRequestRef, _state: Option<&MergeState>) -> Option<Merger> {
        self.mergers.get(pr).copied()
    }

    fn state(&self, pr: &PullRequestRef) -> Option<MergeState> {
        self.states.get(pr).cloned()
    }

    fn mover(&self, pr: &PullRequestRef) -> Option<Mover> {
        self.movers.get(pr).cloned()
    }
}
