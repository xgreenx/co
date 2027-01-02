//! Rounds of review: the author of a change hears of the `changes` asked at a commit in one message, once the round there
//! is over. It is over with a verdict of each seat, [`ROUND`] after the first `changes`, or with a newer commit; `changes`
//! that come later are told by themselves. But for a newer commit, the last of them rest for [`TAKE_BACK`] first. An author
//! who is on the next piece by then keeps that, and whoever is free goes on with the request.
//!
//! A coworker, who is no member, hears on their request of what `coworkers` has the team lead send.
//!
//! The team lead's approve ends the `changes` that it had heard of, so those are told to nobody.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    ChangeName,
    CommandRunner,
    Decision,
    Group,
    Home,
    NamesChange as _,
    Refusal,
    Sha,
    ShortSha as _,
    TaskId,
};
use co_github::{
    Carry,
    CarryError,
    KeptCarry,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::Wake,
        room::Room,
    },
};
use co_store::{
    board::TellsCarried,
    called::called,
    index::Index,
    roster::Absent,
    settings::Settings,
    task::{
        Entry,
        HandedOver,
        Handover,
        Needed,
        Needs,
        Of,
        ROUND,
        TAKE_BACK,
        Task,
        Turn,
        Turns,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        To,
        news::CountNews,
    },
    rowfree::clones::Clones,
};

/// The duty's name.
pub const NAME: &str = "rounds";
/// How often the requests are read at least, though nothing tells of a change.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// The shortest sleep: a moment that is past stays so while the passes fail.
const PAUSE: Duration = Duration::from_secs(60);
/// How far before the first pass `changes` are still told.
const BEFORE: Duration = Duration::from_secs(24 * 60 * 60);
/// How soon a request is read again whose verdicts could not be compared with its commit.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// Who gives a request that was sent back to whoever is free.
pub trait HandsOver: Send + 'static {
    /// Lets go of the rows of `change` of `task`, where its author is on another piece; whoever takes them reads what `begins`
    /// them.
    fn hand_over(
        &self,
        task: &TaskId,
        change: &ChangeName,
        begins: &Handover,
    ) -> Result<HandedOver, Refusal>;
}

/// The duty: one pass at each change of a task and each look at the open requests.
pub struct RoundTells<H> {
    /// Gives a request on whose author is on another piece.
    pub hands: H,
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The mailroom, which tells of each change of a task and of each look at the open requests.
    pub room: Arc<Room>,
    /// Which earlier verdicts count at a head.
    pub carry: Arc<KeptCarry>,
    /// Which reviews each change needs now.
    pub turns: Box<TellsCarried>,
    /// Who of the staff is gone.
    pub settings: Settings,
    /// The folder of the members' work folders.
    pub work: PathBuf,
    /// The home that the checkouts of local projects stand below.
    pub home: Home,
    /// Asks git about the clones there.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// What the passes before found.
    pub looked: Looked,
}

/// What was found of each open change with `changes`.
type Seen = HashMap<ChangeName, Rests>;

/// A change that had nothing more to tell: it rests while all of these stand.
#[derive(Debug)]
struct Rests {
    /// How many events its task had.
    events: usize,
    /// The reviews that it needed.
    needed: Needed,
    /// When its round is over.
    due: Option<Timestamp>,
    /// What the pass left as told, which stands only once its messages are out.
    round: Round,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    seen: Seen,
    /// When the changes are read again of which GitHub did not tell.
    again: Option<Timestamp>,
}

/// What the authors heard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoundsTold {
    /// Older `changes` than this are told to nobody: they were asked before anything was recorded here. None before the
    /// first pass.
    since: Option<Timestamp>,
    /// The round of each open change with `changes`, by the change's name.
    rounds: BTreeMap<String, Round>,
}

/// The round of a change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Round {
    /// The commit it is about.
    sha: Option<Sha>,
    /// The `changes` that the author heard of, those at earlier commits among them.
    told: BTreeSet<Given>,
    /// Whether the author heard at this commit that somebody else goes on with the change.
    #[serde(default)]
    handed_on: bool,
}

impl Round {
    /// Whether the author has `given` still to hear, where nothing before `since` is told.
    fn owes(&self, given: &Given, since: Timestamp) -> bool {
        Timestamp::from(given.at) >= since && !self.told.contains(given)
    }
}

/// One `changes` of a review: who gave it for which position, and when.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Given {
    by: String,
    role: String,
    at: At,
}

/// What says when a round is over.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoundEnds {
    /// When the first `changes` at its commit were given.
    pub(crate) first: Option<At>,
    /// When the last were.
    pub(crate) last: Option<At>,
    /// Whether every seat has its verdict.
    pub(crate) is_whole: bool,
}

