//! Who may hand in what: the daemon applies the writes of the members' commands, and reads each line before it does.
//!
//! A line names the member who hands it in, and one table says which roles may hand in its kind. The rules that go by
//! the state of a task stand in the commands, but for whose row or blocker a line ends and which row it says does not
//! work, which is asked here too.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    ARCHITECT,
    At,
    Body,
    ChangeName,
    CompanyRoles,
    Designs,
    Event,
    Finished,
    LookOpened,
    MANAGER,
    NamesChange,
    PrSettled,
    PrUntagged,
    Refusal,
    RoleKey,
    RoleNames,
    SECURITY_AUDITOR,
    StepTaken,
    TEAM_LEAD,
    TaskId,
    Verdict,
    VerdictAct,
    company::OWNER_WORD,
    daemon::Route,
};
use co_ledger::{
    decisions,
    gripes,
    notes,
    reminders,
};
use co_messages::answer::Asking;
use co_store::{
    Row,
    action::{
        Act,
        Action,
        Endings,
    },
    assignments::Assignments,
    log::LogRow as _,
    order::{
        self,
        Subtask,
    },
    roster::{
        self,
        Directory,
        Roster,
        SeatOf,
        Session,
        TellsConversation,
    },
    steps::StepRow,
    store::{
        CURRENT,
        Hand,
        Handed,
        ReadStore,
    },
    task::{
        Step,
        Task,
        TaskFile,
        Tasks as _,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use thiserror::Error;

use crate::{
    answers::{
        AnswerRow,
        OWN_FILES,
    },
    company::Company,
    keptanswers::{
        KEPT_FILES,
        KeptRow,
    },
    opened::Opener,
    plan::HandFile,
    step::{
        AUTO,
        says_why,
    },
};

/// The folder of a task's threads.
const THREADS: &str = "threads/";

/// `store.write`: a write that a command decided, for the daemon to apply. An ask that a restart cut is told as lost.
pub struct WriteRoute;

impl Route for WriteRoute {
    const NAME: &'static str = "store.write";
    type Ask = Handed;
    type Answer = Applied;
}

/// What the daemon did with a write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Applied {
    /// It looked at it under the store's lock.
    Took(Hand),
    /// It refuses it, as it does every write of a caller that is no member.
    Refused(String),
}

/// Which roles may hand in a kind of line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hands {
    /// Every member.
    Any,
    /// A manager or a team lead.
    Leads,
    /// A manager.
    Manager,
    /// A manager, a team lead or a security auditor.
    Keepers,
    /// No member: the daemon alone writes it, or only an older version did.
    Daemon,
}

/// Why a line is not taken.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NotHanded {
    /// It names another writer than the member who hands it in.
    #[error("a line of {path} is by {by}, and {member} hands it in")]
    Another {
        /// The file.
        path: String,
        /// Whom the line names.
        by: String,
        /// Who hands it in.
        member: String,
    },
    /// The member's roles may not hand in the kind.
    #[error("{member} may not hand in a line `{kind}` of {path}")]
    Kind {
        /// The file.
        path: String,
        /// The kind.
        kind: String,
        /// Who hands it in.
        member: String,
    },
    /// A verdict in a role that the member does not hold.
    #[error("{member} gives a verdict as {role}, and does not hold that role")]
    Role {
        /// The role.
        role: String,
        /// Who hands it in.
        member: String,
    },
    /// A line that ends or lets go what is another member's.
    #[error("{member} may not end {what} of {task}, which is not its own")]
    Theirs {
        /// The row, the blocker or the tag.
        what: String,
        /// Its task.
        task: String,
        /// Who hands it in.
        member: String,
    },
    /// A record of a change that the member may not open or link so.
    #[error("{why}")]
    Change {
        /// Why.
        why: String,
    },
    /// A review that says it is apart from any work, from another conversation than one that was begun for it.
    #[error(
        "only a conversation that was begun for the review of {0}, and knows nothing else, reviews it apart from the work"
    )]
    NotApart(String),
    /// A word that a row does not work which is not whole, or is about a row that can't fail.
    #[error("{0}")]
    Fails(String),
    /// A line that names a conversation which the chat of its member does not run.
    #[error(
        "a line of {path} names conversation {conversation} as {member}'s, whose chat does not run it"
    )]
    Conversation {
        /// The file.
        path: String,
        /// The conversation.
        conversation: String,
        /// Who hands it in.
        member: String,
    },
    /// A line of what a chat was given, or of which conversation it runs, dated after now.
    #[error("a line of {path} is dated {at}, which is still to come")]
    Ahead {
        /// The file.
        path: String,
        /// Its date.
        at: At,
    },
    /// A line that does not read.
    #[error("a line of {path} does not read: {why}")]
    Unread {
        /// The file.
        path: String,
        /// Why.
        why: String,
    },
}

impl NotHanded {
    fn unread(path: &str, why: impl fmt::Display) -> NotHanded {
        NotHanded::Unread {
            path: path.to_owned(),
            why: why.to_string(),
        }
    }

    /// `line` of `path` as a line of its log.
    fn reads<L: DeserializeOwned>(path: &str, line: &str) -> Result<L, NotHanded> {
        serde_json::from_str(line).map_err(|error| NotHanded::unread(path, error))
    }

