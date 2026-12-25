//! `co finish`: a member ends a plan row with what it leaves, or its lead gives the row up.

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use co_core::{At, Body, DecisionId, Finished, MANAGER, PrState, PullRequestRef, Refusal, TEAM_LEAD, TaskId};
use co_github::GitHub;
use co_ledger::decisions::Ledger;
use co_messages::envelope::MessageId;
use co_store::called::called;
use co_store::task::{Task, TaskFile, Tasks};
use co_store::{Plan, Row, Wait, Waits};

use crate::company::{Company, CompanyError, not_one};
use crate::plan::{HandFile, LastPlanned, Planned};

/// What a row leaves, by which its end is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// A pull request, merged.
    Request(PullRequestRef),
    /// A decision of the owner.
    Decision(DecisionId),
    /// A message that answers.
    Message(MessageId),
    /// Another page: a release, a run, a comment.
    Link(String),
    /// A file on this computer.
    File(PathBuf),
}

impl FromStr for Proof {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Proof, Infallible> {
        Ok(if let Ok(request) = text.parse() {
            Proof::Request(request)
        } else if let Ok(decision) = text.parse() {
            Proof::Decision(decision)
        } else if let Ok(message) = text.parse() {
            Proof::Message(message)
        } else if text.starts_with("https://") {
            Proof::Link(text.to_owned())
        } else {
            Proof::File(PathBuf::from(text))
        })
    }
}

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proof::Request(request) => request.fmt(f),
            Proof::Decision(decision) => decision.fmt(f),
            Proof::Message(message) => message.fmt(f),
            Proof::Link(link) => f.write_str(link),
            Proof::File(file) => file.display().fmt(f),
        }
    }
}

/// How a row ends.
#[derive(Clone, Copy, Debug)]
pub enum How<'a> {
    /// Its work is in, and leaves these beside its merged pull requests.
    Done(&'a [Proof]),
    /// Its lead gives it up, for this reason.
    Dropped(&'a str),
}

/// A row that ended.
#[derive(Debug)]
pub struct Closed {
    /// Its task, with the end recorded.
    pub task: Task,
    /// The row as it reads now.
    pub row: Row,
    /// The plan before and after.
    pub planned: Planned,
    /// What it leaves.
    pub results: Vec<String>,
    /// The rows that can start now it is done, each with its task; of a dropped row those that waited for it, and wait on.
    pub others: Vec<(String, Row)>,
    /// The open pull requests its text names and its owner did not link.
    pub named: Vec<PullRequestRef>,
}

/// What `co finish` came to.
#[derive(Debug)]
pub enum Finish {
    /// The row ended.
    Closed(Box<Closed>),
    /// It was over: nothing is written.
    Over {
        /// The row.
        row: Row,
        /// When it ended and by whom, where its task's log says so.
        at: Option<(At, String)>,
    },
}

impl fmt::Display for Finish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Finish::Closed(closed) => closed.fmt(f),
            Finish::Over { row, at } => {
                let state = row.state.as_deref().unwrap_or_default();
                write!(f, "row {} was over already: {state}", row.id())?;
                match at {
                    Some((at, by)) => writeln!(f, ", since {at}, by {by}."),
                    None => f.write_str(".\n"),
                }
            }
        }
    }
}

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (task, row) = (&self.task.id, self.row.id());
        let others: Vec<String> = self
            .others
            .iter()
            .map(|(task, row)| format!("{task} {}", row.id()))
            .collect();
        if self.results.is_empty() {
            writeln!(f, "{task}: row {row} is given up.")?;
            if !others.is_empty() {
                writeln!(
                    f,
                    "These wait for it still, and the lead of each hears so: {}.",
                    others.join(", ")
                )?;
            }
            return Ok(());
        }
        writeln!(f, "{task}: row {row} is done. It leaves {}.", self.results.join(", "))?;
        if !others.is_empty() {
            writeln!(
                f,
                "These can start now, and whose they are hears so: {}.",
                others.join(", ")
            )?;
        }
        for pr in &self.named {
            writeln!(
                f,
                "Its text names {pr}, open and linked by nobody in {task}: link it if it is yours."
            )?;
        }
        Ok(())
    }
}

/// The rows of open tasks that `row` of `task` keeps, or kept, by what `before` and `after` its end is read.
struct Kept<'w> {
    task: &'w str,
    row: &'w Row,
    before: &'w Waits,
    after: &'w Waits,
}

