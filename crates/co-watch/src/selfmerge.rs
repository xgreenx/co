//! Complete merge lines that merge by themselves: the oldest first, one at a time, each written down before it starts and
//! read back after. What somebody has to clear first is told to the line's sender alone.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Acts,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    TEAM_LEAD,
    WATCHER,
};
use co_github::{
    Acting,
    Answers,
    AskAgain,
    GitHub,
    Seen,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            MergeLine,
            Wake,
        },
        self_merges::StartedMerge,
    },
    msg::{
        acted::AskedAct,
        self_merge::{
            Complete,
            MergeEnd,
            NotStarted,
            Standing,
        },
    },
    send::Sending,
};
use co_store::called::called;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    conflicts::WHOLE,
    duty::{
        Duty,
        News,
        Tell,
        To,
    },
    offers::{
        Named,
        OfferNews,
        Subject,
    },
    turns::TurnServed,
};

/// The shortest sleep, and how soon a merge whose end nobody knows is read again.
const PAUSE: Duration = Duration::from_secs(60);
/// How long the duty sleeps while no time brings a read: its news wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long after a read that failed the next one is.
const RETRY: SignedDuration = SignedDuration::from_mins(5);
/// How many reads in a row may fail before a person hears of it.
const TRIES: u32 = 3;
/// How long after a read a line is read again whose change no event tells.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);
/// What stands above the changes that a reviewer has to compare.
const MOVED: &str = "A change that you approved does one thing with another request, and nobody compared it with that as it stands now. \
     Please look at what is new there alone:";
/// What a line's sender does about what merges by hand.
const BY_HAND: &str = "Nobody else hears of it, but a reviewer that has to compare again. What merges by hand waits for a line without \
     `--by-itself`: send that to whoever merges.";
/// What is told of a head whose checks run for longer than [`WHOLE`].
const UNENDED: &str = "its checks have not ended for 6 hours (its author looks why)";

/// Judges merge lines.
pub trait Judges: Send + 'static {
    /// What it reads once for many lines. The default holds nothing.
    type Ahead: Default;

    /// What the lines on `prs` have in common, and how each request stands, read in one go.
    fn ahead(&self, prs: &[PullRequestRef]) -> Self::Ahead;

    /// What becomes of the merge line on `pr`: by GitHub, the store, and the settings as they are on the company's main
    /// branch, each read anew unless `ahead` holds it. An error is a read that failed.
    fn standing(
        &self,
        pr: &PullRequestRef,
        ahead: &Self::Ahead,
    ) -> Result<Standing, Refusal>;

    /// Refused where the store holds something against `complete` by now, though it held nothing when GitHub was read.
    fn unstopped(&self, complete: &Complete) -> Result<(), Refusal>;
}

/// The last judgement of a line.
struct Read {
    subject: Subject,
    /// When it is judged again though nothing was heard.
    again: Timestamp,
    /// Whether an event of the request brings that forward: none does where its repository merges none by itself.
    events: bool,
    /// Whether the branch it goes into keeps it.
    base: bool,
    /// How many reads failed since one did not.
    failed: u32,
    /// Since when nothing but its checks is waited for.
    runs: Option<Timestamp>,
    /// What it brought to tell. It counts once that went out, as the record of the duty then holds.
    news: Vec<String>,
}

/// What the sender of a request's line was told last, at whatever head.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    why: BTreeSet<String>,
}

/// The duty.
pub struct SelfMerging<G, J, A> {
    /// The staff, whose tasks hold the verdicts.
    pub staff: Arc<KeptStaff>,
    /// What writes the merges down, over the log that holds the lines and the switch.
    pub sending: Sending,
    /// GitHub, which tells whether a request merged that was not merged as started.
    pub github: Arc<G>,
    /// What judges each line.
    pub judge: J,
    /// What merges.
    pub acting: A,
    /// Whose account does.
    pub acts: Acts,
    /// How often GitHub is asked right after a merge that it does not show yet.
    pub again: AskAgain,
    /// What has the index of a head built first.
    pub turns: Arc<TurnServed>,
    /// What the routes heard.
    pub news: OfferNews,
    /// The last judgement of each line.
    pub judged: Judged,
}

/// The last judgement of each line, and how often in a row the end of a merge did not read.
#[derive(Default)]
pub struct Judged {
    reads: BTreeMap<PullRequestRef, Read>,
    unread: BTreeMap<PullRequestRef, u32>,
}