    fn unknown(path: &str) -> NotHanded {
        NotHanded::unread(path, "no kind that co knows")
    }
}

/// What a line outside a task's log says of itself.
#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    by: Option<String>,
    #[serde(default)]
    session: Option<String>,
}

impl Hands {
    /// The roles that may hand in an event. A new kind stands here before it compiles.
    pub fn of(body: &Body) -> Hands {
        match body {
            // co itself writes one for a request that is linked before triage.
            Body::Routed(routed) if routed.note.starts_with(AUTO) => Hands::Any,
            // co takes a step by itself with what a member did.
            Body::StepTaken(taken) if taken.note.starts_with(AUTO) => Hands::Any,
            Body::StepTaken(taken) if taken.step != Step::Done.name() => Hands::Leads,
            // The word that sets it is the owner's own, which the daemon hears; whoever has the owner asked again takes
            // nothing.
            Body::MergesWithoutOwner(set) if set.word.is_some() => Hands::Daemon,
            Body::MergesWithoutOwner(set) if !set.on => Hands::Any,
            // So is the word that puts a member on a row.
            Body::Taken(taken) if taken.word.is_some() => Hands::Daemon,
            // The owner gives it in a terminal of their own, which the daemon looks at.
            Body::Verdict(verdict) if verdict.role == OWNER_WORD => Hands::Daemon,
            // The daemon alone reads what a change holds.
            Body::PrTagged(tagged) if !tagged.holds.is_empty() => Hands::Daemon,
            // Written anew with another role, or with none, it takes the named one off without a word.
            Body::PrTagged(tagged)
                if Designs::is_seat(&tagged.importance)
                    && !Designs::calls_its_role(&tagged.importance, &tagged.groups) =>
            {
                Hands::Daemon
            }
            // The roles that write a design are named for its row.
            Body::PrUntagged(untagged) if Designs::is_seat(&untagged.importance) => {
                Hands::Manager
            }
            // A member of a role that such a tag called takes it back too, which is asked beside this table.
            Body::PrUntagged(untagged) if untagged.reason.is_some() => Hands::Any,
            // A task's creation makes its writer the manager.
            Body::Created(_)
            | Body::Chatted(_)
            | Body::Joined(_)
            | Body::StepTaken(_)
            | Body::Assigned(_)
            | Body::Unassigned(_)
            | Body::MergesWithoutOwner(_)
            | Body::Routed(_)
            | Body::ReposAdded(_)
            | Body::ReposRemoved(_)
            | Body::Pinned(_)
            | Body::Moved(_)
            | Body::Granted(_)
            | Body::RunGranted(_)
            | Body::WindowGranted(_)
            | Body::ActGranted(_)
            | Body::PrHandedUp(_)
            | Body::PushLetGo(_) => Hands::Manager,
            // The last comes with a new `spec.md`.
            Body::Titled(_)
            | Body::Needed(_)
            | Body::FeatureSaid(_)
            | Body::Released(_)
            | Body::PlanSplit(_)
            | Body::RowsDesigned(_)
            | Body::PrTagged(_)
            | Body::PrUntagged(_)
            | Body::LintsPassed(_) => Hands::Leads,
            Body::KeptBack(_) => Hands::Keepers,
            Body::Dispatched(_)
            | Body::DispatchStarted(_)
            | Body::Ran(_)
            | Body::Merged(_)
            | Body::Standing(_)
            | Body::PrHeld(_)
            | Body::Blocker(_)
            | Body::Deployed(_)
            | Body::PrOutside(_)
            | Body::VersionTried(_)
            | Body::ReplyBegun(_)
            | Body::ReplyUndone(_)
            // The daemon posts what a team lead sends, and takes their other ends of an item with it.
            | Body::OwedEnded(_)
            | Body::ReviewEnded(_)
            | Body::Published(_)
            | Body::RunOver(_)
            | Body::Paused(_)
            | Body::Resumed(_)
            | Body::Unplaced(_)
            | Body::RowMoved(_)
            | Body::RowCancelled(_)
            | Body::Leftover(_)
            | Body::LookGiven(_)
            | Body::LookWaits(_) => Hands::Daemon,
            // Of the first two only what `Opener` lets pass is taken, which is asked beside this table.
            Body::ChangeOpened(_)
            | Body::ChangeShown(_)
            // co writes the second with a step that it takes by itself.
            | Body::Learned(_)
            | Body::LearnedOwed(_)
            // co writes the second beside the first, by what GitHub says of who opened it.
            | Body::PrLinked(_)
            | Body::PrCoworkers(_)
            | Body::WordAnswered(_)
            | Body::PrRow(_)
            | Body::PrRowLeft(_)
            | Body::PrHolds(_)
            | Body::PrMends(_)
            | Body::PrDecided(_)
            | Body::PrJoined(_)
            | Body::PrWentInto(_)
            | Body::PushCounts(_)
            | Body::PrLook(_)
            // co writes it with a verdict too, by what GitHub says.
            | Body::ReviewOwed(_)
            // Of a change that no pull request shows it is refused beside this table.
            | Body::PrSettled(_)
            // This, `LookTaken` and `LookEnded` are taken only together, as `co look fails` writes them.
            | Body::LookOpened(_)
            | Body::Message(_)
            | Body::Verdict(_)
            | Body::Resolved(_)
            | Body::Taken(_)
            | Body::Finished(_)
            | Body::ReviewsJudged(_)
            | Body::LookLater(_)
            | Body::RowOpened(_)
            | Body::WentBack(_)
            | Body::Summed(_)
            | Body::ActionSummed(_)
            | Body::LookTaken(_)
            | Body::LookEnded(_)
            | Body::PrHelped(_)
            | Body::ShapeAsked(_)
            | Body::ShapeSettled(_)
            | Body::PointAnswered(_)
            | Body::Left(_)
            | Body::LastRows(_)
            | Body::PieceNamed(_)
            | Body::NewsNamed(_)
            | Body::Told(_) => Hands::Any,
        }
    }

