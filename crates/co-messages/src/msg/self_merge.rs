//! `self_merge.switch`, `self_merge.standing` and `self_merge.list`: whether complete merge lines merge by themselves,
//! and which did. And what the daemon writes down of each merge it starts so: before the start, and how it ended.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
};

use co_core::{
    At,
    MANAGER,
    PullRequestRef,
    Refusal,
    WATCHER,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_github::{
    Act,
    Before,
    Seen,
};
use co_store::{
    called::called,
    roster::Directory,
};
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};
use thiserror::Error;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    button::Grade,
    members::Reach,
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            MergeLine,
            MessageId,
            Record,
            SelfMergeEnded,
            SelfMergeOff,
            SelfMergeStarted,
            Switch,
            Wake,
        },
        self_merges::StartedMerge,
    },
    msg::press::{
        NotPressed,
        Pressing,
    },
    queue::{
        SelfMerge,
        SelfMergeRoute,
        SelfMergeSwitch,
        SelfMergeSwitchRoute,
        SelfMergesRoute,
    },
    send::Sending,
};

/// A merge line that may merge by itself now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Complete {
    /// The line.
    pub line: MergeLine,
    /// The merge, at the head the line names.
    pub act: Act,
    /// Whose approves count there.
    pub approved: Vec<String>,
    /// When the last verdict on it was given; none where it has none.
    pub judged: Option<At>,
    /// How long after the line and that verdict it merges at the earliest.
    pub wait: SignedDuration,
    /// The line that tells of the passed check of the files its merge makes; none where no such check ran.
    pub checked: Option<String>,
}

/// What becomes of a merge line that says it may merge by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Its repository merges none by itself: a manager merges it, as every other line.
    ByHand,
    /// Another request's merge is missing, which GitHub tells.
    Waits,
    /// Nothing is missing but the time until then.
    Until(Timestamp),
    /// The end of a check is missing, which GitHub tells.
    Runs,
    /// The same, and no event tells when it ends: GitHub works out whether it merges, or the owner stops all work.
    Untold,
    /// Nothing is missing but what the lints say of its last commit, which their duty tells.
    Unread,
    /// Somebody has to clear something first.
    Left {
        /// What, and who clears it, a line each.
        why: Vec<String>,
        /// Whether some of it is the branch it goes into, which no event of the request changes.
        base: bool,
        /// Whether some of it is what its author has to compare, whose answer is no event of the request either.
        bond: bool,
        /// The reviewer that has to clear a line of `why`, by that line.
        readers: BTreeMap<String, String>,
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
    /// It was started at this head and starts there no more.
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
    /// Not at all: the request stands as it did, and is judged anew to start once more.
    Again,
    /// Not at all: the request stands as it did, and a person merges it.
    Refused,
    /// Otherwise than started, or nobody can tell: nothing merges by itself from here.
    Otherwise,
}

