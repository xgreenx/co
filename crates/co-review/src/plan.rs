//! A task's hand files, which its own manager or team lead writes whole: the plan, the discovery and the threat model;
//! and the intake, which takes the owner's words and only its manager writes.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use co_core::{
    CompanyRoles, DecisionId, MANAGER, PassedOver, PrState, PullRequestRef, Refusal, RoleNames, StaffLimits, TEAM_LEAD,
    TaskId, Work,
};
use co_github::GitHub;
use co_store::called::called;
use co_store::roster::{Member, Roster, Session};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks};
use co_store::{Plan, Row};
use jiff::civil::Date;
use similar::{ChangeTag, TextDiff};

use crate::company::{Company, CompanyError};
use crate::take::{Taker, Takes};

/// The rows a `plan.md` write added or changed that name one member of its task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// The member's id on the task.
    pub member: String,
    /// The rows, as written.
    pub rows: Vec<String>,
    /// Whether one is new to it, so it hears its brief rather than the rows alone.
    pub new: bool,
}

/// A row a `plan.md` write turned `free (<role>)`: the decisions the owner took lately
/// that it cites, and the members `co take` gives it, or why it gives it to nobody.
#[derive(Clone, Debug)]
pub struct Freed {
    /// The row.
    pub row: Row,
    /// The role it is free for.
    pub free_for: String,
    /// The decisions of the recent ones that the row cites.
    pub asks: Vec<DecisionId>,
    /// The members a take gives it, or why a take refuses it to anyone.
    pub takers: Result<Vec<Member>, Refusal>,
    /// The members of its role whose limits keep them from it.
    pub passed_over: Vec<PassedOver>,
}

/// What a member hears once rows it owned are closed as done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// The member's session.
    pub member: String,
    /// The rows, by their ids.
    pub rows: Vec<String>,
    /// The open rows of the plan it can take, by their ids.
    pub free: Vec<String>,
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (rows, are) = match self.rows.as_slice() {
            [row] => (row.clone(), "row"),
            rows => (rows.join(", "), "rows"),
        };
        write!(
            f,
            "{are} {rows} done. Did you learn what the next one needs? `co memory propose`; nothing is a good answer. \
             Clean up: remove its worktrees, `cargo clean` each clone and each `--target-dir`."
        )?;
        match self.free.is_empty() {
            true => Ok(()),
            false => write!(f, " Free for you: {}.", self.free.join(", ")),
        }
    }
}

impl Changed {
    /// `rows`, each on a line of its own.
    fn listed(rows: &[String]) -> String {
        rows.iter().map(|row| format!("{row}\n")).collect()
    }
}

impl Freed {
    /// Whether `co take` gives `member` the free `row` of `task`.
    pub(crate) fn to(member: &Member, row: &Row, task: &Task, limits: &StaffLimits) -> bool {
        let session = Session {
            id: member.session.clone(),
            claude: None,
        };
        let taker = Taker {
            member,
            session: &session,
            limits,
        };
        task.take_refusal(&taker, row).is_none()
    }

    /// Whether `line` cites the decision `id`: its id with no digit after it, as `P-\d{4,}` finds an id in a row.
    fn cites(line: &str, id: DecisionId) -> bool {
        let id = id.to_string();
        line.match_indices(&id)
            .any(|(at, _)| !line[at + id.len()..].starts_with(|c: char| c.is_ascii_digit()))
    }
}

/// How many moved lines a refusal shows before it counts the rest.
const SHOWN: usize = 6;

/// A task file `co plan` writes whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandFile {
    /// `plan.md`: the rows, their owners and states.
    Plan,
    /// `discovery.md`.
    Discovery,
    /// `threat-model.md`.
    ThreatModel,
    /// `intake.md`: the owner's words, which only the manager writes.
    Intake,
}

impl HandFile {
    /// Every hand file, in the order a refusal names them.
    pub const ALL: [HandFile; 4] = [
        HandFile::Plan,
        HandFile::Discovery,
        HandFile::ThreatModel,
        HandFile::Intake,
    ];

    /// The file it is in the task's folder.
    pub fn file(self) -> TaskFile {
        match self {
            HandFile::Plan => TaskFile::Plan,
            HandFile::Discovery => TaskFile::Discovery,
            HandFile::ThreatModel => TaskFile::ThreatModel,
            HandFile::Intake => TaskFile::Intake,
        }
    }