    /// The roles that may hand in a line of `kind` into the log of `folder`, outside every task.
    fn of_log(folder: &str, kind: &str) -> Hands {
        match (folder, kind) {
            ("gripes", "ended") => Hands::Manager,
            ("notes" | "gripes" | "reminders", _) | ("staff", "began" | "holds") => {
                Hands::Any
            }
            ("staff", "held" | "lifted" | "rest" | "rest-end")
            | (
                "decisions",
                "wanted" | "confirmed" | "agreed" | "said" | "fits" | "seconded",
            ) => Hands::Leads,
            ("decisions", "judged" | "read") => Hands::Daemon,
            // Any other line of a decision holds the owner's words.
            ("staff" | "order" | "decisions", _) => Hands::Manager,
            _ => Hands::Daemon,
        }
    }

    /// The roles that may write a task's file `path` whole. The commands let a member change its own row of the plan, and
    /// print the page of the decisions anew with a step it takes.
    fn of_file(path: &str) -> Hands {
        let named = path.split_once('/').map_or("", |(_, name)| name);
        let file = HandFile::ALL.into_iter().find(|file| file.name() == named);
        match file {
            Some(HandFile::Plan) => Hands::Any,
            None if named == TaskFile::Decisions.name() => Hands::Any,
            None => Hands::Daemon,
            Some(file) if file.writers().contains(&TEAM_LEAD) => Hands::Leads,
            Some(_) => Hands::Manager,
        }
    }
}

/// The member who hands a write in, among the others.
pub struct Giver<'g> {
    /// Who the kernel says it is.
    pub asking: &'g Asking,
    /// Every member.
    pub directory: &'g Directory,
    /// The store, whose lines a write may repeat.
    pub store: &'g ReadStore,
    /// Which conversation it hands in from.
    pub conversation: &'g dyn TellsConversation,
}