impl Read {
    /// Whether it was made at the head `sha`.
    fn is_at(&self, sha: &str) -> bool {
        self.subject.line().is_some_and(|line| line.sha == sha)
    }

    /// Whether the line on `pr` is to be judged at `now`, after the events that `named` it.
    fn is_due(
        &self,
        pr: &PullRequestRef,
        subject: &Subject,
        named: &Named,
        now: Timestamp,
    ) -> bool {
        let base = || self.base && named.branches.contains(&pr.repo);
        let heard = || self.events && subject.is_named(pr, named);
        self.subject != *subject || self.again <= now || heard() || base()
    }
}

impl<G: GitHub, J: Judges, A: Acting> SelfMerging<G, J, A> {
    fn is_on(&self) -> bool {
        self.sending
            .room
            .read(|mailroom| mailroom.self_merge().is_some())
    }

    /// Reads what became of each merge that was started and has not ended, and starts none.
    fn read_back(&mut self) -> Result<(), Refusal> {
        let open: Vec<StartedMerge> = self
            .sending
            .room
            .read(|mailroom| mailroom.open_self_merges().cloned().collect());
        for StartedMerge { start, .. } in open {
            let seen = self.acting.seen(&start.act, &start.before, None);
            if let Some(pr) = start.pr() {
                self.ends(pr, seen, MergeEnd::Refused)?;
            }
        }
        Ok(())
    }

    /// Writes down the end of the merge started on `pr` that GitHub shows as `seen`, a refusal as `refused`, and gives it;
    /// nothing while more is to come.
    fn ends(
        &mut self,
        pr: &PullRequestRef,
        seen: Seen,
        refused: MergeEnd,
    ) -> Result<Option<MergeEnd>, Refusal> {
        let end = match &seen {
            Seen::Done { .. } => MergeEnd::Merged,
            Seen::Unknown { until: None, .. } => MergeEnd::Otherwise,
            Seen::Unknown { until: Some(_), .. }
            | Seen::Runs { .. }
            | Seen::Waits { .. } => return Ok(None),
            // GitHub's refusal and a merge by somebody else read alike there.
            Seen::NotDone { .. } => match self
                .github
                .pr_states(std::slice::from_ref(pr))
                .and_then(Answers::whole)
            {
                Ok(states) if states.get(pr) == Some(&PrState::Open) => refused,
                Ok(states)
                    if states
                        .get(pr)
                        .is_some_and(|state| *state != PrState::Merged) =>
                {
                    MergeEnd::Refused
                }
                Ok(states) if states.contains_key(pr) => MergeEnd::Otherwise,
                unread => {
                    tracing::warn!(%pr, ?unread, "co_watch::selfmerge: GitHub does not say whether it merged");
                    let tries = self.judged.unread.entry(pr.clone()).or_default();
                    *tries += 1;
                    if *tries < TRIES {
                        return Ok(None);
                    }
                    MergeEnd::Otherwise
                }
            },
        };
        self.judged.unread.remove(pr);
        self.sending.self_merge_ended(pr, seen, end)?;
        Ok(Some(end))
    }

    /// Merges `complete` at `now`, or tells what stopped it in the last moment. What GitHub refuses is judged anew after a
    /// [`PAUSE`] and started once more, since its base may have moved in that moment.
    fn merge(
        &mut self,
        complete: &Complete,
        now: Timestamp,
    ) -> Result<Standing, Refusal> {
        let Complete { line, act, .. } = complete;
        let doer = self.acts.of_member(act.kind(), act.repo()).clone();
        let before = self.acting.before(act, &doer, false);
        let before = before.map_err(|why| {
            Refusal::new(format!("GitHub shows no merge to start: {why}"))
        })?;
        // The merge would mark it ready, and its author has just said that it is not.
        if before.draft {
            return Ok(Standing::Waits);
        }
        self.judge.unstopped(complete)?;
        match self.sending.starts_self_merge(complete, before.clone()) {
            Ok(()) => {
                if let Some(checked) = &complete.checked {
                    tracing::info!(pr = %line.pr, head = %act.head(), "co_watch::selfmerge: {checked}");
                }
            }
            // Each is a change of the log since the line was judged, and brings the next judgement.
            Err(
                NotStarted::Off
                | NotStarted::Moved
                | NotStarted::Held
                | NotStarted::Before
                | NotStarted::Busy,
            ) => {
                return Ok(Standing::Waits);
            }
            Err(NotStarted::Unlogged(error)) => {
                return Err(Refusal::new(format!(
                    "its start was not written down: {error}"
                )));
            }
        }
        let mut seen = self.acting.start(act, &doer, &before);
        let untold = |seen: &Seen| matches!(seen, Seen::Unknown { until: Some(_), .. });
        if untold(&seen) {
            self.again.until(|| {
                seen = self.acting.seen(act, &before, None);
                !untold(&seen)
            });
        }
        let refused = match self.rests_until(complete) {
            Some(_) => MergeEnd::Refused,
            None => MergeEnd::Again,
        };
        Ok(match self.ends(&line.pr, seen, refused)? {
            Some(MergeEnd::Again) => {
                Standing::Until(self.rests_until(complete).unwrap_or(now + PAUSE))
            }
            _ => Standing::Waits,
        })
    }

