//! What waits on the owner, as `co needs` prints it for the company board's "Needs you" pane: PRs a person can merge
//! now, the company's at their merge turn and any other GitHub reports approved, each with what still blocks the
//! button; issues with the blocking label; the owner's reminders; what cost the members time and stands open for a week;
//! questions and blockers addressed to the owner; PRs that request the owner's review; our PRs that wait on our answer to
//! a comment or have had no activity for a week, each with the task that owns it, or wait with the approvals in on their
//! team lead's merge. GitHub is searched on
//! the board's accounts.

mod company;
mod item;
mod store;

pub use item::{
    Asked,
    Item,
    Owner,
    Priority,
    Title,
};
pub use store::{
    Approved,
    Project,
    Question,
};

use co_core::{
    At,
    PrState,
    PullRequestRef,
    Refuses,
    ScopedAnswer,
    SubjectError,
    company::{
        APP_LOGIN,
        BLOCKING_LABEL,
        LOGINS,
        OWNER_LOGIN,
    },
    pattern,
};
use co_github::{
    Activity,
    Answers,
    Beside as _,
    GitHub,
    GitHubError,
    Login,
    MergeState,
    SearchKind,
};
use co_store::{
    roster::RosterError,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Said,
        Tasks,
        TellsTurns,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    sync::LazyLock,
    thread,
};
use thiserror::Error;

use self::company::Company;
use crate::{
    gripes::{
        Gripe,
        GripeId,
        Gripes,
        Minutes,
    },
    log::{
        LogError,
        Version,
    },
    reminders::{
        Reminder,
        Reminders,
    },
};

/// An answer recorded on a question, below the template's empty answer line: `- **Answer (<owner>, 2026-11-26):** …`.
pub(crate) static ANSWERED: LazyLock<Regex> =
    pattern!(r"(?m)^- \*\*Answer(?: \([^)\n]*\))?(?:\*\*:|:\*\*)[ \t]*\S");

/// The search for open PRs that request the owner's review, in person or through a team; none where the company names no
/// login of theirs.
pub static REVIEW_REQUESTED: LazyLock<Option<String>> = LazyLock::new(|| {
    OWNER_LOGIN
        .get()
        .map(|owner| format!("--review-requested={owner}"))
});
/// The search for open PRs GitHub reports approved.
const APPROVED: &str = "--review=approved";
/// Whom the company's PRs open from, as a search names each: one search for one.
static OURS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let accounts = OWNER_LOGIN.get().into_iter().chain(APP_LOGIN.get());
    let accounts = accounts.chain(LOGINS.iter().copied());
    accounts
        .map(|login| Login::from(login).searched())
        .collect()
});
/// How long a gripe may stand open before the owner hears of it.
const GRIPES_REST: SignedDuration = SignedDuration::from_hours(7 * 24);
/// Every command that needs a message reads all of them; archiving the read and answered ones is due over this.
const MESSAGES_MB: f64 = 40.0;

/// Why the board could not be read.
#[derive(Debug, Error)]
pub enum NeedsError {
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// Nobody asked GitHub yet.
    #[error("GitHub has not told yet what is open: ask again in a minute")]
    Untold,
    /// GitHub was last read whole at this time, too long ago to pass for the present.
    #[error(
        "GitHub was last read whole at {0}, too long ago: ask again in a minute; the daemon's log says why a read failed"
    )]
    Behind(At),
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The staff roster does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The reminders log does not read.
    #[error(transparent)]
    Log(#[from] LogError),
    /// A search result names a PR by no PR link.
    #[error(transparent)]
    Subject(#[from] SubjectError),
}

impl Refuses for NeedsError {}

/// What `co needs` reads: the company's store, GitHub and the accounts it searches.
pub struct Reads<'r> {
    /// The company's store.
    pub store: &'r ReadStore,
    /// What GitHub says, asked from several threads at once.
    pub github: &'r (dyn Tells + Sync),
    /// Which verdicts of earlier commits count, as GitHub last told.
    pub carried: &'r dyn TellsTurns,
}