impl Kept<'_> {
    /// Those that waited for it and wait for nothing now.
    fn opened(&self) -> Vec<(String, Row)> {
        self.waited(|task, row| self.after.wait(task, row).is_none())
    }

    /// Those that wait and would not, were it done.
    fn left(&self) -> Vec<(String, Row)> {
        self.waited(|task, row| self.after.wait(task, row).is_some())
    }

    fn waited(&self, now: impl Fn(&str, &Row) -> bool) -> Vec<(String, Row)> {
        let names = |task: &str, row: &Row| {
            let needed = self.before.needed(task, row);
            needed.iter().any(|one| {
                let of = one.need.task.as_ref().map_or(task, TaskId::as_str);
                of == self.task && one.need.row == self.row.id()
            })
        };
        let rows = self
            .before
            .tasks()
            .flat_map(|(task, rows)| rows.iter().map(move |row| (task, row)));
        rows.filter(|(_, row)| row.unfinished())
            .filter(|(task, row)| names(task, row) && matches!(self.before.wait(task, row), Some(Wait::For(_))))
            .filter(|(task, row)| now(task, row))
            .map(|(task, row)| (task.to_owned(), row.clone()))
            .collect()
    }
}

/// The pull requests of a row's owner in its task.
struct Requests<'t> {
    task: &'t Task,
    /// The owner's member id.
    owner: &'t str,
    /// Those it linked, each with when.
    linked: Vec<(&'t PullRequestRef, At)>,
}

impl<'t> Requests<'t> {
    fn of(task: &'t Task, owner: &'t str) -> Requests<'t> {
        let links = task.events.iter().filter_map(|event| match &event.body {
            Body::PrLinked(link) if task.prs.get(&link.url).is_some_and(|by| by == owner) => {
                Some((&link.url, event.at))
            }
            _ => None,
        });
        Requests {
            task,
            owner,
            linked: links.collect(),
        }
    }

    /// Those the store has as open.
    fn open(&self) -> Vec<PullRequestRef> {
        let open = self.task.unsettled_links().filter(|(_, by)| *by == self.owner);
        open.map(|(pr, _)| pr.clone()).collect()
    }

    /// Those merged that it linked since it took `row`, less those an earlier row left.
    fn merged(&self, row: &Row, states: &States) -> Vec<PullRequestRef> {
        let since = self.task.take_of(row).map(|take| take.at);
        let left: BTreeSet<&str> = self
            .task
            .events
            .iter()
            .filter_map(|event| match &event.body {
                Body::Finished(finished) => Some(finished.results.iter().map(String::as_str)),
                _ => None,
            })
            .flatten()
            .collect();
        let mut found: Vec<PullRequestRef> = Vec::new();
        for (pr, at) in &self.linked {
            let own = since.is_none_or(|since| *at >= since) && !left.contains(pr.to_string().as_str());
            if own && states.of(pr) == Some(PrState::Merged) && !found.contains(pr) {
                found.push((*pr).clone());
            }
        }
        found
    }
}

/// How pull requests stand: as any task's log has them settled, else as GitHub said.
struct States {
    settled: Vec<(PullRequestRef, PrState)>,
}

impl States {
    fn read(
        tasks: &impl Tasks,
        github: Option<&impl GitHub>,
        asked: impl IntoIterator<Item = PullRequestRef>,
    ) -> Result<States, CompanyError> {
        let tasks = tasks.tasks()?;
        let mut settled = Vec::new();
        let mut unknown = Vec::new();
        for pr in asked.into_iter().collect::<BTreeSet<_>>() {
            match tasks.iter().find_map(|task| task.settled.get(&pr)) {
                Some(recorded) => settled.push((pr, recorded.body.state)),
                None => unknown.push(pr),
            }
        }
        if let Some(github) = github.filter(|_| !unknown.is_empty()) {
            let read = github.pr_states(&unknown)?;
            settled.extend(unknown.into_iter().filter_map(|pr| {
                let state = *read.get(&pr)?;
                Some((pr, state))
            }));
        }
        Ok(States { settled })
    }

    fn of(&self, pr: &PullRequestRef) -> Option<PrState> {
        self.settled.iter().find(|(one, _)| one == pr).map(|(_, state)| *state)
    }

    fn is_open(&self, pr: &PullRequestRef) -> bool {
        !matches!(self.of(pr), Some(PrState::Merged | PrState::Closed))
    }
}

/// `prs`, one a line.
fn listed(prs: &[PullRequestRef]) -> String {
    prs.iter().map(|pr| format!("\n- {pr}")).collect()
}