    /// When the [`PAUSE`] after GitHub's refusal of `complete` ends; none where it refused none.
    fn rests_until(&self, complete: &Complete) -> Option<Timestamp> {
        let refused = |mailroom: &Mailroom| {
            mailroom.self_merge_refused_at(&complete.line.pr, complete.act.head())
        };
        self.sending
            .room
            .read(refused)
            .map(|at| Timestamp::from(at) + PAUSE)
    }

    /// When `complete` may start, by its wait after its line and the last verdict on it, and by the rest after a refusal;
    /// none where both are over at `now`.
    fn waits(
        &self,
        complete: &Complete,
        now: Timestamp,
    ) -> Result<Option<Timestamp>, Refusal> {
        let rests = self.rests_until(complete).filter(|until| *until > now);
        if complete.wait <= SignedDuration::ZERO {
            return Ok(rests);
        }
        let id = complete.line.id;
        let logged = self.sending.room.read(|mailroom| mailroom.line(id));
        let logged =
            logged.ok_or_else(|| Refusal::new(format!("the log does not hold {id}")))?;
        let asked = Timestamp::from(logged.message().map_err(Refusal::of)?.at);
        let last = complete
            .judged
            .map_or(asked, |judged| asked.max(judged.into()));
        let until = last + complete.wait;
        Ok(rests.max((until > now).then_some(until)))
    }

    /// Judges the line on `pr` at `now` by what was read `ahead`, and merges it where nothing is missing at a second look
    /// either, which reads all anew. What was read before a merge tells nothing of the lines after it.
    fn look(
        &mut self,
        pr: &PullRequestRef,
        ahead: &mut J::Ahead,
        now: Timestamp,
    ) -> Result<Standing, Refusal> {
        let first = self.judge.standing(pr, ahead)?;
        if let Standing::Merges(complete) = &first
            && let Some(until) = self.waits(complete, now)?
        {
            return Ok(Standing::Until(until));
        }
        match first {
            Standing::Merges(_) => match self.judge.standing(pr, &J::Ahead::default())? {
                Standing::Merges(complete) => {
                    *ahead = J::Ahead::default();
                    self.merge(&complete, now)
                }
                other => Ok(other),
            },
            other => Ok(other),
        }
    }
}

impl<G, J, A> SelfMerging<G, J, A> {
    /// Keeps what `looked` at `line` found, and gives what a member has to clear.
    fn keep(
        &mut self,
        line: &MergeLine,
        subject: Subject,
        looked: Result<Standing, Refusal>,
        now: Timestamp,
    ) -> Vec<String> {
        let last = self.judged.reads.remove(&line.pr);
        // The author of a linked request, and who merges it, hear by the judgement of the open requests.
        let heard = subject.line().is_some();
        let mut read = Read {
            subject,
            again: now + WHOLE,
            events: true,
            base: false,
            failed: 0,
            runs: None,
            news: Vec::new(),
        };
        let why = match looked {
            Ok(Standing::ByHand) => {
                read.events = false;
                match heard {
                    true => Vec::new(),
                    // The line itself rang nobody.
                    false => vec![format!(
                        "its repository is not in `[gate.merge.self]` (a {} merges it)",
                        called(MANAGER)
                    )],
                }
            }
            Ok(Standing::Waits | Standing::Merges(_)) => Vec::new(),
            Ok(Standing::Runs) => {
                let same = last.filter(|last| last.is_at(&line.sha));
                let since = same.and_then(|last| last.runs).unwrap_or(now);
                read.runs = Some(since);
                match since + WHOLE <= now {
                    true => vec![UNENDED.to_owned()],
                    false => {
                        read.again = since + WHOLE;
                        Vec::new()
                    }
                }
            }
            Ok(Standing::Until(until)) => {
                read.again = until;
                Vec::new()
            }
            Ok(Standing::Unread) => {
                self.turns.line_waits(line, now);
                read.again = now + AGAIN;
                Vec::new()
            }
            Ok(Standing::Untold) => {
                read.again = now + AGAIN;
                Vec::new()
            }
            Ok(Standing::Left {
                why,
                readers,
                base,
                bond,
                ..
            }) => {
                read.base = base;
                if bond {
                    read.again = now + AGAIN;
                }
                match heard {
                    true => readers.into_keys().collect(),
                    false => why,
                }
            }
            Err(error) => {
                tracing::warn!(%error, pr = %line.pr, "co_watch::selfmerge: a merge line was not judged");
                read.failed = last.map_or(0, |last| last.failed) + 1;
                match read.failed < TRIES {
                    true => {
                        read.again = now + RETRY;
                        Vec::new()
                    }
                    false => vec![format!("it can't be judged: {error}")],
                }
            }
        };
        self.judged.reads.insert(line.pr.clone(), read);
        why
    }
}