/// Tells what GitHub says of the open PRs and issues that can wait on the owner.
pub trait Tells {
    /// The board's searches.
    fn searches(&self) -> Result<Searches, NeedsError>;

    /// The merge state of each of `prs`.
    fn merge_states(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<MergeState>, GitHubError>;

    /// The comments and reviews on each of `prs`.
    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>, GitHubError>;

    /// Whether each of `prs` is open, merged or closed.
    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>, GitHubError>;

    /// Whether the owner, rather than the company, merges `pr` at its merge turn, by the checks its approves say.
    fn owner_merges(&self, pr: &PullRequestRef, said: &Said)
    -> Result<bool, GitHubError>;
}

/// What waits on the owner at one moment, section by section.
#[derive(Clone, Debug, PartialEq)]
pub struct Needs {
    /// When it was read.
    pub at: At,
    /// PRs a person merges now: ours at the merge turn where the owner merges, any other approved one, and the PRs
    /// stacked on them right after each.
    pub merge: Vec<Item>,
    /// Issues with the settings' blocking label.
    pub blocking: Vec<Item>,
    /// His reminders, by due date.
    pub reminders: Vec<Reminder>,
    /// What cost the members time and stands open for a week, the dearest first.
    pub gripes: Vec<Gripe>,
    /// Questions and blockers addressed to the owner, by project and task.
    pub questions: Vec<Question>,
    /// PRs that request the owner's review, opened in the last 90 days.
    pub review: Vec<Item>,
    /// PRs that request the owner's review, opened earlier.
    pub old_review: Vec<Item>,
    /// Our PRs with no activity for a week.
    pub stale: Vec<Item>,
    /// Our PRs waiting on our answer to a comment.
    pub answer: Vec<Item>,
    /// Our PRs with their approvals in, waiting on their team lead.
    pub approved: Vec<Approved>,
    /// PRs that were not read, as those of an account whose limit of GitHub is used up: a section may lack one of them,
    /// or what blocks it.
    pub unread: BTreeSet<PullRequestRef>,
    /// The size of the message logs.
    pub message_bytes: u64,
}

/// PRs in the board's order, each with its item.
type Prs = Vec<(PullRequestRef, Item)>;

/// The board's GitHub searches. None needs another's answer, so all five run at once: each is one `gh search` of
/// about 1.5 s.
#[derive(Clone, Debug, Default)]
pub struct Searches {
    /// The company's open PRs, one list for each search of [`OURS`], in its order.
    ours: Vec<Prs>,
    /// Open PRs GitHub reports approved.
    approved: Prs,
    /// Open PRs that request the owner's review.
    review: Prs,
    /// Open issues with the settings' blocking label.
    blocking: Vec<Item>,
}

impl Searches {
    /// Every search of `accounts` on `github`, each on a thread of its own; without accounts those by the owner's login
    /// alone. The first error in field order, once all have ended.
    pub fn of(
        github: &(dyn GitHub + Sync),
        accounts: &[&str],
    ) -> Result<Searches, NeedsError> {
        let found = |kind: SearchKind, flag: &str| -> Result<Vec<Item>, NeedsError> {
            let hits = github.search(kind, accounts, &[flag])?;
            let mut items: Vec<Item> = hits.into_iter().map(Item::from).collect();
            items.sort_by_key(Item::rank);
            Ok(items)
        };
        let found = &found;
        let prs = |flag: &str| -> Result<Prs, NeedsError> {
            let items = found(SearchKind::Prs, flag)?.into_iter();
            items
                .map(|item| Ok((item.url.parse::<PullRequestRef>()?, item)))
                .collect()
        };
        let prs = &prs;
        let blocking = format!("--label={BLOCKING_LABEL}");
        thread::scope(|scope| {
            let ours: Vec<_> = OURS
                .iter()
                .map(|login| scope.beside(move || prs(&format!("--author={login}"))))
                .collect();
            // A search without an account would be one of all of GitHub: only those by the owner's login run then.
            let owned = !accounts.is_empty();
            let approved = owned.then(|| scope.beside(|| prs(APPROVED)));
            let review = REVIEW_REQUESTED
                .as_deref()
                .map(|search| scope.beside(move || prs(search)));
            let blocking = match owned {
                true => found(SearchKind::Issues, &blocking),
                false => Ok(Vec::new()),
            };
            // Each is waited for before the first error leaves.
            let ours: Vec<_> = ours.into_iter().map(ScopedAnswer::joined).collect();
            Ok(Searches {
                ours: ours.into_iter().collect::<Result<_, _>>()?,
                approved: approved
                    .map(ScopedAnswer::joined)
                    .transpose()?
                    .unwrap_or_default(),
                review: review
                    .map(ScopedAnswer::joined)
                    .transpose()?
                    .unwrap_or_default(),
                blocking: blocking?,
            })
        })
    }
}

impl Needs {
    /// It with the task and number alone of each question and blocker of a task `shows` refuses, and without a gripe that
    /// was named in one.
    pub fn shown(mut self, shows: impl Fn(&str) -> bool) -> Needs {
        self.gripes.retain(|gripe| gripe.shows(&shows));
        let told = |question: Question| match shows(&question.task) {
            true => question,
            false => question.untold(),
        };
        self.questions = self.questions.into_iter().map(told).collect();
        self
    }

