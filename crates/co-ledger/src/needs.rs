//! What waits on the owner, as `co needs` prints it for the company board's "Needs you" pane: PRs a person can merge
//! now, the company's at their merge turn and any other GitHub reports approved, each with what still blocks the
//! button; issues with the blocking label; the owner's reminders; questions and blockers addressed to the owner; PRs that
//! request the owner's review; our PRs that wait on our answer to a comment or have had no activity for a week, each
//! with the task that owns it, or wait with the approvals in on their team lead's merge. GitHub is searched on
//! the board's accounts.

mod item;
mod store;

pub use item::{Asked, Blocked, Item, Owner, Priority, Title};
pub use store::{Approved, Project, Question};

use co_core::company::{APP_LOGIN, BLOCKING_LABEL, BOARD_FIXTURES, OWNER_LOGIN, Setting};
use co_core::{At, PrState, PullRequestRef, Refusal, SubjectError, pattern};
use co_github::{GitHub, GitHubError, SearchKind};
use co_store::roster::{Roster, RosterError};
use co_store::store::{Store, StoreError};
use co_store::task::{NoCarry, Said, Task, Tasks, Who};
use indexmap::IndexMap;
use jiff::{SignedDuration, Timestamp};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::panic;
use std::sync::LazyLock;
use std::thread::{self, ScopedJoinHandle};
use thiserror::Error;

use crate::log::{LogError, Version};
use crate::reminders::{Reminder, Reminders};

/// An answer recorded on a question, below the template's empty answer line: `- **Answer (<owner>, 2026-11-26):** …`.
pub(crate) static ANSWERED: LazyLock<Regex> = pattern!(r"(?m)^- \*\*Answer(?: \([^)\n]*\))?(?:\*\*:|:\*\*)[ \t]*\S");

/// The search for open PRs that request the owner's review, in person or through a team.
pub static REVIEW_REQUESTED: LazyLock<String> = LazyLock::new(|| format!("--review-requested={OWNER_LOGIN}"));
/// The search for open PRs GitHub reports approved.
const APPROVED: &str = "--review=approved";
/// Whom the company's PRs open from: one search each.
static OURS: [&Setting; 2] = [&OWNER_LOGIN, &APP_LOGIN];
/// A PR with its approvals in waits on its team lead this long after its last verdict or message.
const LEAD: SignedDuration = SignedDuration::from_mins(30);
/// Our PR with no activity for this long is stale.
const STALE: SignedDuration = SignedDuration::from_hours(7 * 24);
/// A PR requesting the owner's review that was opened this long ago folds into one line: no review of it is planned.
/// `gh search` gives no request time, so the PR's age stands for it.
const OLD: SignedDuration = SignedDuration::from_hours(90 * 24);
/// Every command that needs a message reads all of them; archiving the read and answered ones is due over this.
const MESSAGES_MB: f64 = 40.0;