    /// Its name in the task's folder.
    pub fn name(self) -> &'static str {
        self.file().name()
    }

    /// The roles that write it: the intake its manager alone, any other the manager or the team lead.
    pub fn writers(self) -> &'static [&'static str] {
        match self {
            HandFile::Intake => &[MANAGER],
            HandFile::Plan | HandFile::Discovery | HandFile::ThreatModel => &[MANAGER, TEAM_LEAD],
        }
    }
}

impl fmt::Display for HandFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for HandFile {
    type Err = Refusal;

    fn from_str(name: &str) -> Result<HandFile, Refusal> {
        HandFile::ALL
            .into_iter()
            .find(|file| file.name() == name)
            .ok_or_else(|| {
                let names = HandFile::ALL.map(HandFile::name).join(", ");
                Refusal::new(format!("'{name}' is not one of {names}."))
            })
    }
}

/// A hand file's new text as `co plan` takes it: the task, the file, the text, and the text the body was built from,
/// none when the writer names no base.
#[derive(Clone, Copy, Debug)]
pub struct Rewrite<'a> {
    /// The task's id.
    pub task_id: &'a TaskId,
    /// The file.
    pub file: HandFile,
    /// The new text.
    pub text: &'a str,
    /// The text the body was built from.
    pub base: Option<&'a str>,
}

impl Rewrite<'_> {
    /// Why the text is no hand file, read before the file it replaces: empty, or a plan with a row whose cells differ
    /// from its header's or an owner table that reads as text.
    pub fn refusal(&self) -> Option<Refusal> {
        if self.text.trim().is_empty() {
            return Some(Refusal::new("the text is empty."));
        }
        if self.file != HandFile::Plan {
            return None;
        }
        let plan = Plan::from(self.text);
        let split = plan.misshapen();
        if !split.is_empty() {
            return Some(Refusal::new(format!(
                "a table row's cells differ from its header's: {}. Escape a `|` inside a cell as `\\|`.",
                split.join("; ")
            )));
        }
        let unread = plan.unread_tables();
        if !unread.is_empty() {
            return Some(Refusal::new(format!(
                "an owner table reads as text, so its rows are never read: {}. Put its `|---|` rule on the line under \
                 the header, outside a code fence.",
                unread.join(", ")
            )));
        }
        None
    }

    /// Why the plan is not written over `held` while `task` is paused: an open row names a member, of the task or of the
    /// staff in `roster`, that the same row did not name before.
    pub(crate) fn pause_refusal(&self, held: &str, task: &Task, roster: &Roster) -> Option<Refusal> {
        let refusal = task.pause_refusal().filter(|_| self.file == HandFile::Plan)?;
        let before = Plan::from(held).open_rows();
        let staff = roster.members().iter().map(|member| &member.name);
        let names: BTreeSet<&String> = task.names.values().chain(staff).collect();
        let given: Vec<String> = Plan::from(self.text)
            .open_rows()
            .iter()
            .flat_map(|row| {
                let had = |name: &str| before.iter().any(|old| old.id() == row.id() && old.owned_by(name));
                let anew = names.iter().filter(move |name| row.owned_by(name) && !had(name));
                anew.map(|name| format!("{} to {name}", row.id())).collect::<Vec<_>>()
            })
            .collect();
        (!given.is_empty()).then(|| Refusal::new(format!("{} The plan gives {}.", refusal.reason(), given.join(", "))))
    }

    /// `text`, a plan's with each cell `free (<role>)` holding the role's key, whatever `names` calls it.
    pub(crate) fn keyed(&self, text: String, names: &RoleNames) -> String {
        if self.file != HandFile::Plan {
            return text;
        }
        let plan = Plan::from(text.as_str());
        let named = |row: Row| {
            let role = row.free_for()?;
            let key = names.key(role).filter(|key| *key != role)?;
            let cell = format!("free ({key})");
            Some((row.line, cell))
        };
        plan.with_owners(&plan.rows().into_iter().filter_map(named).collect())
    }

    /// The text to write over `held`, ending in one line end: refused where the plan adds or changes a row whose
    /// `free (` owner cell holds notes, or where `held` moved since the base, naming the lines that moved.
    pub fn over(&self, held: &str) -> Result<String, Refusal> {
        if self.file == HandFile::Plan {
            let kept = Plan::from(held)
                .rows()
                .into_iter()
                .map(|row| row.line)
                .collect::<Vec<_>>();
            let noted = Plan::from(self.text).unbare_free();
            let ids = noted
                .iter()
                .filter(|row| !kept.contains(&row.line))
                .map(|row| row.id())
                .collect::<Vec<_>>();
            if !ids.is_empty() {
                return Err(Refusal::new(format!(
                    "an owner cell starting `free (` holds more than `free (<role>)` in rows {}, so neither `co take` \
                     nor the offer reaches them. Move the notes into the row's text.",
                    ids.join(", ")
                )));
            }
        }
        if let Some(base) = self.base
            && Lines::of(held.trim_end_matches(['\r', '\n'])) != Lines::of(base.trim_end_matches(['\r', '\n']))
        {
            return Err(Refusal::new(format!(
                "{} {} moved since the text your body was built from; read it again and rebuild. Held now (+) against \
                 your base (-):\n{}",
                self.task_id,
                self.file,
                Lines::of(base).moved(&Lines::of(held))
            )));
        }
        Ok(format!("{}\n", self.text.trim_end_matches('\n')))
    }
}