    /// What waits on the owner at `now`.
    pub fn of(reads: &Reads<'_>, now: At) -> Result<Needs, NeedsError> {
        let searches = reads.github.searches()?;
        let every = reads.store.tasks()?;
        let company = Company::of(now, searches.ours.into_iter().flatten(), &every);
        let at_merge = company.at_merge(reads.carried);
        let approved = company.approved(searches.approved);
        let asked: Vec<PullRequestRef> = at_merge
            .prs
            .iter()
            .chain(&approved)
            .map(|(pr, _)| pr.clone())
            .collect();
        let ready: Vec<PullRequestRef> =
            company.ready().map(|(pr, _)| pr.clone()).collect();
        // Each PR's merge state and its activity need no answer of the other's: both at once.
        let (states, activity) = thread::scope(|scope| {
            let activity = scope.beside(|| reads.github.activity(&ready));
            (reads.github.merge_states(&asked), activity.joined())
        });
        let (states, unsettled) = Answers::past_limit(states, &asked)?.apart();
        let (activity, unheard) = Answers::past_limit(activity, &ready)?.apart();
        let mut unread: BTreeSet<PullRequestRef> =
            unsettled.prs().chain(unheard.prs()).cloned().collect();
        let merge = at_merge.merge(
            &approved,
            &states,
            |pr, said| reads.github.owner_merges(pr, said),
            &mut unread,
        )?;
        let waiting: BTreeSet<&PullRequestRef> = merge.iter().map(|(pr, _)| pr).collect();
        let approved = company.unmerged(reads, &waiting, &mut unread)?;
        let answer = company.answer(&activity);
        let (review, old_review) = company.review(searches.review, &waiting);
        let shown = merge.iter().chain(&answer).map(|(pr, _)| pr).collect();
        let stale = company.stale(&shown);
        Ok(Needs {
            at: now,
            merge: items(merge),
            blocking: searches.blocking,
            reminders: Reminders::of(reads.store)?
                .by_due()
                .into_iter()
                .cloned()
                .collect(),
            gripes: {
                let gripes = Gripes::of(reads.store)?;
                let old = |gripe: &&&Gripe| {
                    Timestamp::from(now).duration_since(gripe.opened.into())
                        >= GRIPES_REST
                };
                gripes
                    .open(reads.store)?
                    .iter()
                    .filter(old)
                    .map(|gripe| (*gripe).clone())
                    .collect()
            },
            questions: Question::open(reads.store, &company.tasks())?,
            review,
            old_review,
            stale,
            answer: items(answer),
            approved,
            unread,
            message_bytes: reads.store.message_bytes()?,
        })
    }

