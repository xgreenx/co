//! The board's sections the company's store answers: questions and blockers addressed to the owner, and our PRs with
//! their approvals in.

use co_core::company::{BOARD_ACCOUNTS, OWNER_WORD};
use co_core::{At, PullRequestRef, SubjectError, TEAM_LEAD, pattern};
use co_store::roster::Roster;
use co_store::store::Store;
use co_store::task::{NoCarry, Task, TaskFile, Tasks, Who};
use jiff::Timestamp;
use regex::{Captures, Regex};
use serde::Serialize;
use std::fmt;
use std::sync::LazyLock;

use super::{ANSWERED, NeedsError};

/// A question's heading, which starts its section.
static SECTION: LazyLock<Regex> = pattern!(r"(?m)^## ");
/// A question's situation line.
static SITUATION: LazyLock<Regex> = pattern!(r"(?m)^- \*\*Situation\*\*:[ \t]*(\S.*)$");
/// A question's choice line.
static CHOICE: LazyLock<Regex> = pattern!(r"(?m)^- \*\*Choice\*\*:[ \t]*(\S.*)$");
/// A question's example line.
static EXAMPLE: LazyLock<Regex> = pattern!(r"(?m)^- \*\*Example\*\*:[ \t]*(\S.*)$");
/// The template's answer line, still empty.
static UNANSWERED: LazyLock<Regex> = pattern!(r"(?m)^- \*\*Answer\*\*:[ \t]*$");

/// The project a task belongs to: the account of its first repo, where the board searches it; else the company's,
/// for its own repos and a task with none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Project {
    /// The company's own.
    Company,
    /// An account the board searches.
    Account(&'static str),
}

impl Project {
    /// `task`'s project.
    pub fn of(task: &Task) -> Project {
        let owner = task
            .repos
            .first()
            .map(|repo| repo.split('/').next().unwrap_or_default().to_lowercase());
        BOARD_ACCOUNTS
            .iter()
            .copied()
            .find(|account| owner.as_deref() == Some(*account))
            .map_or(Project::Company, Project::Account)
    }
}

impl fmt::Display for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Project::Company => "company",
            Project::Account(account) => account,
        })
    }
}

/// A question in a task's questions.md that states a situation and has no answer yet, or an open blocker addressed to
/// the owner, such as a deliverable the owner is to send: one short line, the situation, choice and example behind it,
/// its task and project, and since when it waits on the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Its task's project.
    pub project: Project,
    /// Its task.
    pub task: String,
    /// Its task's title.
    pub task_title: String,
    /// The question's heading, or the blocker's id and what it needs.
    pub what: String,
    /// The situation it states; empty for a blocker raised before the owner's details.
    pub situation: String,
    /// The choice it offers, or the blocker's options and recommendation.
    pub choice: String,
    /// Its example.
    pub example: String,
    /// Since when it waits on the owner.
    pub since: At,
}

impl Question {
    /// It for a reader its task's texts do not reach: its task and number alone.
    pub(super) fn untold(self) -> Question {
        let number = self.what.split([' ', ':']).next().unwrap_or_default();
        let numbered = number.ends_with(|c: char| c.is_ascii_digit());
        Question {
            what: if numbered { number } else { "a question" }.to_owned(),
            situation: String::new(),
            choice: String::new(),
            example: String::new(),
            ..self
        }
    }

    /// What waits on the owner across the open `tasks`, by project and task.
    pub fn open(store: &Store, tasks: &[&Task]) -> Result<Vec<Question>, NeedsError> {
        let mut questions = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            questions.extend(Question::of(store, task)?);
        }
        questions.sort_by(|a, b| (a.project, &a.task).cmp(&(b.project, &b.task)));
        Ok(questions)
    }

    /// `task`'s open questions to the owner in its questions.md, then its open blockers addressed to the owner.
    fn of(store: &Store, task: &Task) -> Result<Vec<Question>, NeedsError> {
        let project = Project::of(task);
        let text = store.text(&task.id, TaskFile::Questions)?;
        let mut questions = Vec::new();
        for section in SECTION.split(&text).skip(1) {
            let Some(situation) = SITUATION.captures(section) else {
                continue;
            };
            if !UNANSWERED.is_match(section) || ANSWERED.is_match(section) {
                continue;
            }
            let added = store.line_added(&task.id, TaskFile::Questions, &situation[0])?;
            questions.push(Question {
                project,
                task: task.id.clone(),
                task_title: task.title.clone(),
                what: section.lines().next().map_or("", |line| line.trim()).to_owned(),
                situation: situation[1].trim().to_owned(),
                choice: field(CHOICE.captures(section)),
                example: field(EXAMPLE.captures(section)),
                since: At::from(added),
            });
        }
        for (id, blocker) in &task.blockers {
            if task.resolutions.contains_key(id) || blocker.body.to != OWNER_WORD {
                continue;
            }
            let details = blocker.body.details.as_ref();
            let mut choice = blocker.body.options.join(" / ");
            if !blocker.body.recommend.is_empty() {
                choice.push_str(&format!("; recommended: {}", blocker.body.recommend));
            }
            questions.push(Question {
                project,
                task: task.id.clone(),
                task_title: task.title.clone(),
                what: format!("{}: {}", blocker.body.id, blocker.body.what),
                situation: details.map_or_else(String::new, |details| details.why.clone()),
                choice: choice.trim_matches([';', ' ']).to_owned(),
                example: String::new(),
                since: blocker.at,
            });
        }
        Ok(questions)
    }
}