/// A text's lines.
#[derive(PartialEq, Eq)]
struct Lines<'a>(Vec<&'a str>);

impl<'a> Lines<'a> {
    /// Each line without its end.
    fn of(text: &'a str) -> Lines<'a> {
        Lines(text.lines().collect())
    }

    /// Each line with its end.
    fn ended(text: &'a str) -> Lines<'a> {
        Lines(text.split_inclusive('\n').collect())
    }

    /// The lines that differ in `now`, each `-` line of this text before the `+` line put in its place, the first
    /// [`SHOWN`] of them and a count of the rest.
    fn moved(&self, now: &Lines<'_>) -> String {
        let diff = TextDiff::from_slices(&self.0, &now.0);
        let moved = diff
            .iter_all_changes()
            .filter(|change| change.tag() != ChangeTag::Equal)
            .map(|change| format!("{}{}", change.tag(), change.value()))
            .collect::<Vec<_>>();
        let mut shown = moved.iter().take(SHOWN).cloned().collect::<Vec<_>>().join("\n");
        if moved.len() > SHOWN {
            shown.push_str(&format!("\n… {} more", moved.len() - SHOWN));
        }
        shown
    }
}

/// A task's `plan.md` as `co plan` last wrote it. A take or an unassign writes the whole file as co's plan, and the
/// push gate's authors come from it, so either writes only while the file reads exactly so.
pub(crate) struct LastPlanned<'a> {
    /// The task.
    task_id: &'a str,
    /// The text `co plan` last wrote; empty when it wrote none.
    text: String,
}

impl<'a> LastPlanned<'a> {
    /// The plan of `task_id` as `store`'s last commit holds it from `co plan`.
    pub(crate) fn of(store: &ReadStore, task_id: &'a str) -> Result<LastPlanned<'a>, StoreError> {
        Ok(LastPlanned {
            task_id,
            text: store.snapshot()?.planned(task_id)?,
        })
    }

    /// Why a write over `held` is refused: rows, or else the header, read otherwise than `co plan` last wrote them.
    pub(crate) fn refusal(&self, held: &str) -> Option<Refusal> {
        if held == self.text {
            return None;
        }
        let changed = Plan::from(held).differing(&Plan::from(self.text.as_str()));
        Some(Refusal::new(match changed.is_empty() {
            false => format!(
                "rows {} of {}'s plan.md read otherwise than `co plan` last wrote them: ask the {:#} to write \
                 them with co plan.",
                changed.join(", "),
                self.task_id,
                called(TEAM_LEAD)
            ),
            true => format!(
                "the text of {}'s plan.md reads otherwise than `co plan` last wrote it: ask the {:#} to write it \
                 with co plan.",
                self.task_id,
                called(TEAM_LEAD)
            ),
        }))
    }
}

/// A hand file `co plan` wrote: the text it replaced and the text written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    /// The file.
    pub file: HandFile,
    /// The text it replaced.
    pub before: String,
    /// The text written.
    pub after: String,
}

impl Planned {
    /// The ids of the written plan's open rows whose free owner cell carries notes, which the write left as they were:
    /// neither `co take` nor the offer reaches them until a lead makes the cell bare.
    pub fn noted_free(&self) -> Vec<String> {
        if self.file != HandFile::Plan {
            return Vec::new();
        }
        let noted = Plan::from(self.after.as_str()).unbare_free();
        noted.iter().map(|row| row.id().to_owned()).collect()
    }

