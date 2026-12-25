//! Complete merge lines that merge by themselves: the oldest first, one at a time, each written down before it starts and
//! read back after. What somebody has to clear first is told to the managers.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Acts, MANAGER, PrState, PullRequestRef, Refusal, Repo};
use co_github::{Acting, AskAgain, GitHub, Seen};
use co_messages::members::KeptStaff;
use co_messages::messages::record::{MergeLine, Wake};
use co_messages::messages::self_merges::StartedMerge;
use co_messages::msg::self_merge::{Complete, MergeEnd, NotStarted, Standing};
use co_messages::send::Sending;
use co_store::called::called;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::conflicts::WHOLE;
use crate::duty::{Duty, News, Tell};
use crate::offers::{Moved, Named, OfferNews, Subject};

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
/// What is told of a head whose checks run for longer than [`WHOLE`].
const UNENDED: &str = "its checks have not ended for 6 hours (its author looks why)";

/// Judges merge lines.
pub trait Judges: Send + 'static {
    /// What becomes of the merge line on `pr`, everything read anew: GitHub, the store, and the settings as they are on
    /// the company's main branch. An error is a read that failed.
    fn standing(&self, pr: &PullRequestRef) -> Result<Standing, Refusal>;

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
}

/// What the managers were told of a request's head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    head: String,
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
    fn is_due(&self, pr: &PullRequestRef, subject: &Subject, named: &Named, now: Timestamp) -> bool {
        let base = || self.base && named.branches.contains(&pr.repo);
        let heard = || self.events && subject.is_named(pr, named);
        self.subject != *subject || self.again <= now || heard() || base()
    }
}