/// Why the board could not be read.
#[derive(Debug, Error)]
pub enum NeedsError {
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The staff roster does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The reminders log does not read.
    #[error(transparent)]
    Log(#[from] LogError),
    /// A search result or task names a PR by no PR link.
    #[error(transparent)]
    Subject(#[from] SubjectError),
}

impl From<NeedsError> for Refusal {
    fn from(error: NeedsError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// What `co needs` reads: the company's store, GitHub and the accounts it searches.
pub struct Reads<'r> {
    /// The company's store.
    pub store: &'r Store,
    /// GitHub, asked from several threads at once.
    pub github: &'r (dyn GitHub + Sync),
    /// The accounts searched.
    pub accounts: &'r [&'r str],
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
    /// The size of the message logs.
    pub message_bytes: u64,
}

/// PRs in the board's order, each with its item.
type Prs = Vec<(PullRequestRef, Item)>;

/// The board's GitHub searches. None needs another's answer, so all five run at once: each is one `gh search` of
/// about 1.5 s.
struct Searches {
    /// The company's open PRs, one list for each search of [`OURS`], in its order.
    ours: [Prs; OURS.len()],
    /// Open PRs GitHub reports approved.
    approved: Prs,
    /// Open PRs that request the owner's review.
    review: Prs,
    /// Open issues with the settings' blocking label.
    blocking: Vec<Item>,
}

impl Searches {
    /// Every search of `reads`, each on a thread of its own; the first error in field order, once all have ended.
    fn of(reads: &Reads<'_>) -> Result<Searches, NeedsError> {
        let found = |kind: SearchKind, flag: &str| -> Result<Vec<Item>, NeedsError> {
            let hits = reads.github.search(kind, reads.accounts, &[flag])?;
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
            let ours = OURS.map(|login| scope.spawn(move || prs(&format!("--author={login}"))));
            let approved = scope.spawn(|| prs(APPROVED));
            let review = scope.spawn(|| prs(&REVIEW_REQUESTED));
            let blocking = found(SearchKind::Issues, &blocking);
            let [first, second] = ours.map(Joined::joined);
            Ok(Searches {
                ours: [first?, second?],
                approved: approved.joined()?,
                review: review.joined()?,
                blocking: blocking?,
            })
        })
    }
}

/// A scoped thread's answer, its panic going on in the thread that joins it.
trait Joined<T> {
    /// The thread's answer once it ended.
    fn joined(self) -> T;
}

impl<T> Joined<T> for ScopedJoinHandle<'_, T> {
    fn joined(self) -> T {
        self.join().unwrap_or_else(|panicked| panic::resume_unwind(panicked))
    }
}

impl Needs {
    /// It with the task and number alone of each question and blocker of a task `shows` refuses.
    pub fn shown(mut self, shows: impl Fn(&str) -> bool) -> Needs {
        let told = |question: Question| match shows(&question.task) {
            true => question,
            false => question.untold(),
        };
        self.questions = self.questions.into_iter().map(told).collect();
        self
    }