/// The duty where the daemon can't merge: a line it let ride would wait for nobody.
pub struct Unmerged {
    /// What turns the switch off.
    pub sending: Sending,
    /// Why it can't.
    pub why: String,
    /// What the routes heard.
    pub news: OfferNews,
}

impl Duty for Unmerged {
    const NAME: &'static str = "unmerged";
    const EVERY: Duration = IDLE;
    type Told = ();
    type Error = Refusal;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.sending.self_merge_fails(&self.why)?;
        Ok(Vec::new())
    }
}

impl Told {
    /// What of `why` its sender has not been told. A cause stays told while it stands, also at a later head; a judgement
    /// that names others forgets it, and one that names none tells nothing of it.
    fn news(&mut self, why: Vec<String>) -> Vec<String> {
        if why.is_empty() {
            return why;
        }
        let before = mem::replace(&mut self.why, why.iter().cloned().collect());
        why.into_iter()
            .filter(|why| !before.contains(why))
            .collect()
    }
}

impl<G, J, A> Duty for SelfMerging<G, J, A>
where
    G: GitHub + Send + Sync + 'static,
    J: Judges,
    A: Acting + Send + 'static,
{
    const NAME: &'static str = "selfmerge";
    const EVERY: Duration = IDLE;
    const PAUSE: Duration = PAUSE;
    type Told = BTreeMap<PullRequestRef, Told>;
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let open = self
            .sending
            .room
            .read(|mailroom| mailroom.open_self_merges().next().is_some());
        let again = self.judged.reads.values().map(|read| read.again).min();
        open.then_some(now).or(again)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(
        &mut self,
        told: &mut Self::Told,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        self.read_back()?;
        let lines = self.lines()?;
        let named = mem::take(&mut *self.news.named());
        if !self.is_on() {
            self.judged.reads.clear();
            told.clear();
            return Ok(Vec::new());
        }
        let stands = |pr: &PullRequestRef| lines.iter().any(|(line, _)| line.pr == *pr);
        // A turn whose words did not go out leaves its record as it was: what it judged is judged again.
        let went_out = |pr: &PullRequestRef, read: &Read| {
            let told = told.get(pr);
            read.news
                .iter()
                .all(|why| told.is_some_and(|told| told.why.contains(why)))
        };
        self.judged
            .reads
            .retain(|pr, read| stands(pr) && went_out(pr, read));
        told.retain(|pr, _| stands(pr));
        // By whom it goes to and its request, at which it lies.
        let mut left: BTreeMap<(String, PullRequestRef), Vec<String>> = BTreeMap::new();
        // What a reviewer has to compare again.
        let mut again: BTreeMap<(String, PullRequestRef), Vec<String>> = BTreeMap::new();
        let is_due = |(line, subject): &(MergeLine, Subject)| {
            let read = self.judged.reads.get(&line.pr);
            read.is_none_or(|read| read.is_due(&line.pr, subject, &named, now))
        };
        let due: Vec<(MergeLine, Subject)> = lines.into_iter().filter(is_due).collect();
        let prs = due.iter().map(|(line, _)| &line.pr);
        let prs: Vec<PullRequestRef> =
            prs.filter(|pr| !self.is_busy(&pr.repo)).cloned().collect();
        let mut ahead = match prs.as_slice() {
            [] | [_] => J::Ahead::default(),
            prs => self.judge.ahead(prs),
        };
        for (line, subject) in due {
            if self.is_busy(&line.pr.repo) {
                // What was heard of it is spent by now.
                self.judged.reads.remove(&line.pr);
                continue;
            }
            let looked = self.look(&line.pr, &mut ahead, now);
            if !self.is_on() {
                break;
            }
            let stands = |mailroom: &Mailroom| mailroom.line_stands(&line);
            if !self.sending.room.read(stands) || self.is_over(&line.pr)? {
                // It was merged or taken back while it was judged.
                self.judged.reads.remove(&line.pr);
                continue;
            }
            if matches!(looked, Ok(Standing::Until(_))) {
                // Nothing is in its way, so a cause that comes back is news.
                told.remove(&line.pr);
            }
            let readers = match &looked {
                Ok(Standing::Left { readers, .. }) => readers.clone(),
                _ => BTreeMap::new(),
            };
            let why = self.keep(&line, subject, looked, now);
            let news = told.entry(line.pr.clone()).or_default().news(why);
            if let Some(read) = self.judged.reads.get_mut(&line.pr) {
                read.news.clone_from(&news);
            }
            for why in news {
                let reader = readers.get(&why);
                let why = self.sending.secrets.clean(why);
                let why = why.trim_end().replace('\n', "\n  ");
                let said = format!("- {} at {}: {why}", line.pr, line.sha);
                if let Some(reader) = reader {
                    let again = again.entry((reader.clone(), line.pr.clone()));
                    again.or_default().push(said.clone());
                }
                let left = left.entry((line.by.clone(), line.pr.clone()));
                left.or_default().push(said);
            }
        }
        let directory = self.sending.staff.reach()?.directory;
        let tell = |((sender, pr), left): ((String, PullRequestRef), Vec<String>)| {
            let (to, whose) = match sender.as_str() {
                // Nobody reads what goes to the daemon.
                WATCHER => (TEAM_LEAD.to_owned(), "The daemon".to_owned()),
                _ => {
                    let name = directory.label(&sender).to_owned();
                    (sender, name)
                }
            };
            let text = format!(
                "{whose}'s merge line does not merge by itself:\n{}\n{BY_HAND}",
                left.join("\n")
            );
            Tell::notice(To::piece(to, [pr]), text, Wake::Now)
        };
        let compare = |((reader, pr), again): ((String, PullRequestRef), Vec<String>)| {
            let text = format!("{MOVED}\n{}", again.join("\n"));
            // A verdict answers it, so it never goes to the work of the request's author.
            let acts = [AskedAct::Verdict(pr.clone().into())];
            Tell::notice(To::piece(reader, [pr]), text, Wake::Now).answered_by(&acts)
        };
        let compare = again.into_iter().map(compare);
        Ok(left.into_iter().map(tell).chain(compare).collect())
    }
}