impl<G: GitHub, J: Judges, A: Acting> SelfMerging<G, J, A> {
    fn is_on(&self) -> bool {
        self.sending.room.read(|mailroom| mailroom.self_merge().is_some())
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
                self.ends(pr, seen)?;
            }
        }
        Ok(())
    }

    /// Writes down the end of the merge started on `pr` that GitHub shows as `seen`; nothing while more is to come.
    fn ends(&mut self, pr: &PullRequestRef, seen: Seen) -> Result<(), Refusal> {
        let end = match &seen {
            Seen::Done { .. } => MergeEnd::Merged,
            Seen::Unknown { until: None, .. } => MergeEnd::Otherwise,
            Seen::Unknown { until: Some(_), .. } | Seen::Runs { .. } | Seen::Waits { .. } => return Ok(()),
            // GitHub's refusal and a merge by somebody else read alike there.
            Seen::NotDone { .. } => match self.github.pr_states(std::slice::from_ref(pr)) {
                Ok(states) if states.get(pr).is_some_and(|state| *state != PrState::Merged) => MergeEnd::Refused,
                Ok(states) if states.contains_key(pr) => MergeEnd::Otherwise,
                unread => {
                    tracing::warn!(%pr, ?unread, "co_watch::selfmerge: GitHub does not say whether it merged");
                    let tries = self.judged.unread.entry(pr.clone()).or_default();
                    *tries += 1;
                    if *tries < TRIES {
                        return Ok(());
                    }
                    MergeEnd::Otherwise
                }
            },
        };
        self.judged.unread.remove(pr);
        self.sending.self_merge_ended(pr, seen, end)
    }

    /// Merges `complete`, or tells what stopped it in the last moment.
    fn merge(&mut self, complete: &Complete) -> Result<Standing, Refusal> {
        let Complete { line, act, .. } = complete;
        let doer = self.acts.of_member(act.kind(), act.repo()).clone();
        let before = self.acting.before(act, &doer, false);
        let before = before.map_err(|why| Refusal::new(format!("GitHub shows no merge to start: {why}")))?;
        // The merge would mark it ready, and its author has just said that it is not.
        if before.draft {
            return Ok(Standing::Waits);
        }
        self.judge.unstopped(complete)?;
        match self.sending.starts_self_merge(complete, before.clone()) {
            Ok(()) => {}
            // Each is a change of the log since the line was judged, and brings the next judgement.
            Err(NotStarted::Off | NotStarted::Moved | NotStarted::Held | NotStarted::Before | NotStarted::Busy) => {
                return Ok(Standing::Waits);
            }
            Err(NotStarted::Unlogged(error)) => {
                return Err(Refusal::new(format!("its start was not written down: {error}")));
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
        self.ends(&line.pr, seen)?;
        Ok(Standing::Waits)
    }

    /// What `complete` still waits for at `now`, by its line's moment in the log: its author, where an approve with a
    /// finding came after the line, or the end of the wait after the line and the last verdict; none where it is over.
    fn waits(&self, complete: &Complete, now: Timestamp) -> Result<Option<Standing>, Refusal> {
        if complete.wait <= SignedDuration::ZERO && complete.noted.is_none() {
            return Ok(None);
        }
        let id = complete.line.id;
        let logged = self.sending.room.read(|mailroom| mailroom.line(id));
        let logged = logged.ok_or_else(|| Refusal::new(format!("the log does not hold {id}")))?;
        let asked = Timestamp::from(logged.message().map_err(Refusal::of)?.at);
        if let Some((by, _)) = complete.noted.as_ref().filter(|(_, at)| Timestamp::from(*at) > asked) {
            return Ok(Some(Standing::Noted(by.clone())));
        }
        let last = complete.judged.map_or(asked, |judged| asked.max(judged.into()));
        let until = last + complete.wait;
        Ok((until > now).then_some(Standing::Until(until)))
    }

    /// Judges the line on `pr` at `now`, and merges it where nothing is missing at a second look either.
    fn look(&mut self, pr: &PullRequestRef, now: Timestamp) -> Result<Standing, Refusal> {
        let first = self.judge.standing(pr)?;
        if let Standing::Merges(complete) = &first
            && let Some(waits) = self.waits(complete, now)?
        {
            return Ok(waits);
        }
        match first {
            Standing::Merges(_) => match self.judge.standing(pr)? {
                Standing::Merges(complete) => self.merge(&complete),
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
        let mut read = Read {
            subject,
            again: now + WHOLE,
            events: true,
            base: false,
            failed: 0,
            runs: None,
        };
        let why = match looked {
            Ok(Standing::ByHand) => {
                read.events = false;
                // Told, since the line itself rang nobody.
                vec![format!(
                    "its repository is not in `[gate.merge.self]` (a {} merges it)",
                    called(MANAGER)
                )]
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
            // Its author is told, by the pass.
            Ok(Standing::Noted(_)) => Vec::new(),
            Ok(Standing::Until(until)) => {
                read.again = until;
                Vec::new()
            }
            Ok(Standing::Untold) => {
                read.again = now + AGAIN;
                Vec::new()
            }
            Ok(Standing::Left { why, base }) => {
                read.base = base;
                why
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
    type Told = ();
    type Error = Refusal;

    fn every(&self, _: Timestamp) -> Duration {
        IDLE
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Moved::of(self.news.clone()))))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.sending.self_merge_fails(&self.why)?;
        Ok(Vec::new())
    }
}

impl Told {
    /// What of `why` the managers have not been told of `line`'s head, which `told` holds from here.
    fn news(told: &mut BTreeMap<PullRequestRef, Told>, line: &MergeLine, why: Vec<String>) -> Vec<String> {
        let told = told.entry(line.pr.clone()).or_insert_with(|| Told {
            head: line.sha.clone(),
            why: BTreeSet::new(),
        });
        if told.head != line.sha {
            told.head.clone_from(&line.sha);
            told.why.clear();
        }
        why.into_iter().filter(|why| told.why.insert(why.clone())).collect()
    }
}

impl<G, J, A> Duty for SelfMerging<G, J, A>
where
    G: GitHub + Send + Sync + 'static,
    J: Judges,
    A: Acting + Send + 'static,
{
    const NAME: &'static str = "selfmerge";
    type Told = BTreeMap<PullRequestRef, Told>;
    type Error = Refusal;

    fn every(&self, now: Timestamp) -> Duration {
        let open = self
            .sending
            .room
            .read(|mailroom| mailroom.open_self_merges().next().is_some());
        if open {
            return PAUSE;
        }
        let next = self.judged.reads.values().map(|read| read.again).min();
        next.map_or(IDLE, |next| {
            Duration::try_from(next.duration_since(now)).map_or(PAUSE, |left| left.max(PAUSE))
        })
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Moved::of(self.news.clone()))))
    }

    fn pass(&mut self, told: &mut Self::Told, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.read_back()?;
        let lines = self.lines()?;
        let named = mem::take(&mut *self.news.named());
        if !self.is_on() {
            self.judged.reads.clear();
            told.clear();
            return Ok(Vec::new());
        }
        let stands = |pr: &PullRequestRef| lines.iter().any(|(line, _)| line.pr == *pr);
        self.judged.reads.retain(|pr, _| stands(pr));
        told.retain(|pr, _| stands(pr));
        let (mut left, mut tells) = (Vec::new(), Vec::new());
        for (line, subject) in lines {
            let read = self.judged.reads.get(&line.pr);
            if read.is_some_and(|read| !read.is_due(&line.pr, &subject, &named, now)) {
                continue;
            }
            if self.is_busy(&line.pr.repo) {
                // What was heard of it is spent by now.
                self.judged.reads.remove(&line.pr);
                continue;
            }
            let looked = self.look(&line.pr, now);
            if !self.is_on() {
                break;
            }
            if let Ok(Standing::Noted(by)) = &looked {
                let why = format!("{by} approved it with a finding after the line");
                if !Told::news(told, &line, vec![why.clone()]).is_empty() {
                    let text = format!(
                        "Your merge line on {} at {} merges nothing: {why}. Read it. Then either push what it asks for, or \
                         send the line again.",
                        line.pr, line.sha
                    );
                    tells.push(Tell::ask(line.by.clone(), text, Wake::Now));
                }
            }
            let why = self.keep(&line, subject, looked, now);
            for why in Told::news(told, &line, why) {
                let why = self.sending.secrets.clean(why);
                let why = why.trim_end().replace('\n', "\n  ");
                left.push(format!("- {} at {}: {why}", line.pr, line.sha));
            }
        }
        if !left.is_empty() {
            let text = format!("These merge lines do not merge by themselves:\n{}", left.join("\n"));
            tells.push(Tell::notice(MANAGER, text, Wake::Now));
        }
        Ok(tells)
    }
}

impl<G, J, A> SelfMerging<G, J, A> {
    /// The lines that say they may merge by themselves and were not started at their heads, the oldest first: of each
    /// request its author's, and where that has none another member's, whom the judgement tells so.
    fn lines(&self) -> Result<Vec<(MergeLine, Subject)>, Refusal> {
        let room = &self.sending.room;
        let mut asked: Vec<MergeLine> = room.read(|mailroom| {
            let started = |line: &MergeLine| {
                let head = line.sha.parse();
                head.is_ok_and(|head| mailroom.was_self_merged(&line.pr, &head))
            };
            let lines = mailroom.last_lines();
            let lines = lines.filter(|line| line.by_itself.is_some() && !started(line));
            lines.cloned().collect()
        });
        asked.sort_by_key(|line| line.id);
        let mut followed = Subject::followed(room, &self.staff)?;
        let mut lines = Vec::new();
        for line in asked {
            let authors = followed.get(&line.pr).and_then(Subject::line);
            if authors.is_none_or(|authors| authors.id == line.id)
                && let Some(subject) = followed.remove(&line.pr)
            {
                lines.push((line, subject));
            }
        }
        Ok(lines)
    }

    /// Whether a merge in `repo` was started and has not ended.
    fn is_busy(&self, repo: &Repo) -> bool {
        self.sending.room.read(|mailroom| mailroom.self_merges_in(repo))
    }
}