impl Sending {
    /// Writes down the merge of `complete` before it starts, from what stood `before` on GitHub. Refused, with nothing
    /// written, where the log says by now that it may not: what was read of the line, the holds and the switch may be
    /// older than a member's word against it.
    pub fn starts_self_merge(
        &self,
        complete: &Complete,
        before: Before,
    ) -> Result<(), NotStarted> {
        let Complete {
            line,
            act,
            approved,
            ..
        } = complete;
        let start = SelfMergeStarted {
            line: line.id,
            at: self.clock.now().into(),
            act: act.clone(),
            approved: approved.clone(),
            before,
        };
        let staged = |mailroom: &Mailroom| {
            let stands = line.by_itself.is_some() && mailroom.line_stands(line);
            let against = match mailroom.self_merge() {
                None => Some(NotStarted::Off),
                Some(_) if !stands => Some(NotStarted::Moved),
                Some(_) if !mailroom.pr_holds(&line.pr).is_empty() => {
                    Some(NotStarted::Held)
                }
                Some(_) if mailroom.was_self_merged(&line.pr, act.head()) => {
                    Some(NotStarted::Before)
                }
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

    /// Turns it off where the daemon can't run it, for the reason `why`, and tells the managers, with the lines left to
    /// them. Where it is off already, it logs nothing.
    pub fn self_merge_fails(&self, why: &str) -> Result<(), Refusal> {
        let at = self.clock.now().into();
        let why = self.secrets.clean(why.to_owned());
        let staff = self.staff.reach();
        let staged = |mailroom: &Mailroom| {
            let records = mailroom.self_merge().map(|_| {
                let left = mailroom.left_to_managers(None);
                let text = format!(
                    "Merging by itself is off: the daemon can't run it: {why}\n`co self-merge on` turns it on again."
                );
                let text = iter::once(text).chain(left).collect::<Vec<_>>().join("\n");
                let to_managers =
                    |reach: &Reach| WatcherNotice::to_managers(&reach.directory, text, at, Wake::Now).ok();
                let told = staff.as_ref().ok().and_then(to_managers);
                let off = Record::SelfMergeOff(SelfMergeOff {
                    by: WATCHER.to_owned(),
                    at,
                    pr: None,
                });
                let told = told.map(|notice| Record::Sent(notice.sent(mailroom.next_id())));
                iter::once(off).chain(told).collect()
            });
            Ok::<_, Refusal>((records.unwrap_or_default(), ()))
        };
        self.room.append(staged, |_, ()| ()).map_err(|e| {
            e.or(|e| Refusal::new(format!("merging by itself did not turn off: {e}")))
        })
    }

    /// Writes down that the merge of `pr` that was started last ended as `seen`, which is `end`, and tells the managers in
    /// the same write, and the sender of the line it was started on where it is left to a person. An end that nobody
    /// meant turns the switch off with it.
    pub fn self_merge_ended(
        &self,
        pr: &PullRequestRef,
        seen: Seen,
        end: MergeEnd,
    ) -> Result<(), Refusal> {
        // The end and the off are logged where nobody can be told, too.
        let managers = self
            .staff
            .reach()
            .and_then(|reach| reach.directory.resolve(MANAGER));
        let at = self.clock.now().into();
        let seen = self.secrets.without_secrets(seen);
        let why = match &seen {
            Seen::Done { by: Some(by), .. } => format!(" by {by}"),
            Seen::NotDone { why }
            | Seen::Unknown { why, .. }
            | Seen::Waits { why, .. } => format!(": {why}"),
            Seen::Done { by: None, .. } | Seen::Runs { .. } => String::new(),
        };
        let text = match end {
            // Its author hears of it as of every merge, and of one that starts once more by how that ends.
            MergeEnd::Merged | MergeEnd::Again => None,
            MergeEnd::Refused => Some(format!(
                "{pr} was to merge by itself and did not{why}\nIt merges by hand at this head."
            )),
            MergeEnd::Otherwise => Some(format!(
                "Merging by itself is off: {pr} was started, and GitHub shows something else{why}\n`co self-merge on` \
                 turns it on again."
            )),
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
            again: end == MergeEnd::Again,
        });
        let refused = text.clone().filter(|_| end == MergeEnd::Refused);
        let staged = |mailroom: &Mailroom| {
            let left = off
                .as_ref()
                .and_then(|_| mailroom.left_to_managers(Some(pr)));
            let told = managers.ok().zip(text).map(|(to, text)| WatcherNotice {
                address: MANAGER.to_owned(),
                to,
                text: iter::once(text).chain(left).collect::<Vec<_>>().join("\n"),
                at,
                wake: Wake::Now,
            });
            let heard = told.as_ref().map_or(&[][..], |told| &told.to[..]);
            let started = mailroom
                .open_self_merges()
                .find(|merge| merge.start.pr() == Some(pr));
            let sender = started.and_then(|merge| {
                mailroom
                    .merge_lines(pr)
                    .find(|line| line.id == merge.start.line)
            });
            let sender = sender
                .map(|line| &line.by)
                .filter(|by| !heard.contains(by))
                .zip(refused);
            let sender = sender.map(|(by, text)| {
                let notice = WatcherNotice::to_member(by, text, at, Wake::Now);
                mailroom.of_request(notice, by, pr)
            });
            let told = mailroom.next_ids().zip(told.into_iter().chain(sender));
            let told = told.map(|(id, notice)| Record::Sent(notice.sent(id)));
            Ok::<_, Refusal>((iter::once(ended).chain(off).chain(told).collect(), ()))
        };
        self.room.append(staged, |_, ()| ()).map_err(|e| {
            e.or(|e| Refusal::new(format!("the end of a merge did not log: {e}")))
        })
    }
}

impl Answer<SelfMergeSwitchRoute> for Sending {
    /// Turns it on for a manager, as the daemon knows the caller, and off for any member. A switch to what stands
    /// already logs nothing.
    fn answer(
        &self,
        asking: &Asking,
        switch: SelfMergeSwitch,
    ) -> Result<SelfMerge, Refusal> {
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let member = asking.member.as_str();
        if switch == SelfMergeSwitch::On && !directory.is_manager(member) {
            return Err(Refusal::new(format!(
                "a {} alone lets merge lines merge by themselves",
                called(MANAGER)
            )));
        }
        let by = Switch {
            by: member.to_owned(),
            at: self.clock.now().into(),
        };
        let staged = |mailroom: &Mailroom| {
            Ok::<_, Refusal>((mailroom.self_merge_to(switch, by, Some(directory)), ()))
        };
        self.room
            .append(staged, |mailroom, ()| {
                SelfMerge::of(mailroom.self_merge(), directory)
            })
            .map_err(|e| {
                e.or(|unlogged| Refusal::new(format!("it did not switch: {unlogged}")))
            })
    }
}

impl Pressing {
    /// The owner turns it `to`. On takes a press that counts for each act: what merges from there on, nobody presses any
    /// more. A switch to what stands already logs nothing.
    pub(crate) fn self_merge(
        &self,
        to: SelfMergeSwitch,
        grade: Grade,
    ) -> Result<(), NotPressed> {
        if to == SelfMergeSwitch::On && !grade.is_full() {
            return Err(NotPressed::OnTakesPasskey);
        }
        let by = Switch {
            by: OWNER_WORD.to_owned(),
            at: self.clock.now().into(),
        };
        let reach = self.staff.reach().ok();
        let staff = reach.as_ref().map(|reach| &*reach.directory);
        let staged = |mailroom: &Mailroom| {
            Ok::<_, NotPressed>((mailroom.self_merge_to(to, by, staff), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))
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
    fn answer(
        &self,
        _asking: &Asking,
        since: Option<Date>,
    ) -> Result<Vec<StartedMerge>, Refusal> {
        let since = since.unwrap_or_else(|| SelfMergesRoute::first_day(self.clock.now()));
        Ok(self
            .room
            .read(|mailroom| mailroom.self_merges_since(since).cloned().collect()))
    }
}

impl Mailroom {
    /// The message to the managers in `staff` that `by` turned it off, with the lines left to them; none where no line
    /// is open or no manager is on the staff.
    pub(crate) fn told_at_off(
        &self,
        by: &str,
        at: At,
        staff: &Directory,
    ) -> Option<Record> {
        let left = self.left_to_managers(None)?;
        let who = match by == OWNER_WORD {
            true => OWNER.to_string(),
            false => called(staff.label(by)).to_string(),
        };
        let text = format!("{who} turned merging by itself off.\n{left}");
        let notice = WatcherNotice::to_managers(staff, text, at, Wake::Now).ok()?;
        Some(Record::Sent(notice.sent(self.next_id())))
    }

    /// What tells the managers of the merge lines that wait on them from now, which rang nobody; none where none is
    /// open. The line on `but` is told already.
    fn left_to_managers(&self, but: Option<&PullRequestRef>) -> Option<String> {
        let asks = self.open_asks().into_iter();
        let quiet: BTreeSet<MessageId> = asks
            .filter(|(_, ask)| !ask.sent.prompts())
            .map(|(_, ask)| ask.sent.id)
            .collect();
        let lines: Vec<String> = self
            .last_lines()
            .filter(|line| quiet.contains(&line.id) && Some(&line.pr) != but)
            .map(|line| format!("- {} at {}, by {}", line.pr, line.sha, line.id))
            .collect();
        (!lines.is_empty())
            .then(|| format!("These merge lines wait on you:\n{}", lines.join("\n")))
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
