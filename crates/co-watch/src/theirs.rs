//! The requests that people of the repositories open: each that is ready makes a review task by itself, and a team lead lets in
//! those that were there before.

use std::{
    cmp::Reverse,
    collections::HashSet,
    fmt::{
        self,
        Write as _,
    },
    slice,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Live,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    TaskId,
    Theirs,
};
use co_github::{
    Answers,
    GitHub,
    Head,
    SearchHit,
    SearchKind,
};
use co_messages::{
    members::KeptStaff,
    messages::room::Room,
};
use co_store::{
    index::Index,
    settings::Settings,
    task::Task,
};

/// Why a request makes no task by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// An open task links it.
    Linked(TaskId),
    /// A task that is closed holds a verdict on its last commit.
    ReadBefore(TaskId),
    /// Its review was called off: this task of it, the last one, was stopped.
    CalledOff(TaskId),
    /// Its author has yet to mark it ready, it is over, or a bot or a person outside the repository opened it.
    NotTheirs,
    /// The company pushed its branch.
    Ours,
    /// Somebody holds it.
    Held,
    /// It was ready before the reviews began, at this moment.
    Before(At),
}

impl Unread {
    /// Whether a team lead may let it in all the same.
    fn may_begin(&self) -> bool {
        matches!(
            self,
            Unread::Before(_) | Unread::ReadBefore(_) | Unread::CalledOff(_)
        )
    }
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unread::Linked(task) => write!(f, "{task} reviews it"),
            Unread::ReadBefore(task) => write!(f, "{task}, which is closed, reviewed it"),
            Unread::CalledOff(task) => write!(f, "its review was called off with {task}"),
            Unread::NotTheirs => f.write_str(
                "it is a draft or over, or no person of its repository opened it: a stranger's waits for the owner's yes",
            ),
            Unread::Ours => f.write_str("the company pushed its branch"),
            Unread::Held => f.write_str("somebody holds it"),
            Unread::Before(since) => write!(f, "it was ready since {since}, before these reviews began"),
        }
    }
}

/// What closed tasks hold of a request.
struct Before {
    /// The last one that `co` opened for its review, where that was stopped.
    called_off: Option<TaskId>,
    /// The one with a verdict on the request's last commit.
    read_by: Option<TaskId>,
    /// Whether one was over with it as a coworker's that merged or closed: its author opened it again.
    came_back: bool,
}

impl Before {
    fn of(index: &Index, pr: &PullRequestRef, head: &Sha) -> Before {
        let closed = || {
            let closed = index.tasks().filter(|task| !task.open());
            closed.filter(|task| task.prs.contains_key(pr))
        };
        let judged = |task: &&Task| {
            task.verdicts().any(|verdict| {
                verdict.body.sha.as_ref() == Some(head)
                    && verdict.body.subject.of(*task).link() == Some(pr)
            })
        };
        let read_by = closed().find(judged);
        let reviews = closed().filter(|task| task.is_opened_for_review());
        let last = reviews.max_by_key(|task| task.steps.last().map(|step| step.at));
        let called_off = last.filter(|task| task.stopped().is_some());
        Before {
            called_off: called_off.and_then(|task| task.id.parse().ok()),
            read_by: read_by.and_then(|task| task.id.parse().ok()),
            came_back: closed()
                .any(|task| task.is_coworkers(pr) && task.settled.contains_key(pr)),
        }
    }
}

/// Opens the review task of a request.
pub trait OpensReviews: Send + Sync {
    /// Opens the task of `pr`, which GitHub shows as `head`, as `led`: the task of the reviews, and the session of its lead. Its
    /// id, or none where an open task links the request already.
    fn opens(
        &self,
        pr: &PullRequestRef,
        head: &Head,
        led: (&str, &str),
    ) -> Result<Option<String>, Refusal>;
}

