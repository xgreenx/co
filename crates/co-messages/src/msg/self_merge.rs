//! `self_merge.switch`, `self_merge.standing` and `self_merge.list`: whether complete merge lines merge by themselves,
//! and which did. And what the daemon writes down of each merge it starts so: before the start, and how it ended.

use std::iter;

use co_core::{MANAGER, PullRequestRef, Refusal, WATCHER};
use co_github::{Act, Before, Seen};
use co_store::roster::Directory;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use thiserror::Error;

use crate::answer::{Answer, Asking};
use crate::messages::WatcherNotice;
use crate::messages::mailroom::{Mailroom, MailroomError};
use crate::messages::record::{MergeLine, Record, SelfMergeEnded, SelfMergeOff, SelfMergeStarted, Switch, Wake};
use crate::messages::self_merges::StartedMerge;
use crate::queue::{SelfMerge, SelfMergeRoute, SelfMergeSwitch, SelfMergeSwitchRoute, SelfMergesRoute};
use crate::send::Sending;

/// A merge line that may merge by itself now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Complete {
    /// The line.
    pub line: MergeLine,
    /// The merge, at the head the line names.
    pub act: Act,
    /// Whose approves count there.
    pub approved: Vec<String>,
}

/// What becomes of a merge line that says it may merge by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Its repository merges none by itself: a manager merges it, as every other line.
    ByHand,
    /// Another request's merge is missing, which GitHub tells.
    Waits,
    /// The end of a check is missing, which GitHub tells.
    Runs,
    /// The same, and no event tells when it ends: GitHub works out whether it merges, or the owner stops all work.
    Untold,
    /// Somebody has to clear something first.
    Left {
        /// What, and who clears it, a line each.
        why: Vec<String>,
        /// Whether some of it is the branch it goes into, which no event of the request changes.
        base: bool,
    },
    /// Nothing is missing.
    Merges(Box<Complete>),
}

/// Why a merge was not started, though GitHub and the store hold nothing against it.
#[derive(Debug, Error)]
pub enum NotStarted {
    /// The switch is off.
    #[error("merging by itself is off")]
    Off,
    /// The line was answered, or a later one of its author stands.
    #[error("its merge line no longer stands")]
    Moved,
    /// A member holds it.
    #[error("a member holds it")]
    Held,
    /// It was started once at this head.
    #[error("its merge was started at this head before")]
    Before,
    /// Another merge in its repository has not ended.
    #[error("another merge of its repository has not ended")]
    Busy,
    /// The start was not written down.
    #[error(transparent)]
    Unlogged(#[from] MailroomError),
}

/// How a started merge ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeEnd {
    /// As it was started.
    Merged,
    /// Not at all: the request stands as it did, and a person merges it.
    Refused,
    /// Otherwise than started, or nobody can tell: nothing merges by itself from here.
    Otherwise,
}