    /// What becomes of each day a row the write added or changed is due on, `today` the day of the write: the watcher
    /// tells a row as its day starts, so today and an earlier day tell nobody, as does a day it cannot read.
    pub fn dated(&self, today: Date) -> Vec<String> {
        if self.file != HandFile::Plan {
            return Vec::new();
        }
        let added = self.added();
        let mut said = Vec::new();
        for row in Plan::from(self.after.as_str()).rows() {
            if !added.contains(&row.line) {
                continue;
            }
            let id = row.id();
            said.extend(row.due().into_iter().map(|day| match day > today {
                true => format!("{id} rings on {day}"),
                false => format!("{id} never rings on {day}: the day is not after today"),
            }));
            let undated = row.undated().into_iter();
            said.extend(
                undated.map(|day| format!("{id} never rings on {day}: write the day whole, as `due 2026-12-24`")),
            );
        }
        said
    }

    /// What the write leaves undone in the open rows it added or changed, once for each cause: a state that holds more
    /// than `done` or `dropped`, a free row that names none of the task's repositories, a member of `roster` it newly
    /// gives as an owner who is not on `task`, whom no brief reaches, and a name it gives to a further row, whose free
    /// rows are then offered to nobody.
    pub fn undone(&self, task: &Task, roster: &Roster) -> Vec<String> {
        if self.file != HandFile::Plan {
            return Vec::new();
        }
        let (after, held) = (Plan::from(self.after.as_str()), Plan::from(self.before.as_str()));
        let (added, before) = (self.added(), held.rows());
        let mut said: Vec<String> = after
            .repeated_since(&held)
            .iter()
            .map(|rows| {
                format!(
                    "rows share the name {rows}. A free one is offered to nobody until its label starts with another \
                     word"
                )
            })
            .collect();
        for row in after.open_rows() {
            if !added.contains(&row.line) {
                continue;
            }
            let id = row.id();
            let held = |same: &dyn Fn(&Row) -> bool| before.iter().any(|old| old.id() == id && same(old));
            if row.half_closed() && !held(&|old| old.state == row.state) {
                said.push(format!(
                    "{id} stays open: write its state as `done` or `dropped` alone, and the rest into its text"
                ));
            }
            let nowhere = |row: &Row| row.free_for().is_some() && row.names_none_of(&task.repos);
            if task.repos.len() > 1 && nowhere(&row) && !held(&nowhere) {
                said.push(format!(
                    "{id} names none of the task's repositories in its files cell, so whoever takes it works in all of \
                     them ({}): name the ones it changes",
                    task.repos.join(", ")
                ));
            }
            let off_task = roster.members().iter().filter(|member| {
                row.owned_by(&member.name)
                    && !task.members.contains_key(&member.session)
                    && !held(&|old| old.owned_by(&member.name))
            });
            said.extend(off_task.map(|Member { name, .. }| {
                format!(
                    "{id} names {name}, who is not on the task, so no brief reaches them: write `free (<role>)` for a take, or \
                     ask the manager to `co assign` them"
                )
            }));
        }
        said
    }

    /// What each row the write opened needs from the open rows it waits for ([`Plan::waiting_since`]), one question a
    /// row.
    pub fn waits(&self) -> Vec<String> {
        if self.file != HandFile::Plan {
            return Vec::new();
        }
        let waiting = Plan::from(self.after.as_str()).waiting_since(&Plan::from(self.before.as_str()));
        let asked = waiting.iter().map(|(row, first)| {
            format!(
                "`{}` waits for `{}`. What does it need from it: a type, a trait, an endpoint? Make that a small first \
                 row with the simplest working body, and start both now. If it must wait, write why.",
                row.id(),
                first.iter().map(String::as_str).collect::<Vec<_>>().join("`, `")
            )
        });
        asked.collect()
    }