    /// The board as the pane reads it: every section, field by field.
    pub fn board(&self) -> impl Serialize + '_ {
        Board::from(self)
    }

    /// The board as lines for a chat: a summary, then each section that has anything, then the message logs' size.
    pub fn text(&self) -> String {
        let counts = [
            (self.merge.len(), "to merge".to_owned()),
            (self.blocking.len(), "blocking".to_owned()),
            (
                self.reminders.len(),
                plural(self.reminders.len(), "reminder"),
            ),
            (self.gripes.len(), plural(self.gripes.len(), "gripe")),
            (
                self.questions.len(),
                plural(self.questions.len(), "question"),
            ),
            (self.review.len(), "to review".to_owned()),
            (self.answer.len(), "to answer".to_owned()),
            (self.approved.len(), "approved".to_owned()),
            (self.stale.len(), "stale".to_owned()),
        ];
        let summary: Vec<String> = counts
            .iter()
            .map(|(n, what)| format!("{n} {what}"))
            .collect();
        let mut lines = vec![format!("Needs you: {}", summary.join(" · "))];
        let owner = |item: &Item, none: &str| {
            item.owner
                .as_ref()
                .map_or(none.to_owned(), |owner| owner.task.clone())
        };
        let sections: [(&str, Vec<String>); 11] = [
            (
                "Merge",
                self.merge
                    .iter()
                    .map(|i| {
                        line(&[
                            &i.url,
                            &owner(i, &i.author),
                            &i.blocker(),
                            &i.title.to_string(),
                        ])
                    })
                    .collect(),
            ),
            (
                "Blocking",
                self.blocking
                    .iter()
                    .map(|i| line(&[&i.url, &i.label(), &i.title.to_string()]))
                    .collect(),
            ),
            (
                "Reminders",
                self.reminders
                    .iter()
                    .map(|r| line(&[&r.id.to_string(), &r.due.to_string(), &r.text]))
                    .collect(),
            ),
            (
                "Open for a week, of what costs the members time",
                self.gripes
                    .iter()
                    .map(|gripe| {
                        let lost =
                            Some(gripe.minutes()).filter(|lost| *lost > Minutes(0));
                        line(&[
                            &gripe.id.to_string(),
                            &format!("named {}", gripe.named.len()),
                            &lost.map_or(String::new(), |lost| format!("{lost} lost")),
                            gripe.text(),
                        ])
                    })
                    .collect(),
            ),
            (
                "Questions",
                self.questions
                    .iter()
                    .map(|q| {
                        line(&[
                            &q.project.to_string(),
                            &q.task,
                            &q.what,
                            &Timestamp::from(q.since).strftime("%Y-%m-%d").to_string(),
                        ])
                    })
                    .collect(),
            ),
            (
                "Review",
                self.review
                    .iter()
                    .map(|i| line(&[&i.url, &i.label(), &i.title.to_string()]))
                    .collect(),
            ),
            (
                "Review, PRs older than 90 days",
                self.old_review
                    .iter()
                    .map(|i| line(&[&i.url, &i.title.to_string()]))
                    .collect(),
            ),
            (
                "Answer, ours",
                self.answer
                    .iter()
                    .map(|i| {
                        let (by, url) = i
                            .asked
                            .as_ref()
                            .map_or((String::new(), ""), |a| (a.by.clone(), &a.url));
                        line(&[&i.url, &owner(i, "no owner"), &by, url])
                    })
                    .collect(),
            ),
            (
                "Approved, ours: the lead's merge",
                self.approved
                    .iter()
                    .map(|a| {
                        line(&[
                            &a.pr.to_string(),
                            &a.task,
                            &a.leads.join(", "),
                            &a.waited(self.at).to_string(),
                        ])
                    })
                    .collect(),
            ),
            (
                "Stale, ours",
                self.stale
                    .iter()
                    .map(|i| {
                        line(&[
                            &i.url,
                            &owner(i, "no owner"),
                            if i.draft { "draft" } else { "" },
                            &i.title.to_string(),
                        ])
                    })
                    .collect(),
            ),
            (
                "Not read, so a section may lack them",
                self.unread
                    .iter()
                    .map(|pr| line(&[&pr.to_string()]))
                    .collect(),
            ),
        ];
        for (title, rows) in sections {
            if !rows.is_empty() {
                lines.push(title.to_owned());
                lines.extend(rows);
            }
        }
        let size = self.message_bytes as f64 / 1e6;
        let over = if size > MESSAGES_MB {
            format!(", over {MESSAGES_MB}: archive the read and answered ones")
        } else {
            String::new()
        };
        lines.push(format!("Messages: {size:.1} MB{over}"));
        lines.join("\n") + "\n"
    }
}