impl<G, J, A> SelfMerging<G, J, A> {
    /// The lines that say they may merge by themselves and were not started at their heads, the oldest first: of each
    /// request its author's, and where that has none another member's, whom the judgement tells so.
    fn lines(&self) -> Result<Vec<(MergeLine, Subject)>, Refusal> {
        let room = &self.sending.room;
        let mut asked: Vec<MergeLine> = room.read(|mailroom| {
            let lines = mailroom.unstarted_lines();
            lines
                .filter(|line| line.by_itself.is_some())
                .cloned()
                .collect()
        });
        asked.sort_by_key(|line| line.id);
        let mut followed = Subject::followed(room, &self.staff)?;
        let mut lines = Vec::new();
        for line in asked {
            let authors = followed.get(&line.pr).and_then(Subject::line);
            if authors.is_none_or(|authors| authors.id == line.id)
                && !self.is_over(&line.pr)?
                && let Some(subject) = followed.remove(&line.pr)
            {
                lines.push((line, subject));
            }
        }
        Ok(lines)
    }

    /// Whether its task has `pr` as merged or closed. A line of the daemon's own stands until the log of the messages tells of
    /// that too.
    fn is_over(&self, pr: &PullRequestRef) -> Result<bool, Refusal> {
        self.staff.read(|index, _| {
            let task = index.task_of(&pr.into()).ok().flatten();
            task.is_some_and(|task| task.recorded_state(pr) != PrState::Open)
        })
    }

    /// Whether a merge in `repo` was started and has not ended.
    fn is_busy(&self, repo: &Repo) -> bool {
        self.sending
            .room
            .read(|mailroom| mailroom.self_merges_in(repo))
    }
}