impl Giver<'_> {
    /// Refused where a line of `handed` names another writer, or is of a kind that no role of this member may hand in.
    pub fn may(&self, handed: &Handed) -> Result<(), NotHanded> {
        for (path, line) in handed.lines() {
            self.may_line(handed, path, line)?;
        }
        for (path, _) in handed.whole() {
            self.holds(Hands::of_file(path), path, "whole")?;
        }
        Ok(())
    }

    fn may_line(&self, handed: &Handed, path: &str, line: &str) -> Result<(), NotHanded> {
        let Some((folder, name)) = path.split_once('/') else {
            return self.holds(Hands::Daemon, path, "");
        };
        if !Task::is_id(folder) {
            return self.may_said(folder, path, line);
        }
        if name == CURRENT {
            return self.may_event(handed, (folder, path), line);
        }
        if name == TaskFile::Steps.name() {
            return self.may_step(handed, path, line);
        }
        if name.starts_with(OWN_FILES) {
            return self.may_answer(folder, path, line);
        }
        if name.starts_with(KEPT_FILES) {
            let row: KeptRow = NotHanded::reads(path, line)?;
            return match row.is_known() {
                true => self.is(path, row.session()),
                false => Err(NotHanded::unknown(path)),
            };
        }
        if name.starts_with(THREADS) {
            return Ok(());
        }
        // A new task's texts are whose the task is.
        match name.ends_with(".md") {
            true => self.holds(Hands::Manager, path, "text"),
            false => self.holds(Hands::Daemon, path, ""),
        }
    }

    fn may_event(
        &self,
        handed: &Handed,
        (task, path): (&str, &str),
        line: &str,
    ) -> Result<(), NotHanded> {
        let event =
            Event::from_json(line).map_err(|error| NotHanded::unread(path, error))?;
        let event = event.ok_or_else(|| NotHanded::unknown(path))?;
        match &event.body {
            // A handover keeps the conversations of the manager before.
            Body::Joined(_) if self.has(MANAGER) => return Ok(()),
            _ => self.is(path, &event.session)?,
        }
        match &event.body {
            // A manager gives the verdict of a subagent it ran, which the line names.
            Body::Verdict(verdict)
                if !self.stands_as(verdict.role.as_str())
                    && (verdict.name.is_empty() || !self.has(MANAGER)) =>
            {
                return Err(self.poses(verdict.role.as_str()));
            }
            Body::Verdict(verdict) => self.may_review(task, path, verdict)?,
            Body::Message(message) if !self.stands_as(message.role.as_str()) => {
                return Err(self.poses(message.role.as_str()));
            }
            Body::Taken(taken) => {
                self.not_ahead(path, event.at)?;
                if taken.member != self.asking.member.as_str() {
                    return Err(self.another(path, &taken.member));
                }
                self.is(path, &taken.name)?;
                if !self.stands_as(&taken.role) {
                    return Err(self.poses(&taken.role));
                }
            }
            Body::Finished(finished) => self.may_finish(task, path, finished)?,
            Body::Left(left) => match self.may_end(task, path, &left.row) {
                // Whoever says that a done row does not work frees it from its builder.
                Err(theirs @ NotHanded::Theirs { .. }) => {
                    let fails = self.may_fail(handed, (task, path), &left.row);
                    fails.map_err(|_| theirs)?;
                }
                may => may?,
            },
            Body::RowOpened(opened) => self.may_end(task, path, &opened.row)?,
            Body::WentBack(back) => {
                self.not_ahead(path, event.at)?;
                self.may_sum_up_row(task, path, &back.row)?;
            }
            Body::Summed(summed) => {
                self.may_sum_up_lent(task, path, &summed.row)?;
            }
            Body::ActionSummed(summed) => self.may_sum_up(task, path, &summed.action)?,
            Body::LookOpened(look) => self.may_fail(handed, (task, path), &look.row)?,
            Body::LookTaken(look) => self.may_fail(handed, (task, path), &look.row)?,
            Body::LookEnded(look) => self.may_fail(handed, (task, path), &look.row)?,
            Body::Resolved(resolved) => {
                self.may_resolve(task, path, &resolved.blocker)?;
            }
            Body::ShapeAsked(asked) if !self.has(ARCHITECT) => {
                self.may_end(task, path, &asked.row)?;
            }
            Body::ShapeSettled(settled) if !self.has(ARCHITECT) => {
                self.may_end(task, path, &settled.row)?;
            }
            Body::PrUntagged(untagged) if untagged.reason.is_some() => {
                self.may_untag(task, path, untagged)?;
            }
            Body::PrSettled(settled) => {
                self.may_settle(task, path, settled, event.body.kind())?;
            }
            Body::StepTaken(taken) if self.ends_review(task, path, taken)? => {
                return Ok(());
            }
            Body::ChangeOpened(opened) => {
                self.may_change(task, path, |opener| opener.may_open(opened))?;
            }
            Body::ChangeShown(shown) => {
                self.may_change(task, path, |opener| opener.may_show(shown))?;
            }
            Body::PieceNamed(named) => self.is(path, &named.member)?,
            Body::NewsNamed(named) => self.is(path, &named.member)?,
            Body::PrHelped(help) => self.is(path, &help.help.name)?,
            Body::KeptBack(kept) => {
                kept.auditor.iter().try_for_each(|by| self.is(path, by))?;
            }
            _ => {}
        }
        self.holds(Hands::of(&event.body), path, event.body.kind())
    }

    /// Whether `taken` is the end, with why, of a `task` that `co` opened for a review, and this member is its team lead.
    fn ends_review(
        &self,
        task: &str,
        path: &str,
        taken: &StepTaken,
    ) -> Result<bool, NotHanded> {
        if taken.step != Step::Done.name() || !says_why(&taken.note) {
            return Ok(false);
        }
        let task = self.store.shared(task);
        let task = task.map_err(|error| NotHanded::unread(path, error))?;
        let own = task.member_id(self.asking.member.as_str());
        let leads = task.members.get(own).is_some_and(|role| role == TEAM_LEAD);
        Ok(leads && task.is_opened_for_review())
    }

    /// Refused where `verdict` says that it is a review apart from any work, and the conversation that this member's chat runs
    /// was not begun for that review alone.
    fn may_review(
        &self,
        task: &str,
        path: &str,
        verdict: &Verdict,
    ) -> Result<(), NotHanded> {
        if verdict.act != Some(VerdictAct::Review) {
            return Ok(());
        }
        let task = self.store.shared(task);
        let task = task.map_err(|error| NotHanded::unread(path, error))?;
        let subject = verdict.subject.of(&task).first();
        match subject.change() {
            Some(change) => self.is_apart(&task, path, (&change, &verdict.role)),
            None => Err(NotHanded::NotApart(subject.to_string())),
        }
    }

    /// Refused where the conversation that this member's chat runs was not begun for the review of `change` in `role` alone.
    fn is_apart(
        &self,
        task: &Task,
        path: &str,
        (change, role): (&impl NamesChange, &RoleKey),
    ) -> Result<(), NotHanded> {
        let staff = self.store.roster();
        let staff = staff.map_err(|error| NotHanded::unread(path, error))?;
        let own = self.asking.member.as_str();
        match staff.reviews_apart((own, self.conversation), task, (change, role.as_str()))
        {
            true => Ok(()),
            false => Err(NotHanded::NotApart(change.to_string())),
        }
    }

    /// Refused where `allows` refuses this member the record of a change of `task`.
    fn may_change(
        &self,
        task: &str,
        path: &str,
        allows: impl FnOnce(&Opener<'_>) -> Result<(), Refusal>,
    ) -> Result<(), NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let task = self.store.shared(task).map_err(|error| unread(&error))?;
        let tasks = self.store.tasks().map_err(|error| unread(&error))?;
        let opener = Opener {
            tasks: &tasks,
            task: &task,
            member: task.member_id(self.asking.member.as_str()),
            left: &|session| self.directory.left(session),
        };
        allows(&opener).map_err(|why| NotHanded::Change {
            why: why.to_string(),
        })
    }

    /// Refused where the row `named` of `task` is not this member's, and it leads nobody.
    fn may_end(&self, task: &str, path: &str, named: &str) -> Result<(), NotHanded> {
        if self.has(TEAM_LEAD) || self.has(MANAGER) {
            return Ok(());
        }
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let row = Row::id_of(named);
        let task = self.store.shared(task).map_err(|error| unread(&error))?;
        let own = self.asking.member.as_str();
        let plan = self.store.plan(&task.id).map_err(|error| unread(&error))?;
        let names = [Some(&self.name()), task.names.get(own)];
        let owns = |row: &Row| names.iter().flatten().any(|name| row.owned_by(name));
        match plan.rows().iter().any(|one| one.id() == row && owns(one)) {
            true => Ok(()),
            false => Err(self.theirs(&task, format!("row {row}"))),
        }
    }

    /// Refused where another than this member took the row `named` of `task` last, or nobody did: a lead too says how far
    /// only its own is.
    fn may_sum_up_row(
        &self,
        task: &str,
        path: &str,
        named: &str,
    ) -> Result<(), NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let id = Row::id_of(named);
        let task = self.store.shared(task).map_err(|error| unread(&error))?;
        let staff = self.store.roster().map_err(|error| unread(&error))?;
        let plan = self.store.plan(&task.id).map_err(|error| unread(&error))?;
        let own = task.name_of(task.member_id(self.asking.member.as_str()), &staff);
        let takes = |row: &Row| row.id() == id && task.is_taken_by(row, own);
        match plan.rows().iter().any(takes) {
            true => Ok(()),
            false => Err(self.theirs(&task, format!("row {id}"))),
        }
    }

    /// The same, but for who has the conversation of the row for its summary: it says how far that is, and nothing else of it.
    fn may_sum_up_lent(
        &self,
        task: &str,
        path: &str,
        named: &str,
    ) -> Result<(), NotHanded> {
        let staff = self.store.roster();
        let staff = staff.map_err(|error| NotHanded::unread(path, &error))?;
        match staff.has_lent(self.asking.member.as_str(), task, Row::id_of(named)) {
            true => Ok(()),
            false => self.may_sum_up_row(task, path, named),
        }
    }

    /// Refused where this member may not say how far `action` is, or another task holds what is said of it.
    fn may_sum_up(&self, task: &str, path: &str, action: &str) -> Result<(), NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let action: Action = action.parse().map_err(|error| unread(&error))?;
        let of = action.task(self.store).map_err(|error| unread(&error))?;
        if let Some(of) = of.filter(|of| of.id == task) {
            let roster = self.store.roster().map_err(|error| unread(&error))?;
            let by = (self.asking.member.as_str(), self.conversation);
            let lets = Endings::of(self.store).lets_sum_up((&roster, by), &of, &action);
            if lets.map_err(|error| unread(&error))? {
                return Ok(());
            }
        }
        let task = self.store.shared(task).map_err(|error| unread(&error))?;
        Err(self.theirs(&task, action.to_string()))
    }

    /// Refused where `holds` tells of another conversation than the one that hands it in; of the work on a row that another
    /// member took last, or nobody did: whoever goes on with the row gets the conversation that knows it; or of a review, a draft
    /// or a research that is new to the conversation and that the daemon did not give this member.
    fn may_know(&self, path: &str, holds: &roster::Holds) -> Result<(), NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let staff = self.store.roster().map_err(|error| unread(&error))?;
        self.runs_conversation(path, &holds.conversation, &staff)?;
        let member = self.asking.member.as_str();
        let known = staff.known_to(member, &holds.conversation);
        for action in &holds.actions {
            let is_daemons = matches!(action.act, Act::Research(_))
                || SeatOf::act(&action.act).is_some();
            if is_daemons && !known.contains(action) && !self.has_seat(path, action)? {
                return self.holds(Hands::Daemon, path, "holds");
            }
            let Act::Work(row) = &action.act else {
                continue;
            };
            let task = self.store.shared(row.task.as_str());
            let task = task.map_err(|error| unread(&error))?;
            let own = task.member_id(self.asking.member.as_str());
            if task.last_taker(&row.row) != Some(own) {
                return Err(self.theirs(&task, format!("row {}", row.row)));
            }
        }
        Ok(())
    }

    /// Whether this member has the seat that `action` is done from.
    fn has_seat(&self, path: &str, action: &Action) -> Result<bool, NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let staff = self.store.roster().map_err(|error| unread(&error))?;
        let shown = Endings::of(self.store).shown(action);
        let shown = shown.map_err(|error| unread(&error))?;
        let have = Assignments::seats(self.store, (&staff, &BTreeSet::new()));
        let have = have.map_err(|error| unread(&error))?;
        let member = self.asking.member.as_str();
        let mut own = have.iter().filter(|one| one.session == member);
        Ok(own.any(|one| one.action == shown))
    }

    /// Refused where a line is dated after now: the newest line says who has an action, so one dated ahead would keep that from
    /// everybody.
    fn not_ahead(&self, path: &str, at: At) -> Result<(), NotHanded> {
        match Timestamp::from(at) > self.store.now() {
            true => Err(NotHanded::Ahead {
                path: path.to_owned(),
                at,
            }),
            false => Ok(()),
        }
    }

    /// Refused as [`Giver::may_end`] tells, but for the end of a row that this member built beside its own.
    fn may_finish(
        &self,
        task: &str,
        path: &str,
        end: &Finished,
    ) -> Result<(), NotHanded> {
        let ends = self.may_end(task, path, &end.row);
        match (&ends, &end.beside) {
            (Err(NotHanded::Theirs { .. }), Some(of))
                if self.built_beside(task, path, (end, of))? =>
            {
                Ok(())
            }
            _ => ends,
        }
    }

    /// Whether this member built the row `of`, for which the row that `end` ends in `task` waits, and `end` names the merged
    /// requests of that one.
    fn built_beside(
        &self,
        task: &str,
        path: &str,
        (end, of): (&Finished, &str),
    ) -> Result<bool, NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let of: Subtask = of.parse().map_err(|error| unread(&error))?;
        let task: TaskId = task.parse().map_err(|error| unread(&error))?;
        let named = Row::id_of(&end.row);
        let row_of = |task: &TaskId, id: &str| -> Result<Option<Row>, NotHanded> {
            let plan = self.store.plan(task.as_str());
            let plan = plan.map_err(|error| unread(&error))?;
            Ok(plan.every().iter().find(|row| row.id() == id).cloned())
        };
        let (Some(own), Some(row)) = (row_of(&of.task, &of.row)?, row_of(&task, named)?)
        else {
            return Ok(false);
        };
        let built = self.store.shared(of.task.as_str());
        let built = built.map_err(|error| unread(&error))?;
        let names = [
            Some(self.name()),
            built.names.get(self.asking.member.as_str()).cloned(),
        ];
        let took = built.take_of(&own);
        let is_builder = took
            .is_some_and(|take| names.iter().flatten().any(|name| *name == take.name));
        let merged = Company::merged_of(&built, &own).is_ok_and(|requests| {
            let requests = requests.iter().map(ToString::to_string);
            requests.collect::<BTreeSet<_>>() == end.results.iter().cloned().collect()
        });
        let waits = Company::not_beside(&row, &task, &of).is_none();
        Ok(is_builder && merged && waits && end.dropped.is_none())
    }

    /// Refused where `handed` says anything else of the row `named` of `task` than the whole word of `co look fails`, in its
    /// order: which merged requests it is about, that this member says it, that it does not work, and that its builder lets
    /// it go. Or where that command would refuse it.
    fn may_fail(
        &self,
        handed: &Handed,
        (task, path): (&str, &str),
        named: &str,
    ) -> Result<(), NotHanded> {
        let unread = |error: &dyn fmt::Display| NotHanded::unread(path, error);
        let task = self.store.shared(task).map_err(|error| unread(&error))?;
        let plan = self.store.plan(&task.id).map_err(|error| unread(&error))?;
        let named = Row::id_of(named);
        let row = plan.rows().into_iter().find(|one| one.id() == named);
        let row = row.ok_or_else(|| self.theirs(&task, format!("row {named}")))?;
        let own = Company::failed_with(&task, &row);
        let own = own.map_err(|why| NotHanded::Fails(why.to_string()))?;
        let about = |look: &LookOpened| -> BTreeSet<ChangeName> {
            let names = look.requests.of(&*task);
            names.map(|name| name.first().into_owned()).collect()
        };
        let of_row = |body: &Body| {
            let row = match body {
                Body::LookOpened(look) => &look.row,
                Body::LookTaken(look) => &look.row,
                Body::LookGiven(look) => &look.row,
                Body::LookWaits(look) => &look.row,
                Body::LookLater(look) => &look.row,
                Body::LookEnded(look) => &look.row,
                Body::Left(left) => &left.row,
                _ => return false,
            };
            Row::id_of(row) == named
        };
        let beside = handed.lines().filter(|(at, _)| *at == path);
        let said: Vec<Body> = beside
            .filter_map(|(_, line)| Event::from_json(line).ok().flatten())
            .map(|event| event.body)
            .filter(of_row)
            .collect();
        match said.as_slice() {
            [
                Body::LookOpened(opened),
                Body::LookTaken(taken),
                Body::LookEnded(ended),
                freed @ ..,
            ] if about(opened) == about(&own)
                && ended.found.fails()
                && matches!(freed, [] | [Body::Left(_)]) =>
            {
                self.is(path, &taken.name)
            }
            _ => Err(NotHanded::Fails(format!(
                "the lines say something else of row {named} of {} than `co look fails` does.",
                task.id
            ))),
        }
    }

    /// Refused where this member leads nobody and is none of those whom the tag called for what the change holds, or the
    /// request is its own.
    fn may_untag(
        &self,
        task: &str,
        path: &str,
        untagged: &PrUntagged,
    ) -> Result<(), NotHanded> {
        if self.has(TEAM_LEAD) || self.has(MANAGER) {
            return Ok(());
        }
        let task = self.store.shared(task);
        let task = task.map_err(|error| NotHanded::unread(path, error))?;
        let PrUntagged {
            url, importance, ..
        } = untagged;
        let change = url.of(&task).first();
        let own = task.member_id(self.asking.member.as_str());
        let called = task
            .called_by_content(change.as_ref(), importance)
            .into_iter()
            .flatten();
        let holds = called.flatten().any(|role| self.stands_as(role));
        match holds && task.self_reviewer(change.as_ref()) != Some(own) {
            true => Ok(()),
            false => Err(self.theirs(&task, format!("the tag {importance} of {change}"))),
        }
    }

    /// Refused where no pull request shows the change: the daemon merges that one, and nobody else says so.
    fn may_settle(
        &self,
        task: &str,
        path: &str,
        settled: &PrSettled,
        kind: &str,
    ) -> Result<(), NotHanded> {
        let task = self.store.shared(task);
        let task = task.map_err(|error| NotHanded::unread(path, error))?;
        match settled.url.of(&task).link() {
            Some(_) => Ok(()),
            None => self.holds(Hands::Daemon, path, kind),
        }
    }

    /// Refused where the blocker `id` of `task` is addressed to a role that this member does not have.
    fn may_resolve(&self, task: &str, path: &str, id: &str) -> Result<(), NotHanded> {
        let task = self.store.shared(task);
        let task = task.map_err(|error| NotHanded::unread(path, error))?;
        let to = task.blockers.get(id).map(|blocker| &blocker.body.to);
        match to.is_some_and(|to| self.stands_as(to) || self.has(MANAGER)) {
            true => Ok(()),
            false => Err(self.theirs(&task, format!("blocker {id}"))),
        }
    }

    fn theirs(&self, task: &Task, what: String) -> NotHanded {
        NotHanded::Theirs {
            what,
            task: task.id.clone(),
            member: self.name(),
        }
    }

    /// A line of a task's steps. A row under a new name takes over the marks that others set, each as it stands.
    fn may_step(&self, handed: &Handed, path: &str, line: &str) -> Result<(), NotHanded> {
        let unread = |error: serde_json::Error| NotHanded::unread(path, error);
        let row: StepRow = serde_json::from_str(line).map_err(unread)?;
        if !row.is_known() {
            return Err(NotHanded::unknown(path));
        }
        let Err(another) = self.is(path, row.session()) else {
            return Ok(());
        };
        let mut from = BTreeSet::new();
        for (_, line) in handed.lines().filter(|(at, _)| *at == path) {
            let beside: StepRow = serde_json::from_str(line).map_err(unread)?;
            from.extend(beside.was().iter().cloned());
        }
        for was in from {
            let standing = StepRow::all(self.store, was.task.as_str())
                .map_err(|error| NotHanded::unread(path, error))?;
            if standing.iter().any(|mark| row.repeats(mark, &was)) {
                return Ok(());
            }
        }
        Err(another)
    }

    /// A line of a pull request's questions and answers. The first one brings along those of `answers.jsonl`, whoever
    /// wrote them.
    fn may_answer(&self, task: &str, path: &str, line: &str) -> Result<(), NotHanded> {
        let row: AnswerRow = NotHanded::reads(path, line)?;
        if !row.is_known() {
            return Err(NotHanded::unknown(path));
        }
        if let Err(another) = self.is(path, row.session()) {
            let stands = row.is_shared(self.store, task);
            return match stands.map_err(|error| NotHanded::unread(path, error))? {
                true => Ok(()),
                false => Err(another),
            };
        }
        if let Some(review) = row.reviews_apart() {
            let task = self.store.shared(task);
            let task = task.map_err(|error| NotHanded::unread(path, error))?;
            self.is_apart(&task, path, review)?;
        }
        match row.role() {
            // A manager reviews by a subagent it ran.
            Some(role) if !self.stands_as(role.as_str()) && !self.has(MANAGER) => {
                Err(self.poses(role.as_str()))
            }
            _ => Ok(()),
        }
    }

    /// A line of the log of `folder`, outside every task. It reads as a line of that log: one that does not would keep
    /// everybody from reading the others.
    fn may_said(&self, folder: &str, path: &str, line: &str) -> Result<(), NotHanded> {
        match folder {
            roster::Change::FOLDER => {
                match NotHanded::reads::<roster::Change>(path, line)? {
                    roster::Change::Other => return Err(NotHanded::unknown(path)),
                    // Whose stop is over goes by it.
                    roster::Change::Laid(_) => {
                        return self.holds(Hands::Daemon, path, "laid");
                    }
                    // Whoever has it may speak of what others were given.
                    roster::Change::Lent(_) => {
                        return self.holds(Hands::Daemon, path, "lent");
                    }
                    // It gives the mail of a research.
                    roster::Change::Answers(_) => {
                        return self.holds(Hands::Daemon, path, "answers");
                    }
                    // It gives the mail of a review.
                    roster::Change::Assigned(_) => {
                        return self.holds(Hands::Daemon, path, "assigned");
                    }
                    roster::Change::Released(_) => {
                        return self.holds(Hands::Daemon, path, "released");
                    }
                    // The daemon alone says what it began: a member would write its own proof.
                    roster::Change::Holds(holds) if holds.begun => {
                        return self.holds(Hands::Daemon, path, "holds");
                    }
                    // What a chat was given says who may speak of it.
                    roster::Change::Holds(holds) => {
                        let mut roles = holds.actions.iter().map(|one| one.role.as_str());
                        if let Some(role) = roles.find(|role| !self.stands_as(role)) {
                            return Err(self.poses(role));
                        }
                        self.not_ahead(path, holds.at)?;
                        self.may_know(path, &holds)?;
                    }
                    // It gives all that the conversation knows to the chat, since that date.
                    roster::Change::Began(began) => {
                        self.not_ahead(path, began.at)?;
                        // A `/clear` changes only the record of the process, which counts by the word of this line.
                        let staff = self.store.roster();
                        let staff =
                            staff.map_err(|error| NotHanded::unread(path, error))?;
                        let after = staff.after(began.clone());
                        self.runs_conversation(path, &began.conversation, &after)?;
                    }
                    _ => {}
                }
            }
            order::Change::FOLDER => drop(NotHanded::reads::<order::Change>(path, line)?),
            notes::Line::FOLDER => drop(NotHanded::reads::<notes::Line>(path, line)?),
            gripes::Line::FOLDER => drop(NotHanded::reads::<gripes::Line>(path, line)?),
            reminders::Line::FOLDER => {
                drop(NotHanded::reads::<reminders::Line>(path, line)?);
            }
            decisions::Line::FOLDER => {
                drop(NotHanded::reads::<decisions::Line>(path, line)?);
            }
            _ => return self.holds(Hands::Daemon, path, ""),
        }
        let said: Said = NotHanded::reads(path, line)?;
        let kind = said.kind.unwrap_or_default();
        let is_givers = match (folder, kind.as_str()) {
            ("staff", kind) => matches!(kind, "began" | "holds"),
            // The conversation that the owner typed the message in.
            ("decisions", "message") => false,
            _ => true,
        };
        if is_givers {
            said.session.iter().try_for_each(|by| self.is(path, by))?;
        }
        if let Some(by) = &said.by {
            self.is(path, by)?;
        }
        self.holds(Hands::of_log(folder, &kind), path, &kind)
    }

    /// Refused where the processes of the member that hands it in do not run `conversation`, by `roster`: the mail and the
    /// actions of whoever runs it would go with it.
    fn runs_conversation(
        &self,
        path: &str,
        conversation: &str,
        roster: &Roster,
    ) -> Result<(), NotHanded> {
        match self.conversation.conversation(roster) {
            Some(own) if own == conversation => Ok(()),
            _ => Err(NotHanded::Conversation {
                path: path.to_owned(),
                conversation: conversation.to_owned(),
                member: self.name(),
            }),
        }
    }

    fn poses(&self, role: &str) -> NotHanded {
        NotHanded::Role {
            role: role.to_owned(),
            member: self.name(),
        }
    }

    /// Refused where `by` names somebody else: another member by its name or its session, the owner or the watcher, or a
    /// role that this member does not hold. A program's name is nobody's.
    fn is(&self, path: &str, by: &str) -> Result<(), NotHanded> {
        let Asking {
            name,
            member,
            session,
        } = self.asking;
        if by == member.as_str() || by == session.as_str() || *by == name.to_string() {
            return Ok(());
        }
        let others = RoleNames::is_kept(by)
            || self.directory.names.contains_key(by)
            || self.directory.names.values().any(|named| named == by)
            || self.directory.aliases.contains_key(by)
            || Session::is_id(by)
            || self.directory.roles.contains_key(by) && !self.has(by);
        match others {
            true => Err(self.another(path, by)),
            false => Ok(()),
        }
    }

    fn another(&self, path: &str, by: &str) -> NotHanded {
        NotHanded::Another {
            path: path.to_owned(),
            by: by.to_owned(),
            member: self.name(),
        }
    }

    /// Whether the company has no task and nobody who manages it: its first task is anybody's to open.
    fn begins_company(&self) -> bool {
        let managed = self.directory.roles.get(MANAGER);
        managed.is_none_or(BTreeSet::is_empty)
            && self
                .store
                .folders()
                .is_ok_and(|names| !names.iter().any(|name| Task::is_id(name)))
    }

    /// Whether the member holds `role` or one that reviews and works in its position.
    fn stands_as(&self, role: &str) -> bool {
        self.directory
            .held_by(self.asking.member.as_str())
            .any(|held| held == role || CompanyRoles::position_of(held) == role)
    }

    fn has(&self, role: &str) -> bool {
        self.directory
            .held_by(self.asking.member.as_str())
            .any(|held| held == role)
    }

    fn name(&self) -> String {
        self.asking.name.to_string()
    }

    fn holds(&self, hands: Hands, path: &str, kind: &str) -> Result<(), NotHanded> {
        let may = match hands {
            Hands::Any => true,
            Hands::Leads => {
                self.has(TEAM_LEAD) || self.has(MANAGER) || self.begins_company()
            }
            Hands::Manager => self.has(MANAGER) || self.begins_company(),
            Hands::Keepers => [MANAGER, TEAM_LEAD, SECURITY_AUDITOR]
                .iter()
                .any(|role| self.has(role)),
            Hands::Daemon => false,
        };
        match may {
            true => Ok(()),
            false => Err(NotHanded::Kind {
                path: path.to_owned(),
                kind: kind.to_owned(),
                member: self.name(),
            }),
        }
    }
}