    /// What waits on the owner at `now`. `owner_merges` judges whether the owner, rather than the company, merges a PR at
    /// its merge turn, by the checks its approves say.
    pub fn of(
        reads: &Reads<'_>,
        now: At,
        owner_merges: impl Fn(&PullRequestRef, &Said) -> Result<bool, GitHubError>,
    ) -> Result<Needs, NeedsError> {
        let searches = Searches::of(reads)?;
        let age = |at: &At| Timestamp::from(now).duration_since(Timestamp::from(*at));
        let fixture = |pr: &PullRequestRef| BOARD_FIXTURES.contains(&pr.repo.as_str());

        // The company's PRs open from the App or the owner's account, so these two searches hold every open one: a
        // merge turn whose PR is not among them is merged or closed, whatever the store says. Each PR is kept where it
        // was first found, with the latest hit for it.
        let mut ours: IndexMap<PullRequestRef, Item> = IndexMap::new();
        ours.extend(searches.ours.into_iter().flatten().filter(|(pr, _)| !fixture(pr)));
        let every = reads.store.tasks()?.tasks;
        let tasks: Vec<&Task> = every.iter().filter(|task| task.open()).collect();
        // Each PR a task links, with the link as the task spells it.
        let links: Vec<(PullRequestRef, &str, &Task)> = every
            .iter()
            .flat_map(|task| {
                let links = task.prs.keys();
                links.filter_map(move |url| Some((url.parse().ok()?, url.as_str(), task)))
            })
            .collect();
        // A done task still names the PRs it reviewed while they stay open; an open task linking the same PR wins.
        let mut by_open: Vec<&(PullRequestRef, &str, &Task)> = links.iter().collect();
        by_open.sort_by_key(|(_, _, task)| task.open());
        let linked: BTreeMap<&PullRequestRef, &Task> = by_open.into_iter().map(|(pr, _, task)| (pr, *task)).collect();
        let with_task = |pr: &PullRequestRef, mut item: Item| -> Item {
            if let Some(task) = linked.get(pr) {
                item.owner = Some(Owner {
                    task: task.id.clone(),
                    title: task.title.clone(),
                });
            }
            item
        };

        let mut said = BTreeMap::new();
        let at_merge: Prs = links
            .iter()
            .filter(|(_, _, task)| task.open())
            .filter_map(|(pr, url, task)| Some((pr, url, task, ours.get(pr)?)))
            .filter(|(_, _, _, item)| !item.parked())
            .filter(|(pr, url, task, _)| {
                let (mut none, merge) = (NoCarry, Who::Merge);
                let mut turns = task.turns(&mut none);
                let Ok(turn) = turns.turn(url);
                let Some(turn) = turn.filter(|turn| turn.who == merge) else {
                    return false;
                };
                let Ok(checks) = turns.said(url, turn.sha.as_deref());
                said.insert((*pr).clone(), Some(checks).filter(|_| false).unwrap_or_default());
                true
            })
            .map(|(pr, _, _, item)| (pr.clone(), with_task(pr, item.clone())))
            .collect();
        // Any other PR GitHub reports approved waits on a person: the company merges only its open tasks' PRs, and
        // those wait on a person only at the gate's merge turn, so an approved PR an open task links shows only through
        // `gated`.
        let in_tasks: BTreeSet<&PullRequestRef> = links
            .iter()
            .filter(|(_, _, task)| task.open())
            .map(|(pr, _, _)| pr)
            .collect();
        let approved: Prs = searches
            .approved
            .into_iter()
            .filter(|(pr, item)| !item.draft && !item.parked() && !in_tasks.contains(pr) && !fixture(pr))
            .map(|(pr, item)| {
                let item = with_task(&pr, item);
                (pr, item)
            })
            .collect();
        let asked: Vec<PullRequestRef> = at_merge.iter().chain(&approved).map(|(pr, _)| pr.clone()).collect();
        let kept = || ours.iter().filter(|(_, item)| !item.draft && !item.parked());
        let kept_refs: Vec<PullRequestRef> = kept().map(|(pr, _)| pr.clone()).collect();
        // Each PR's merge state and its activity need no answer of the other's: both at once.
        let (states, activity) = thread::scope(|scope| {
            let activity = scope.spawn(|| reads.github.activity(&kept_refs));
            (reads.github.merge_states(&asked), activity.joined())
        });
        let (states, activity) = (states?, activity?);
        let stacked = |pr: &PullRequestRef| states.get(pr).and_then(|state| state.stacked_on.as_ref());

        let mut gated = Vec::new();
        for one in at_merge.iter().filter(|(pr, _)| stacked(pr).is_none()) {
            if owner_merges(&one.0, &said.remove(&one.0).unwrap_or_default())? {
                gated.push(one);
            }
        }
        let mut merge: Prs = gated
            .into_iter()
            .chain(&approved)
            .map(|(pr, item)| {
                let blocked = Blocked::of(states.get(pr));
                (
                    pr.clone(),
                    Item {
                        blocked,
                        ..item.clone()
                    },
                )
            })
            .collect();
        merge.sort_by_key(|(_, item)| item.rank());
        // A PR stacked on one that waits on the owner follows it, since it merges only once its base did: the stack in
        // one read.
        for (pr, item) in &at_merge {
            let Some(base) = stacked(pr) else {
                continue;
            };
            let Some(mut at) = merge.iter().position(|(waiting, _)| waiting == base) else {
                continue;
            };
            while merge
                .get(at + 1)
                .is_some_and(|(_, next)| matches!(next.blocked, Some(Blocked::After(_))))
            {
                at += 1;
            }
            let follows = Item {
                blocked: Some(Blocked::After(base.clone())),
                ..item.clone()
            };
            merge.insert(at + 1, (pr.clone(), follows));
        }
        let waiting: BTreeSet<&PullRequestRef> = merge.iter().map(|(pr, _)| pr).collect();

        let roster = Roster::of(reads.store)?;
        // A PR of an account the board does not search is asked for by its link.
        let parked = |pr: &PullRequestRef| ours.get(pr).is_some_and(Item::parked);
        let mut unmerged: Vec<Approved> = Approved::listed(&tasks, &roster)?
            .into_iter()
            .filter(|done| !waiting.contains(&done.pr) && !parked(&done.pr) && age(&done.since) >= LEAD)
            .collect();
        let listed: Vec<PullRequestRef> = unmerged.iter().map(|done| done.pr.clone()).collect();
        let open = reads.github.pr_states(&listed)?;
        unmerged.retain(|done| open.get(&done.pr) == Some(&PrState::Open));

        let mut answer: Prs = kept()
            .filter_map(|(pr, item)| {
                let note = activity.get(pr)?.unanswered()?;
                let asking = Item {
                    asked: Some(Asked::from(note)),
                    ..with_task(pr, item.clone())
                };
                Some((pr.clone(), asking))
            })
            .collect();
        answer.sort_by_key(|(_, item)| (item.rank().0, item.asked.as_ref().map(|asked| asked.at)));
        let answering: BTreeSet<&PullRequestRef> = answer.iter().map(|(pr, _)| pr).collect();
        let review: Vec<Item> = searches
            .review
            .into_iter()
            .filter(|(pr, item)| !waiting.contains(pr) && !item.parked())
            .map(|(pr, item)| with_task(&pr, item))
            .collect();
        let (review, old_review): (Vec<Item>, Vec<Item>) =
            review.into_iter().partition(|item| age(&item.created) < OLD);
        let mut stale: Vec<Item> = ours
            .iter()
            .filter(|(pr, item)| {
                !waiting.contains(pr) && !answering.contains(pr) && !item.parked() && age(&item.updated) >= STALE
            })
            .map(|(pr, item)| with_task(pr, item.clone()))
            .collect();
        stale.sort_by_key(|item| (item.rank().0, item.updated));
        Ok(Needs {
            at: now,
            merge: items(merge),
            blocking: searches.blocking,
            reminders: Reminders::of(reads.store)?.by_due().into_iter().cloned().collect(),
            questions: Question::open(reads.store, &tasks)?,
            review,
            old_review,
            stale,
            answer: items(answer),
            approved: unmerged,
            message_bytes: reads.store.message_bytes(),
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
            (self.reminders.len(), plural(self.reminders.len(), "reminder")),
            (self.questions.len(), plural(self.questions.len(), "question")),
            (self.review.len(), "to review".to_owned()),
            (self.answer.len(), "to answer".to_owned()),
            (self.approved.len(), "approved".to_owned()),
            (self.stale.len(), "stale".to_owned()),
        ];
        let summary: Vec<String> = counts.iter().map(|(n, what)| format!("{n} {what}")).collect();
        let mut lines = vec![format!("Needs you: {}", summary.join(" · "))];
        let owner = |item: &Item, none: &str| item.owner.as_ref().map_or(none.to_owned(), |owner| owner.task.clone());
        let sections: [(&str, Vec<String>); 9] = [
            (
                "Merge",
                self.merge
                    .iter()
                    .map(|i| line(&[&i.url, &owner(i, &i.author), &i.blocker(), &i.title.to_string()]))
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
                        let (by, url) = i.asked.as_ref().map_or((String::new(), ""), |a| (a.by.clone(), &a.url));
                        line(&[&i.url, &owner(i, "no owner"), &by, url])
                    })
                    .collect(),
            ),
            (
                "Approved, ours: the lead's merge",
                self.approved
                    .iter()
                    .map(|a| line(&[&a.pr.to_string(), &a.task, &a.leads.join(", "), &a.waited(self.at)]))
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
    let kept: Vec<&str> = fields.iter().copied().filter(|field| !field.is_empty()).collect();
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
    questions: Vec<store::QuestionRow<'n>>,
    review: Vec<item::Row<'n>>,
    old_review: Vec<item::Row<'n>>,
    stale: Vec<item::Row<'n>>,
    answer: Vec<item::Row<'n>>,
    approved: Vec<store::ApprovedRow<'n>>,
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
            questions: needs.questions.iter().map(Into::into).collect(),
            review: rows(&needs.review),
            old_review: rows(&needs.old_review),
            stale: rows(&needs.stale),
            answer: rows(&needs.answer),
            approved: needs.approved.iter().map(Into::into).collect(),
            message_bytes: needs.message_bytes,
        }
    }
}