/// The items of `prs`, in their order.
fn items(prs: Prs) -> Vec<Item> {
    prs.into_iter().map(|(_, item)| item).collect()
}

/// A section's line: its fields that hold anything, two spaces apart, indented by two.
fn line(fields: &[&str]) -> String {
    let kept: Vec<&str> = fields
        .iter()
        .copied()
        .filter(|field| !field.is_empty())
        .collect();
    format!("  {}", kept.join("  "))
}

/// `word`, plural unless `n` is one.
fn plural(n: usize, word: &str) -> String {
    match n {
        1 => word.to_owned(),
        _ => format!("{word}s"),
    }
}

/// The board as `json.dumps(dataclasses.asdict(needs))` wrote it, field by field.
#[derive(Serialize)]
struct Board<'n> {
    v: Version,
    at: At,
    merge: Vec<item::Row<'n>>,
    blocking: Vec<item::Row<'n>>,
    reminders: &'n [Reminder],
    gripes: Vec<GripeRow<'n>>,
    questions: Vec<store::QuestionRow<'n>>,
    review: Vec<item::Row<'n>>,
    old_review: Vec<item::Row<'n>>,
    stale: Vec<item::Row<'n>>,
    answer: Vec<item::Row<'n>>,
    approved: Vec<store::ApprovedRow<'n>>,
    unread: Vec<String>,
    message_bytes: u64,
}

impl<'n> From<&'n Needs> for Board<'n> {
    fn from(needs: &'n Needs) -> Self {
        let rows = |items: &'n [Item]| items.iter().map(item::Row::from).collect();
        Board {
            v: Version,
            at: needs.at,
            merge: rows(&needs.merge),
            blocking: rows(&needs.blocking),
            reminders: &needs.reminders,
            gripes: needs.gripes.iter().map(GripeRow::from).collect(),
            questions: needs.questions.iter().map(Into::into).collect(),
            review: rows(&needs.review),
            old_review: rows(&needs.old_review),
            stale: rows(&needs.stale),
            answer: rows(&needs.answer),
            approved: needs.approved.iter().map(Into::into).collect(),
            unread: needs.unread.iter().map(ToString::to_string).collect(),
            message_bytes: needs.message_bytes,
        }
    }
}

/// A gripe as the pane reads it.
#[derive(Serialize)]
struct GripeRow<'n> {
    id: GripeId,
    text: &'n str,
    named: usize,
    members: BTreeSet<&'n str>,
    minutes: Minutes,
    since: At,
}

impl<'n> From<&'n Gripe> for GripeRow<'n> {
    fn from(gripe: &'n Gripe) -> Self {
        GripeRow {
            id: gripe.id,
            text: gripe.text(),
            named: gripe.named.len(),
            members: gripe.members(),
            minutes: gripe.minutes(),
            since: gripe.opened,
        }
    }
}