impl Company<'_> {
    /// Ends the row of the task's plan that `named` gives by the first words of its label, for a member it names as an
    /// owner, or for the task's team lead or manager, who alone gives one up: its state reads `done` or `dropped`, and
    /// the task records what it leaves, in one write.
    ///
    /// A row is done once each pull request its owner linked in the task is merged or closed, and it leaves something:
    /// a pull request merged since its take, or what [`How::Done`] names. An owner with another row there may have one
    /// open for that, so then a named result is enough. A row that is over is left as it is.
    pub fn finish(
        &mut self,
        task_id: &TaskId,
        named: &str,
        how: How<'_>,
        github: Option<&impl GitHub>,
    ) -> Result<Finish, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        let task = store.load(task_id.as_str())?;
        let row = Company::one_row(
            task_id,
            &Plan::from(store.text(&task.id, TaskFile::Plan)?.as_str()),
            &words,
        )?;
        let linked = task.prs.keys().cloned();
        let given = match how {
            How::Done(proofs) => proofs,
            How::Dropped(_) => &[],
        };
        let given = given.iter().filter_map(|proof| match proof {
            Proof::Request(pr) => Some(pr.clone()),
            _ => None,
        });
        let asked = linked.chain(PullRequestRef::linked(&row.line)).chain(given);
        let states = match row.closed() {
            true => States { settled: Vec::new() },
            false => States::read(&**store, github, asked)?,
        };
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let owner = self.owner_ended(&task, &row, how)?;
            let before = Waits::of(&write.tasks()?.tasks, |id| write.text(id, TaskFile::Plan))?;
            let row = Company::one_row(
                task_id,
                &Plan::from(write.text(&task.id, TaskFile::Plan)?.as_str()),
                &words,
            )?;
            if row.closed() {
                let at = task.events.iter().rev().find_map(|event| match &event.body {
                    Body::Finished(finished) if finished.row == row.id() => {
                        let by = task.member_id(&event.session);
                        Some((event.at, task.names.get(by).map_or(by, String::as_str).to_owned()))
                    }
                    _ => None,
                });
                return Ok(Finish::Over { row, at });
            }
            if row.state.is_none() {
                return Err(Refusal::new(format!(
                    "the table of row {} in {task_id}'s plan.md has no `state` column, so nothing can say it is over: \
                     ask the {:#} to add one with co plan.",
                    row.id(),
                    called(TEAM_LEAD)
                ))
                .into());
            }
            let (state, results, dropped) = match how {
                How::Done(proofs) => (
                    "done",
                    self.results(&task, &row, owner, proofs, &states, &before)?,
                    None,
                ),
                How::Dropped(because) => {
                    if because.trim().is_empty() {
                        return Err(Refusal::new("a row is given up for a reason: --because \"<why>\"").into());
                    }
                    ("dropped", Vec::new(), Some(because.trim().to_owned()))
                }
            };
            for text in results.iter().chain(&dropped) {
                self.clean(text)?;
            }
            let last = LastPlanned::of(store, task_id.as_str())?;
            let file = HandFile::Plan;
            let (held, now) = write.replace(
                task_id.as_str(),
                file.file(),
                |text| match last.refusal(text) {
                    Some(refusal) => Err(CompanyError::from(refusal)),
                    None => Ok(Plan::from(text).with_state(&row, state)),
                },
                file.name(),
            )?;
            let by = task.member_of(&self.session).and_then(|member| task.names.get(member));
            let by = by.map_or(self.session.id.as_str(), String::as_str).to_owned();
            self.end_built(write, task_id, &by, (&held, &now))?;
            let finished = Finished {
                row: row.id().to_owned(),
                results: results.clone(),
                dropped,
            };
            let task = self.append(write, task_id.as_str(), finished.into(), None)?;
            self.print_decisions(write, task_id.as_str())?;
            let after = Waits::of(&write.tasks()?.tasks, |id| write.text(id, TaskFile::Plan))?;
            let kept = Kept {
                task: task_id.as_str(),
                row: &row,
                before: &before,
                after: &after,
            };
            let others = match how {
                How::Done(_) => kept.opened(),
                How::Dropped(_) => kept.left(),
            };
            let own: BTreeSet<&PullRequestRef> = task.prs.keys().collect();
            let mut named: Vec<PullRequestRef> = Vec::new();
            for pr in PullRequestRef::linked(&row.line) {
                if states.of(&pr) == Some(PrState::Open) && !own.contains(&pr) && !named.contains(&pr) {
                    named.push(pr);
                }
            }
            Ok(Finish::Closed(Box::new(Closed {
                planned: Planned {
                    file,
                    before: held,
                    after: now,
                },
                task,
                row,
                results,
                others,
                named,
            })))
        })
    }

    /// The one row of `plan` that `words` name.
    fn one_row(task_id: &TaskId, plan: &Plan, words: &[&str]) -> Result<Row, Refusal> {
        <[Row; 1]>::try_from(plan.named(words))
            .map(|[row]| row)
            .map_err(|found| not_one(task_id, words, &found))
    }

    /// The member who owns `row` of `task`, none where its owner cell names no member of the task; refused where this
    /// session may not end the row so.
    fn owner_ended<'t>(&self, task: &'t Task, row: &Row, how: How<'_>) -> Result<Option<&'t str>, CompanyError> {
        if !task.open() {
            return Err(Refusal::new(format!("{} is closed; its rows stay as they are.", task.id)).into());
        }
        let staff = self.staff()?;
        let member = self.member_of(task, &staff);
        let name = member.and_then(|member| task.names.get(member)).map(String::as_str);
        let owns = name.is_some_and(|name| row.owned_by(name));
        let leads = matches!(self.role(task, &staff), Some(TEAM_LEAD | MANAGER));
        match how {
            How::Done(_) if owns => Ok(member),
            _ if leads => {
                let names = task.names.iter().filter(|(_, name)| row.owned_by(name));
                let first = row.first_owner(names.map(|(_, name)| name.as_str()));
                let owner = first.and_then(|first| task.names.iter().find(|(_, name)| *name == first));
                Ok(owner.map(|(member, _)| member.as_str()))
            }
            How::Done(_) => Err(Refusal::new(format!(
                "row {} of {} is ended by its owner or the {}: its owner cell reads '{}'.",
                row.id(),
                task.id,
                called(TEAM_LEAD),
                row.owner
            ))
            .into()),
            How::Dropped(_) => Err(Refusal::new(format!(
                "only the {} or the {} of {} gives a row up; tell them why it should be.",
                called(TEAM_LEAD),
                called(MANAGER),
                task.id
            ))
            .into()),
        }
    }

    /// What `row` of `task` leaves, `owner` its owner's member id, refused while something of it is missing.
    fn results(
        &self,
        task: &Task,
        row: &Row,
        owner: Option<&str>,
        proofs: &[Proof],
        states: &States,
        plans: &Waits,
    ) -> Result<Vec<String>, CompanyError> {
        for proof in proofs {
            self.holds(proof, states)?;
        }
        let requests = Requests::of(task, owner.unwrap_or_default());
        let in_state = PullRequestRef::linked(row.state.as_deref().unwrap_or_default());
        let mut open: Vec<PullRequestRef> = in_state.filter(|pr| states.is_open(pr)).collect();
        let owner_name = owner.and_then(|owner| task.names.get(owner));
        let another = plans.rows(&task.id).iter().any(|other| {
            other.unfinished() && other.line != row.line && owner_name.is_some_and(|name| other.owned_by(name))
        });
        let theirs: Vec<PullRequestRef> = requests.open().into_iter().filter(|pr| states.is_open(pr)).collect();
        if !another || proofs.is_empty() {
            open.extend(theirs.into_iter().filter(|pr| !open.contains(pr)).collect::<Vec<_>>());
        }
        if !open.is_empty() {
            let or = match another {
                true => {
                    "\nOne that belongs to another row of yours there may stay: then name what this one leaves with \
                     --result."
                }
                false => "",
            };
            return Err(Refusal::new(format!(
                "row {} of {} has open pull requests. Each is merged or closed first:{}{or}",
                row.id(),
                task.id,
                listed(&open)
            ))
            .into());
        }
        let mut results: Vec<String> = proofs.iter().map(ToString::to_string).collect();
        if proofs.is_empty() {
            results = requests.merged(row, states).iter().map(ToString::to_string).collect();
        }
        if results.is_empty() {
            return Err(Refusal::new(format!(
                "nothing shows what row {} of {} leaves: no pull request of its owner merged there since it was taken. \
                 Name it: --result <link, file, M-id or P-id>.",
                row.id(),
                task.id
            ))
            .into());
        }
        Ok(results)
    }

    /// Refuses a proof that shows no end: a pull request not merged, a file that is not there or a decision nobody took.
    fn holds(&self, proof: &Proof, states: &States) -> Result<(), CompanyError> {
        let refused = match proof {
            Proof::Request(pr) => match states.of(pr) {
                Some(PrState::Merged) => return Ok(()),
                Some(PrState::Closed) => format!("{pr} was closed without a merge: name what came in its place."),
                Some(PrState::Open) => format!("{pr} is not merged."),
                None => format!("GitHub does not say how {pr} stands, so it shows nothing yet."),
            },
            Proof::File(file) if !file.is_file() => format!("no file stands at {}.", file.display()),
            Proof::Decision(id) => {
                let ledger = Ledger::of(self.store.as_ref())?;
                if ledger.stands(*id) || !ledger.replacing(*id).is_empty() {
                    return Ok(());
                }
                format!("no decision {id} is recorded.")
            }
            Proof::File(_) | Proof::Message(_) | Proof::Link(_) => return Ok(()),
        };
        Err(Refusal::new(refused).into())
    }
}