    /// The lines the write added or changed, trimmed.
    pub fn added(&self) -> BTreeSet<String> {
        let (before, after) = (Lines::of(&self.before), Lines::of(&self.after));
        TextDiff::from_slices(&before.0, &after.0)
            .iter_all_changes()
            .filter(|change| change.tag() == ChangeTag::Insert)
            .map(|change| change.value().trim().to_owned())
            .collect()
    }

    /// For each member of `task` but `writer` that a row the write added or changed names in its owner cell, those
    /// rows, and whether one is new to it ([`Plan::new_to`]).
    pub fn changed(&self, task: &Task, writer: Option<&str>) -> Vec<Changed> {
        let (before, after) = (Plan::from(self.before.as_str()), Plan::from(self.after.as_str()));
        let added = self.added();
        let rows: Vec<Row> = after
            .rows()
            .into_iter()
            .filter(|row| added.contains(&row.line))
            .collect();
        task.names
            .iter()
            .filter(|(member, _)| Some(member.as_str()) != writer)
            .filter_map(|(member, name)| {
                let named: Vec<Row> = rows.iter().filter(|row| row.names(name)).cloned().collect();
                (!named.is_empty()).then(|| Changed {
                    member: member.clone(),
                    new: after.new_to(&before, &named, name),
                    rows: named.into_iter().map(|row| row.line).collect(),
                })
            })
            .collect()
    }

    /// The rows the write turned `free (<role>)` ([`Plan::freed_since`]), those citing a decision of `asked` first,
    /// each with the members of `roster` that `co take` gives it, or why it gives it to nobody. `asked` is read only
    /// when the write freed a row; `limits` keep a member from the rows it never takes.
    pub fn freed(
        &self,
        task: &Task,
        roster: &Roster,
        asked: impl FnOnce() -> BTreeSet<DecisionId>,
        limits: &StaffLimits,
    ) -> Vec<Freed> {
        let rows = Plan::from(self.after.as_str()).freed_since(&Plan::from(self.before.as_str()));
        if rows.is_empty() {
            return Vec::new();
        }
        let asked = asked();
        let mut freed: Vec<Freed> = rows
            .into_iter()
            .filter_map(|row| {
                let free_for = row.free_for()?.to_owned();
                let takers = match task.row_refusal(&row, CompanyRoles::position_of(&free_for)) {
                    Some(refusal) => Err(refusal),
                    None => Ok(roster
                        .members()
                        .iter()
                        .filter(|member| Freed::to(member, &row, task, limits))
                        .cloned()
                        .collect()),
                };
                let works = row.repos_in(&task.repos);
                let passed_over = roster
                    .members()
                    .iter()
                    .filter(|member| member.role == free_for && limits.off(&member.name).is_none())
                    .filter_map(|member| limits.over(&member.name, Work::Row(&works)))
                    .collect();
                Some(Freed {
                    asks: asked
                        .iter()
                        .copied()
                        .filter(|id| Freed::cites(&row.line, *id))
                        .collect(),
                    row,
                    free_for,
                    takers,
                    passed_over,
                })
            })
            .collect();
        freed.sort_by_key(|one| one.asks.is_empty());
        freed
    }

    /// Each member of `roster` that owns a row of `task` the write closed as done, with the free rows it can take next.
    pub fn ended(&self, task: &Task, roster: &Roster, limits: &StaffLimits) -> Vec<Ended> {
        if self.file != HandFile::Plan {
            return Vec::new();
        }
        let after = Plan::from(self.after.as_str());
        let closed = after.ended_since(&Plan::from(self.before.as_str()));
        let ids = |rows: Vec<&Row>| rows.iter().map(|row| row.id().to_owned()).collect::<Vec<_>>();
        let open = after.open_rows();
        roster
            .members()
            .iter()
            .filter_map(|member| {
                let rows = ids(closed.iter().filter(|row| row.owned_by(&member.name)).collect());
                let free = open.iter().filter(|row| row.free_for().is_some());
                (!rows.is_empty()).then(|| Ended {
                    member: member.session.clone(),
                    rows,
                    free: ids(free.filter(|row| Freed::to(member, row, task, limits)).collect()),
                })
            })
            .collect()
    }