impl Sending {
    /// Writes down the merge of `complete` before it starts, from what stood `before` on GitHub. Refused, with nothing
    /// written, where the log says by now that it may not: what was read of the line, the holds and the switch may be
    /// older than a member's word against it.
    pub fn starts_self_merge(&self, complete: &Complete, before: Before) -> Result<(), NotStarted> {
        let Complete { line, act, approved } = complete;
        let start = SelfMergeStarted {
            line: line.id,
            at: self.clock.now().into(),
            act: act.clone(),
            approved: approved.clone(),
            before,
        };
        let staged = |mailroom: &Mailroom| {
            let stands = |last: &MergeLine| last.id == line.id && last.by_itself.is_some();
            let against = match mailroom.self_merge() {
                None => Some(NotStarted::Off),
                Some(_) if !mailroom.last_merge_lines(&line.pr).any(stands) => Some(NotStarted::Moved),
                Some(_) if !mailroom.pr_holds(&line.pr).is_empty() => Some(NotStarted::Held),
                Some(_) if mailroom.was_self_merged(&line.pr, act.head()) => Some(NotStarted::Before),
                Some(_) if mailroom.self_merges_in(act.repo()) => Some(NotStarted::Busy),
                Some(_) => None,
            };
            match against {
                Some(why) => Err(why),
                None => Ok((vec![Record::SelfMergeStarted(start)], ())),
            }
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotStarted::Unlogged))
    }

    /// Writes down that the merge of `pr` that was started last ended as `seen`, which is `end`, and tells the managers in
    /// the same write. An end that nobody meant turns the switch off with it.
    pub fn self_merge_ended(&self, pr: &PullRequestRef, seen: Seen, end: MergeEnd) -> Result<(), Refusal> {
        let managers = self.staff.reach()?.directory.resolve(MANAGER)?;
        let at = self.clock.now().into();
        let seen = self.secrets.without_secrets(seen);
        let why = match &seen {
            Seen::Done { by: Some(by), .. } => format!(" by {by}"),
            Seen::NotDone { why } | Seen::Unknown { why, .. } => format!(": {why}"),
            Seen::Done { by: None, .. } | Seen::Runs { .. } => String::new(),
        };
        let (text, wake) = match end {
            MergeEnd::Merged => (format!("{pr} merged by itself{why}"), Wake::Ride),
            MergeEnd::Refused => (
                format!("{pr} was to merge by itself and did not{why}\nIt merges by hand at this head."),
                Wake::Now,
            ),
            MergeEnd::Otherwise => (
                format!(
                    "Merging by itself is off: {pr} was started, and GitHub shows something else{why}\n`co self-merge \
                     on` turns it on again."
                ),
                Wake::Now,
            ),
        };
        let off = (end == MergeEnd::Otherwise).then(|| {
            Record::SelfMergeOff(SelfMergeOff {
                by: WATCHER.to_owned(),
                at,
                pr: Some(pr.clone()),
            })
        });
        let ended = Record::SelfMergeEnded(SelfMergeEnded {
            pr: pr.clone(),
            at,
            seen,
        });
        let staged = |mailroom: &Mailroom| {
            let left = off.as_ref().and_then(|_| mailroom.left_to_managers(Some(pr)));
            let notice = WatcherNotice {
                address: MANAGER.to_owned(),
                to: managers,
                text: iter::once(text).chain(left).collect::<Vec<_>>().join("\n"),
                at,
                wake,
            };
            let told = Record::Sent(notice.sent(mailroom.next_id()));
            Ok::<_, Refusal>((iter::once(ended).chain(off).chain([told]).collect(), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(|e| Refusal::new(format!("the end of a merge did not log: {e}"))))
    }
}

impl Answer<SelfMergeSwitchRoute> for Sending {
    /// Turns it on for a manager, as the daemon knows the caller, and off for any member. A switch to what stands
    /// already logs nothing.
    fn answer(&self, asking: &Asking, switch: SelfMergeSwitch) -> Result<SelfMerge, Refusal> {
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let member = asking.member.as_str();
        if switch == SelfMergeSwitch::On && !directory.is_manager(member) {
            return Err(Refusal::new("a manager alone lets merge lines merge by themselves"));
        }
        let (by, at) = (member.to_owned(), self.clock.now().into());
        let label = directory.label(member);
        let staged = |mailroom: &Mailroom| {
            let records = match (switch, mailroom.self_merge()) {
                (SelfMergeSwitch::On, None) => vec![Record::SelfMergeOn(Switch { by, at })],
                (SelfMergeSwitch::Off, Some(_)) => {
                    let left = mailroom.left_to_managers(None).map(|left| {
                        let text = format!("{label} turned merging by itself off.\n{left}");
                        WatcherNotice::to_managers(directory, text, at, Wake::Now)
                    });
                    let told = left
                        .transpose()?
                        .map(|notice| Record::Sent(notice.sent(mailroom.next_id())));
                    let off = Record::SelfMergeOff(SelfMergeOff { by, at, pr: None });
                    iter::once(off).chain(told).collect()
                }
                (SelfMergeSwitch::On, Some(_)) | (SelfMergeSwitch::Off, None) => Vec::new(),
            };
            Ok::<_, Refusal>((records, ()))
        };
        self.room
            .append(staged, |mailroom, ()| SelfMerge::of(mailroom.self_merge(), directory))
            .map_err(|e| e.or(|unlogged| Refusal::new(format!("it did not switch: {unlogged}"))))
    }
}

impl Answer<SelfMergeRoute> for Sending {
    /// How it stands, for any caller.
    fn answer(&self, _asking: &Asking, (): ()) -> Result<SelfMerge, Refusal> {
        let reach = self.staff.reach()?;
        Ok(self
            .room
            .read(|mailroom| SelfMerge::of(mailroom.self_merge(), &reach.directory)))
    }
}

impl Answer<SelfMergesRoute> for Sending {
    /// For any caller, as the merge lines are.
    fn answer(&self, _asking: &Asking, since: Option<Date>) -> Result<Vec<StartedMerge>, Refusal> {
        let day = |at: Timestamp| at.to_zoned(TimeZone::UTC).date();
        let since = since.unwrap_or_else(|| {
            let today = day(self.clock.now());
            today.saturating_sub(SelfMergesRoute::DAYS.days())
        });
        let is_asked = |merge: &&StartedMerge| day(merge.start.at.into()) >= since;
        Ok(self
            .room
            .read(|mailroom| mailroom.self_merges().filter(is_asked).cloned().collect()))
    }
}

impl Mailroom {
    /// What tells the managers of the merge lines that wait on them from now, which rang nobody; none where none is
    /// open. The line on `but` is told already.
    fn left_to_managers(&self, but: Option<&PullRequestRef>) -> Option<String> {
        let lines: Vec<String> = self
            .last_lines()
            .filter(|line| line.by_itself.is_some() && Some(&line.pr) != but)
            .map(|line| format!("- {} at {}, by {}", line.pr, line.sha, line.id))
            .collect();
        (!lines.is_empty()).then(|| format!("These merge lines wait on you:\n{}", lines.join("\n")))
    }
}

impl SelfMerge {
    /// How `on`, the switch that stands, reads with its member's name in `directory`.
    fn of(on: Option<&Switch>, directory: &Directory) -> SelfMerge {
        match on {
            Some(Switch { by, at }) => SelfMerge::On {
                by: directory.label(by).to_owned(),
                at: *at,
            },
            None => SelfMerge::Off,
        }
    }
}