impl RoundEnds {
    /// When it is over: the last `changes` rest for [`TAKE_BACK`], and a seat without a verdict has until [`ROUND`] after the
    /// first ones. One that lacks a time is over `now`.
    pub(crate) fn over(self, now: Timestamp) -> Timestamp {
        let after = |at: Option<At>, rest: Duration| {
            at.map_or(now, |at| Timestamp::from(at) + rest)
        };
        let settled = after(self.last, TAKE_BACK);
        match self.is_whole {
            true => settled,
            false => settled.max(after(self.first, ROUND)),
        }
    }
}

/// What ended a round.
enum End<'e> {
    /// The last seat's verdict.
    Whole,
    /// [`ROUND`], with these seats still open.
    Late(&'e [Group]),
    /// The author's push of this commit.
    Pushed(&'e Sha),
}

/// What a look at a change found.
struct Found {
    round: Round,
    texts: Vec<String>,
    /// Whether one of them is of the newest commit, so that somebody has to mend it.
    sent_back: bool,
    /// Who hears them; none where nobody is left to.
    to: Option<String>,
    /// When the round that goes on is over.
    due: Option<Timestamp>,
}

/// What one pass reads each change with.
struct Pass<'p, 'c> {
    /// The folder of the tasks.
    root: &'p Path,
    /// Who has no part in a round any more.
    gone: &'p Absent,
    /// The moment before which nothing is told.
    since: Timestamp,
    now: Timestamp,
    carry: Carry<'c>,
    /// Which reviews each change needs now.
    needs: &'p dyn Needs,
}

/// An open change with `changes` in its thread.
struct Open {
    change: ChangeName,
    task: Arc<Task>,
}

impl Open {
    /// Those of `index`, each once, by the task it belongs to. Whether one has `changes` is known where `seen` has as many
    /// events of its task.
    fn all(index: &Index, seen: &Seen) -> Vec<Open> {
        let asked = index.unsettled().filter(|one| {
            let known = seen
                .get(one.change)
                .is_some_and(|rests| rests.events == one.task.events.len());
            let thread = || one.task.thread(&one.change.subject());
            known || thread().iter().any(Open::asks)
        });
        let open = asked.map(|one| Open {
            change: one.change.clone(),
            task: Arc::clone(one.task),
        });
        open.collect()
    }

    /// Whether `entry` is a review that asks for changes.
    fn asks(entry: &Entry<'_>) -> bool {
        entry
            .review()
            .is_some_and(|given| given.decision == Decision::Changes)
    }

    /// The `changes` that `to` has still to answer at `sha`, each with its reviewer as a message names one: none that the
    /// team lead had heard of as it approved there, and none where `to` alone gave them,
    /// but for the author's review apart from its work.
    fn standing(
        &self,
        sha: Option<&Sha>,
        to: &str,
        turns: &mut Turns<'_, '_, Carry<'_>, &dyn Needs>,
    ) -> Result<Vec<(Given, String)>, CarryError> {
        let (task, change) = (&self.task, &self.change);
        let lead = turns.reviews(change, sha)?.get(task.judge(change)).copied();
        let ballots = turns.ballots(&change.subject(), sha, None)?;
        let mut objecting = turns.objectors(change, sha, None)?;
        if let Some(lead) = lead.filter(|lead| lead.decision == Decision::Approve) {
            objecting = turns.fresh(change, sha, lead, &objecting)?;
        }
        // What an author's own review found goes back to its work like anybody else's.
        let is_author = task.self_reviewer(change) == Some(to);
        if objecting
            .iter()
            .all(|(voice, _)| voice.member == to && !is_author)
        {
            return Ok(Vec::new());
        }
        let thread = task.thread(&change.subject());
        let given = objecting.into_iter().filter_map(|(voice, role)| {
            let verdict = ballots.of(&(voice, role))?;
            let entry = thread.iter().find(|entry| entry.records(verdict))?;
            let given = Given {
                by: voice.member.to_owned(),
                role: role.to_owned(),
                at: entry.event.at,
            };
            let name = task.reviewer(voice.member, verdict);
            Some((given, format!("{} ({name})", called(role))))
        });
        Ok(given.collect())
    }

    /// The message of `by`'s `changes` at `sha`, whose thread stands under `root`.
    fn text(&self, root: &Path, sha: &Sha, by: &[String], end: &End<'_>) -> String {
        let next = match end {
            End::Whole => {
                "Every seat has answered it, so fold them into one push.".to_owned()
            }
            End::Late(open) => format!(
                "Still without a verdict: {}. Begin with these; what those seats ask comes in its own message.",
                Turn::positions(open)
            ),
            End::Pushed(head) => format!(
                "`{}` came before the round ended: your self-review there answers what is still open.",
                head.short_sha()
            ),
        };
        let thread = root
            .join(&self.task.id)
            .join(Task::thread_path(&self.change));
        let id = &self.task.id;
        let rows = self.task.rows_of(&self.change, Of::Any).iter();
        let summed: String = rows
            .filter(|row| self.task.summaries.contains_key(*row))
            .map(|row| format!("\nHow far row {row} was: `co summary {id} {row}`"))
            .collect();
        format!(
            "{id}: {} asked for changes on {} at {sha}. {next}\nFindings: {}{summed}",
            by.join(", "),
            self.change,
            thread.display()
        )
    }

    /// What the author hears after `round`.
    fn look(
        &self,
        mut round: Round,
        pass: &mut Pass<'_, '_>,
    ) -> Result<Found, CarryError> {
        let Pass {
            root,
            gone,
            since,
            now,
            ref mut carry,
            needs,
        } = *pass;
        let (task, change) = (&self.task, &self.change);
        let mut turns = task.turns(carry).by(needs);
        let (mut texts, mut due) = (Vec::new(), None);
        let mut sent_back = false;
        let thread = task.thread(&change.subject());
        let head = task.head_of(&change.subject(), &thread);
        let to = task.hears_of(change, gone);
        if let (Some(to), Some(head)) = (to, head) {
            let mut tell =
                |round: &mut Round, sha: &Sha, asked: Vec<(Given, String)>, end| {
                    let (given, by): (Vec<_>, Vec<_>) = asked.into_iter().unzip();
                    texts.push(self.text(root, sha, &by, &end));
                    round.told.extend(given);
                };
            if let Some(left) =
                round.sha.replace(head.clone()).filter(|left| left != head)
            {
                round.handed_on = false;
                let mut asked = self.standing(Some(&left), to, &mut turns)?;
                asked.retain(|(given, _)| round.owes(given, since));
                if !asked.is_empty() {
                    tell(&mut round, &left, asked, End::Pushed(head));
                }
            }
            let mut asked = self.standing(Some(head), to, &mut turns)?;
            asked.retain(|(given, _)| round.owes(given, since));
            if !asked.is_empty() {
                let there = thread
                    .iter()
                    .filter(|entry| entry.sha() == Some(head) && Open::asks(entry));
                let first = there
                    .map(|entry| entry.event.at)
                    .chain(asked.iter().map(|(given, _)| given.at))
                    .min();
                let last = asked.iter().map(|(given, _)| given.at).max();
                let seats = turns.unanswered(change)?;
                let ends = RoundEnds {
                    first,
                    last,
                    is_whole: seats.is_empty(),
                };
                let (over, end) = match seats.as_slice() {
                    [] => (ends.over(now), End::Whole),
                    seats => (ends.over(now), End::Late(seats)),
                };
                if over <= now {
                    tell(&mut round, head, asked, end);
                    sent_back = true;
                } else {
                    due = Some(over);
                }
            }
        }
        Ok(Found {
            round,
            texts,
            sent_back,
            to: to.map(str::to_owned),
            due,
        })
    }
}

impl<H> RoundTells<H> {
    /// What whoever goes on with `open`, which was sent back at `head`, begins with, where `left` is still to do. The clone of its
    /// author is named, as what is not pushed stands there alone.
    fn begins(&self, open: &Open, head: Option<&Sha>, left: String) -> Handover {
        let (task, change) = (&open.task, &open.change);
        let author = task.self_reviewer(change);
        let place = author
            .and_then(|author| task.names.get(author))
            .zip(task.repo_of(change))
            .zip(head)
            .and_then(|((name, repo), head)| {
                let clones = Clones::of(&self.work, name, &self.home, &*self.runner);
                clones.standing(&repo, head).unwrap_or_else(|error| {
                    tracing::warn!(%error, %change, "co_watch::rounds: where the work of a request stands is not known");
                    None
                })
            });
        Handover {
            left,
            done: place.as_ref().map(ToString::to_string).unwrap_or_default(),
            branch: place.and_then(|place| place.pushed.ok().flatten()),
        }
    }
}

impl Open {
    /// Those of `texts` that the author hears although whoever is free may go on with the request by now. `round` keeps
    /// whether they heard that somebody does: a daemon may end after the let-go and before its message.
    fn told_author(
        &self,
        round: &mut Round,
        duty: &RoundTells<impl HandsOver>,
        root: &Path,
        texts: Vec<String>,
    ) -> Vec<String> {
        let (id, change) = (&self.task.id, &self.change);
        let thread = root.join(id).join(Task::thread_path(change));
        let rows = self.task.rows_of(change, Of::Any).iter();
        let summed: String = rows
            .filter(|row| self.task.summaries.contains_key(*row))
            .map(|row| format!("; how far {row} was: `co summary {id} {row}`"))
            .collect();
        let left = format!(
            "answer the changes that its reviewers ask for: {}{summed}",
            thread.display()
        );
        let handed = match id.parse() {
            Ok(task) => {
                let begins = duty.begins(self, round.sha.as_ref(), left);
                duty.hands.hand_over(&task, change, &begins)
            }
            Err(_) => Ok(HandedOver::Stays),
        };
        let heard = mem::replace(
            &mut round.handed_on,
            matches!(handed, Ok(HandedOver::Now | HandedOver::Before)),
        );
        match handed {
            Ok(HandedOver::Stays) => texts,
            Ok(HandedOver::Before) if heard => Vec::new(),
            Ok(HandedOver::Now | HandedOver::Before) => vec![format!(
                "{id}: its reviewers ask for changes on {change}. You are on the next piece, so whoever is free goes on with \
                 it from your summary: stay with yours."
            )],
            Err(error) => {
                tracing::warn!(%error, %change, "co_watch::rounds: a request that was sent back stays with its author");
                texts
            }
        }
    }
}

impl<H: HandsOver> Duty for RoundTells<H> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = NAME;
    const EVERY: Duration = EVERY;
    const PAUSE: Duration = PAUSE;
    type Told = RoundsTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        let ends = self.looked.seen.values().filter_map(|rests| rests.due);
        ends.chain(self.looked.again).min()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(CountNews::of_the_reviews(&self.room)))
    }

    fn pass(
        &mut self,
        told: &mut RoundsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let set = self.settings.now();
        let (open, gone) = self.staff.read(|index, roster| {
            (
                Open::all(index, &self.looked.seen),
                roster.gone(&set.limits),
            )
        })?;
        let mut seen = mem::take(&mut self.looked.seen);
        let mut before = mem::take(&mut told.rounds);
        self.looked.again = None;
        let since = *told.since.get_or_insert(now - BEFORE);
        let kept = Arc::clone(&self.carry);
        let needs = (self.turns)();
        let root = self.staff.root().to_owned();
        let mut pass = Pass {
            root: &root,
            gone: &gone,
            since,
            now,
            carry: kept.carry(),
            needs: &*needs,
        };
        let mut moved = Vec::new();
        for one in open {
            let name = one.change.to_string();
            let round = before.remove(&name).unwrap_or_default();
            let events = one.task.events.len();
            let needed = one.task.needed_now(&one.change, pass.needs);
            let rests = seen.remove(&one.change).filter(|rests| {
                rests.events == events
                    && rests.needed == needed
                    && rests.due.is_none_or(|due| due > now)
                    && rests.round == round
            });
            if let Some(rests) = rests {
                told.rounds.insert(name, round);
                self.looked.seen.insert(one.change, rests);
            } else {
                moved.push((one, name, round, (events, needed)));
            }
        }
        let prs = moved
            .iter()
            .filter_map(|(one, ..)| one.change.pull_request());
        pass.carry.expect(&prs.collect::<Vec<_>>());
        let mut tells = Vec::new();
        for (one, name, round, (events, needed)) in moved {
            match one.look(round.clone(), &mut pass) {
                Ok(mut found) => {
                    let texts = match found.sent_back {
                        true => {
                            one.told_author(&mut found.round, self, &root, found.texts)
                        }
                        false => found.texts,
                    };
                    told.rounds.insert(name, found.round.clone());
                    let Some(to) = found.to else {
                        continue;
                    };
                    let texts = texts.into_iter();
                    // Whoever goes on with the row would read there that they stay away from it.
                    let is_personal = found.sent_back && found.round.handed_on;
                    tells.extend(texts.map(|text| {
                        let to = match is_personal {
                            true => To::from(&to),
                            false => To::piece(&to, [one.change.clone()]),
                        };
                        Tell::notice(to, text, Wake::Now)
                    }));
                    let rests = Rests {
                        events,
                        needed,
                        due: found.due,
                        round: found.round,
                    };
                    self.looked.seen.insert(one.change, rests);
                }
                Err(error) => {
                    tracing::warn!(%error, change = %name, "co_watch::rounds: which changes stand is not known");
                    told.rounds.insert(name, round);
                    self.looked.again = Some(now + AGAIN);
                }
            }
        }
        Ok(tells)
    }
}