/// Makes the review tasks of the requests that people open.
#[derive(Clone)]
pub struct TheirRequests {
    /// Opens the tasks.
    pub opens: Arc<dyn OpensReviews>,
    /// The tasks and the roster as they are read.
    pub staff: Arc<KeptStaff>,
    /// Who holds a request.
    pub room: Arc<Room>,
    /// The settings: whose requests, and from when on.
    pub settings: Settings,
    /// The standing task of the reviews, whose lead leads each of these.
    pub standing: Live<Option<String>>,
}

impl TheirRequests {
    /// Whose requests make a task; none where nobody's do.
    fn whose(&self) -> Result<Option<Theirs>, Refusal> {
        Ok(self.settings.now().build.theirs()?)
    }

    /// Whether `pr` is in a repository whose requests make a task.
    pub(crate) fn covers(&self, pr: &PullRequestRef) -> bool {
        let whose = self.whose().inspect_err(|error| {
            tracing::warn!(%error, "co_watch::theirs: whose requests make a task is not known");
        });
        whose.is_ok_and(|whose| whose.is_some_and(|whose| whose.covers(&pr.repo)))
    }

    /// Why `pr`, which GitHub shows as `head`, makes no task by itself; none where it does.
    fn unread(
        &self,
        (pr, head): (&PullRequestRef, &Head),
        since: At,
    ) -> Result<Option<Unread>, Refusal> {
        let (ours, before) = self.staff.read(|index, _| {
            (
                Self::ours(index, pr, head),
                Before::of(index, pr, &head.sha),
            )
        })?;
        if ours.is_some() {
            return Ok(ours);
        }
        if !head.is_team_members() {
            return Ok(Some(Unread::NotTheirs));
        }
        if self.room.read(|mailroom| !mailroom.pr_holds(pr).is_empty()) {
            return Ok(Some(Unread::Held));
        }
        if let Some(task) = before.called_off {
            return Ok(Some(Unread::CalledOff(task)));
        }
        if let Some(task) = before.read_by {
            return Ok(Some(Unread::ReadBefore(task)));
        }
        let is_late = head.ready_since >= since || before.came_back;
        Ok((!is_late).then_some(Unread::Before(head.ready_since)))
    }

    /// The open task that links it, or that the company pushed it. The owner's login opens requests of the company too: such a branch
    /// was let go by a line of ours, or is a change of a task.
    fn ours(index: &Index, pr: &PullRequestRef, head: &Head) -> Option<Unread> {
        if let Some(task) = index.open().find(|task| task.prs.contains_key(pr)) {
            return task.id.parse().ok().map(Unread::Linked);
        }
        let is_branch =
            |repo: &Repo, branch: &str| *repo == pr.repo && branch == head.branch;
        let pushed = |body: &Body| match body {
            Body::PushLetGo(gone) => is_branch(&gone.push.repo, &gone.push.branch),
            Body::ChangeOpened(opened) => is_branch(&opened.repo, &opened.branch),
            _ => false,
        };
        let is_ours = head.author.is_owner()
            && index
                .tasks()
                .any(|task| task.events.iter().any(|event| pushed(&event.body)));
        is_ours.then_some(Unread::Ours)
    }

    /// Makes the task of `pr`, which GitHub shows as `head`, where it makes one by itself; whether it has one now.
    pub fn takes(&self, pr: &PullRequestRef, head: &Head) -> Result<bool, Refusal> {
        let Some(whose) = self.whose()?.filter(|whose| whose.covers(&pr.repo)) else {
            return Ok(false);
        };
        if self.unread((pr, head), whose.since)?.is_some() {
            return Ok(false);
        }
        let made = self.makes(pr, head)?;
        tracing::info!(%pr, ?made, "co_watch::theirs: its review is a task");
        Ok(true)
    }

    fn makes(&self, pr: &PullRequestRef, head: &Head) -> Result<Option<String>, Refusal> {
        let none = || Refusal::new("no open task of the reviews has a team lead at work");
        let standing = self.standing.now();
        let standing = standing.as_deref().ok_or_else(none)?;
        let set = self.settings.now();
        let lead = self.staff.read(|index, roster| {
            let task = index.open().find(|task| task.id == *standing)?;
            task.lead(&roster.gone(&set.limits)).map(str::to_owned)
        })?;
        self.opens
            .opens(pr, head, (standing, &lead.ok_or_else(none)?))
    }