    /// The unified diff from the replaced text, each line with its own end; empty when the two are equal.
    pub fn diff(&self) -> String {
        let (before, after) = (Lines::ended(&self.before), Lines::ended(&self.after));
        let diff = TextDiff::configure()
            .newline_terminated(true)
            .diff_slices(&before.0, &after.0);
        let before = format!("{} before", self.file);
        diff.unified_diff()
            .missing_newline_hint(false)
            .header(&before, self.file.name())
            .to_string()
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The sessions busy with work of their own, which a freed row is not offered to: each that linked a PR of an open
    /// task that is open and no draft, and each whose take, as the task records it, holds an open row of an open task
    /// that is no longer free. The take record, not the owner cell, names the holder, as one cell may name several
    /// members; a row given back reads free again whatever its last take. `github` says which unsettled PRs are drafts
    /// or settled since; with none, or no answer, each unsettled PR counts. `roster` names each taker's session.
    pub fn busy(&self, roster: &Roster, github: Option<&dyn GitHub>) -> Result<BTreeSet<String>, CompanyError> {
        let snapshot = self.store.as_ref().snapshot()?;
        let listing = snapshot.tasks()?;
        let open: Vec<&Task> = listing.iter().filter(|task| task.open()).collect();
        let linked: Vec<(&PullRequestRef, &str)> = open.iter().flat_map(|task| task.unsettled_links()).collect();
        let links = github.and_then(|github| {
            let prs: Vec<PullRequestRef> = linked.iter().map(|(pr, _)| (*pr).clone()).collect();
            github
                .links(&prs)
                .inspect_err(|error| {
                    tracing::warn!(%error, "co_review::plan::Company::busy: GitHub did not answer; every unsettled PR keeps its author busy")
                })
                .ok()
        });
        let parked = |pr: &PullRequestRef| {
            links
                .as_ref()
                .and_then(|links| links.get(pr))
                .is_some_and(|link| link.draft || link.state != PrState::Open)
        };
        let mut busy: BTreeSet<String> = linked
            .iter()
            .filter(|(pr, _)| !parked(pr))
            .map(|(_, by)| (*by).to_owned())
            .collect();
        for task in open {
            let plan = Plan::from(snapshot.planned(&task.id)?.as_str());
            let takers = plan
                .open_rows()
                .into_iter()
                .filter(|row| row.free_for().is_none())
                .filter_map(|row| task.row_takes.get(row.id()).map(|take| take.name.clone()));
            for name in takers {
                let held = roster.members().iter().filter(|member| member.name == name);
                busy.extend(held.map(|member| member.session.clone()));
            }
        }
        Ok(busy)
    }

    /// What a member hears when it joins a task or its plan rows change: the task, its role, the intake, and its
    /// rows of `plan.md`; `rows`, when given, are those that changed.
    pub fn brief(&self, task_id: &TaskId, member: &str, rows: Option<&[String]>) -> Result<String, CompanyError> {
        let task = self.store.as_ref().load(task_id.as_str())?;
        let folder = self.store.as_ref().root().join(task_id.as_str());
        let role = task
            .members
            .get(member)
            .ok_or_else(|| Refusal::new(format!("{member} is no member of {task_id}.")))?;
        let rows = match rows {
            Some(rows) => rows.to_vec(),
            None => Plan::from(self.store.as_ref().text(task_id.as_str(), TaskFile::Plan)?.as_str())
                .rows_naming(task.names.get(member).map_or("", String::as_str)),
        };
        let part = match rows.is_empty() {
            true => "Your part comes in the plan.\n".to_owned(),
            false => format!(
                "Your rows of {}:\n{}",
                folder.join(HandFile::Plan.name()).display(),
                Changed::listed(&rows)
            ),
        };
        Ok(format!(
            "{task_id} {}: you are its {role}. Intake: {}.\n{part}{}Answer in a line once you have started, or say what \
             blocks it.",
            task.title,
            folder.join(TaskFile::Intake.name()).display(),
            self.wider_decisions(&task)?,
            role = called(role)
        ))
    }

    /// What a member hears when rows of `plan.md` that name it change and none is new to it: those rows.
    pub fn rows_changed(&self, task: &Task, rows: &[String]) -> String {
        let task_id = &task.id;
        let plan = self.store.as_ref().root().join(task_id).join(HandFile::Plan.name());
        format!(
            "{task_id}: your rows of {} changed:\n{}",
            plan.display(),
            Changed::listed(rows)
        )
    }
}