/// The text a line's pattern captured, trimmed; empty when the line is missing.
fn field(found: Option<Captures<'_>>) -> String {
    found.map_or(String::new(), |found| found[1].trim().to_owned())
}

/// An open PR with every required approval in: since when nothing was written on it, and the names of the team leads
/// that take it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approved {
    /// The PR.
    pub pr: PullRequestRef,
    /// The task that links it.
    pub task: String,
    /// The task's title.
    pub task_title: String,
    /// Since when nothing was written on it.
    pub since: At,
    /// The team leads that take it on.
    pub leads: Vec<String>,
}

impl Approved {
    /// Every PR of the open `tasks` with its approvals in, oldest first, from the store alone: one merged or closed on
    /// GitHub stays until the store hears of it.
    pub fn listed(tasks: &[&Task], roster: &Roster) -> Result<Vec<Approved>, SubjectError> {
        let mut listed = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            for url in task.prs.keys() {
                let mut carry = NoCarry;
                let mut turns = task.turns(&mut carry);
                let Ok(turn) = turns.turn(url);
                let Some(turn) = turn.filter(|turn| turn.who == Who::Merge) else {
                    continue;
                };
                let Ok(ballots) = turns.ballots(url, turn.sha.as_deref(), None);
                let leads = ballots
                    .keys()
                    .filter(|(_, role)| *role == TEAM_LEAD)
                    .map(|(member, _)| Approved::name(task, roster, member))
                    .collect();
                listed.push(Approved {
                    pr: url.parse()?,
                    task: task.id.clone(),
                    task_title: task.title.clone(),
                    since: turn.since,
                    leads,
                });
            }
        }
        listed.sort_by_key(|approved| approved.since);
        Ok(listed)
    }

    /// `member`'s name on `task`, else on the staff, else its session.
    fn name(task: &Task, roster: &Roster, member: &str) -> String {
        match task.names.get(member).filter(|name| !name.is_empty()) {
            Some(name) => name.clone(),
            None => roster
                .by_session(member)
                .map_or(member.to_owned(), |staff| staff.name.clone()),
        }
    }

    /// How long it has waited at `now`: "2 h 10 min", "40 min".
    pub fn waited(&self, now: At) -> String {
        let minutes = Timestamp::from(now)
            .duration_since(Timestamp::from(self.since))
            .as_mins();
        let (hours, minutes) = (minutes.div_euclid(60), minutes.rem_euclid(60));
        match hours {
            0 => format!("{minutes} min"),
            _ => format!("{hours} h {minutes} min"),
        }
    }
}

/// A question as the pane reads it.
#[derive(Serialize)]
pub(crate) struct QuestionRow<'q> {
    project: String,
    task: &'q str,
    task_title: &'q str,
    what: &'q str,
    situation: &'q str,
    choice: &'q str,
    example: &'q str,
    since: At,
}

impl<'q> From<&'q Question> for QuestionRow<'q> {
    fn from(question: &'q Question) -> Self {
        QuestionRow {
            project: question.project.to_string(),
            task: &question.task,
            task_title: &question.task_title,
            what: &question.what,
            situation: &question.situation,
            choice: &question.choice,
            example: &question.example,
            since: question.since,
        }
    }
}

/// An approved PR as the pane reads it.
#[derive(Serialize)]
pub(crate) struct ApprovedRow<'a> {
    url: &'a PullRequestRef,
    task: &'a str,
    task_title: &'a str,
    since: At,
    leads: &'a [String],
}

impl<'a> From<&'a Approved> for ApprovedRow<'a> {
    fn from(approved: &'a Approved) -> Self {
        ApprovedRow {
            url: &approved.pr,
            task: &approved.task,
            task_title: &approved.task_title,
            since: approved.since,
            leads: &approved.leads,
        }
    }
}