    /// The open requests of those repositories that are no draft, the last active first: GitHub gives a hundred of each account.
    fn found(github: &impl GitHub, whose: &Theirs) -> Result<Vec<SearchHit>, Refusal> {
        let mut found = Vec::new();
        for account in &whose.organisations {
            let flags = ["--draft=false", "--sort=updated"];
            found.extend(github.search(SearchKind::Prs, &[account], &flags)?);
        }
        found.sort_by_key(|hit| Reverse(hit.updated_at));
        Ok(found)
    }

    /// Those of them that may have come while no daemon ran.
    pub(crate) fn missed(
        &self,
        github: &impl GitHub,
    ) -> Result<Vec<PullRequestRef>, Refusal> {
        let Some(whose) = self.whose()? else {
            return Ok(Vec::new());
        };
        let found = Self::found(github, &whose)?.into_iter();
        let new = found.filter(|hit| hit.updated_at >= whose.since);
        Ok(new.filter_map(|hit| hit.url.parse().ok()).collect())
    }

    /// Lets `pr` in, which makes no task by itself, for a team lead, and says which task reads it.
    pub fn begins(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<String, Refusal> {
        let whose = self.whose()?.filter(|whose| whose.covers(&pr.repo));
        let whose = whose.ok_or_else(|| {
            Refusal::new(format!(
                "{pr} is in no repository that `[theirs]` of reviews.toml names"
            ))
        })?;
        let mut heads = github.heads(slice::from_ref(pr))?.whole()?;
        let head = heads
            .remove(pr)
            .ok_or_else(|| Refusal::new(format!("GitHub shows no {pr}")))?;
        if let Some(why) = self.unread((pr, &head), whose.since)?
            && !why.may_begin()
        {
            return Err(Refusal::new(format!("no task is made of {pr}: {why}.")));
        }
        Ok(match self.makes(pr, &head)? {
            Some(task) => format!("{task} reviews {pr}: free reviewers are called.\n"),
            None => format!("a task reviews {pr} already.\n"),
        })
    }

    /// The open requests of people that no task reviews, the last active first, each with why.
    pub fn lists(&self, github: &impl GitHub) -> Result<String, Refusal> {
        let Some(whose) = self.whose()? else {
            return Ok("reviews.toml has no `[theirs]`: nobody's request makes a task by itself.\n".to_owned());
        };
        let found = Self::found(github, &whose)?;
        let prs: Vec<PullRequestRef> = found
            .iter()
            .filter_map(|hit| hit.url.parse().ok())
            .collect();
        let (heads, unread) = Answers::of(github.heads(&prs), &prs).apart();
        let active = found.iter().filter_map(|hit| {
            Some((hit.url.parse::<PullRequestRef>().ok()?, hit.updated_at))
        });
        let mut text = String::new();
        let mut seen = HashSet::new();
        for (pr, active) in active {
            let Some(head) = heads.get(&pr).filter(|_| seen.insert(pr.clone())) else {
                continue;
            };
            let why = match self.unread((&pr, head), whose.since)? {
                Some(Unread::Linked(_) | Unread::NotTheirs | Unread::Ours) => continue,
                Some(why) => why.to_string(),
                None => "it makes its task at its next event".to_owned(),
            };
            let _ = writeln!(
                text,
                "- {pr}, by {}, last active {active}: {why}",
                head.author
            );
        }
        if !text.is_empty() {
            text.push_str("`co pr theirs <link>` lets one in.\n");
        } else if unread.is_empty() {
            text.push_str("Each open request of a person there has its task.\n");
        }
        if !unread.is_empty() {
            let _ = writeln!(text, "GitHub did not tell of some: {unread}");
        }
        Ok(text)
    }
}
