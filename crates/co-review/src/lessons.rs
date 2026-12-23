//! `co lessons` and `co curate`: the rows each member of a task writes to its `lessons.md`, before its close or after
//! it, who still owes one, and the marks its manager or team lead sets on them.

use std::fmt;

use co_core::{MANAGER, PyLines, PythonText, Refusal, TEAM_LEAD};
use co_ledger::lessons::{Lesson, LessonError, Marks, Table};
use co_ledger::notes::{LOG, Notes};
use co_store::roster::{Directory, Roster};
use co_store::task::{Task, TaskFile, Tasks};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};
use crate::step::Seen;

/// The target of a lesson accepted for every role, beside the role files of `knowledge/roles/`.
const ALL: &str = "all";

/// A row of a task's `lessons.md` that `co curate` marked: its number, counted from 1, and the row as it reads now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Curated {
    /// The row's number in the table.
    pub row: usize,
    /// The row, its mark in its curator cell.
    pub lesson: Lesson,
}

impl fmt::Display for Curated {
    /// As `co curate` prints it: `row <n>, <role> <member>, <the lesson's first 60 characters>: <mark>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Lesson {
            role,
            member,
            lesson,
            curator,
            ..
        } = &self.lesson;
        let cut: String = lesson.chars().take(60).collect();
        write!(f, "row {}, {role} {member}, {cut}: {curator}", self.row)
    }
}

/// Who marks a task's lessons, and how many rows wait for a mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToCurate {
    /// The member that marks them: the task's first team lead still on the staff, else its manager.
    pub curator: String,
    /// The rows written, not `none`, that hold no mark.
    pub waiting: usize,
}

impl Company<'_> {
    /// Adds this session's lessons, one `trigger | lesson | evidence` per line of `text`, a note's id or the single line `none`, to
    /// a task's `lessons.md` under its position and name (step 12), on an open task or a closed one; with
    /// `on_behalf`, the manager writes a subagent's under the subagent's position and `name`. A lesson the table holds
    /// is not added again, so a run cut before its commit and run once more leaves each row once. The steps the rows
    /// decide land in the same commit. The lessons added.
    pub fn lessons(
        &self,
        task_id: &str,
        text: &str,
        on_behalf: Option<&str>,
        name: &str,
    ) -> Result<Vec<Lesson>, CompanyError> {
        self.store.write(|write| {
            let task = write.load(task_id)?;
            let role = self.member(&task, &[])?;
            let position = self.position(role, on_behalf, name)?;
            self.clean(text)?;
            let (role, name) = match on_behalf {
                Some(_) if name.is_empty() => (position, position),
                Some(_) => (position, name),
                None if role == MANAGER => (role, MANAGER),
                None => {
                    let member = task.member_of(&self.session).and_then(|member| task.names.get(member));
                    (role, member.map(String::as_str).unwrap_or_default())
                }
            };
            let today = Timestamp::now().to_zoned(TimeZone::UTC).date();
            let said = text
                .py_lines()
                .into_iter()
                .filter(|line| !line.trim_python().is_empty())
                .map(|line| Lesson::of_line(role, name, line, today))
                .collect::<Result<Vec<Lesson>, _>>()
                .map_err(|error| {
                    Refusal::new(format!(
                        "{error}; one `trigger | lesson | evidence` per line, a note's id, or the single line `none`."
                    ))
                })?;
            if said.iter().any(|lesson| lesson.note().is_some()) {
                self.wrote(&write.read_log(LOG.folder)?.parse()?, &said)?;
            }
            if said.is_empty() {
                return Err(Refusal::new(
                    "no lessons: one `trigger | lesson | evidence` per line, a note's id, or the single line `none`.",
                )
                .into());
            }
            let table = Table::from(write.text(task_id, TaskFile::Lessons)?.as_str());
            let added: Vec<Lesson> = said
                .into_iter()
                .filter(|lesson| !table.lessons().iter().any(|held| held.repeats(lesson)))
                .collect();
            if !added.is_empty() {
                let rows: String = added.iter().map(|lesson| format!("{lesson}\n")).collect();
                write.note(task_id, TaskFile::Lessons, &rows, "lessons")?;
            }
            self.advanced(write, task_id, &Seen::default())?;
            Ok(added)
        })
    }

    /// Refuses a lesson naming a note that is not in `notes` or that another member wrote.
    fn wrote(&self, notes: &Notes, said: &[Lesson]) -> Result<(), CompanyError> {
        let directory = Directory::load(self.store).map_err(|e| Refusal::new(e.to_string()))?;
        let member = directory.member(&self.session).unwrap_or(&self.session.id);
        for id in said.iter().filter_map(Lesson::note) {
            let by = &notes.note(id)?.note.by;
            if by != directory.label(member) {
                return Err(Refusal::new(format!("{id} is {by}'s note: name one you wrote, or `none`.")).into());
            }
        }
        Ok(())
    }

    /// Sets the curator's mark on rows of a task's `lessons.md`, one line of `text` per row, for the task's own
    /// manager or team lead; the rows marked, in the order `text` names them. A mark is never replaced, and one refused
    /// line sets none.
    pub fn curate(&self, task_id: &str, text: &str) -> Result<Vec<Curated>, CompanyError> {
        self.store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER, TEAM_LEAD])?;
            self.clean(text)?;
            let roles = self.build.staff_roles()?;
            let targets = [ALL, MANAGER].into_iter().chain(roles.iter().map(String::as_str));
            let marks = Marks::parse(text, targets).map_err(refused)?;
            if marks.is_empty() {
                return Err(Refusal::new("no marks: one `<n> accepted|rejected <where or why>` per line.").into());
            }
            let (_, after) = write.replace(
                task_id,
                TaskFile::Lessons,
                |held| Table::from(held).marked(held, &marks).map_err(refused),
                "curation",
            )?;
            let rows = Table::from(after.as_str());
            Ok(marks
                .rows()
                .filter_map(|row| {
                    let lesson = rows.lessons().get(row.checked_sub(1)?)?.clone();
                    Some(Curated { row, lesson })
                })
                .collect())
        })
    }

    /// Who marks a task's lessons and how many wait, once nobody owes a row; none while somebody does, or with none
    /// to mark.
    pub fn to_curate(&self, task_id: &str) -> Result<Option<ToCurate>, CompanyError> {
        let task = self.store.load(task_id)?;
        let text = self.store.text(task_id, TaskFile::Lessons)?;
        let waiting = Table::from(text.as_str())
            .lessons()
            .iter()
            .filter(|row| !row.none() && row.curator.is_empty())
            .count();
        let roster = Roster::of(self.store)?;
        let Some(curator) = task.lead(&roster.fired) else {
            return Ok(None);
        };
        if waiting == 0 || self.credential(&task, &text).is_some() || !self.owing(&task, &text, &roster)?.is_empty() {
            return Ok(None);
        }
        Ok(Some(ToCurate {
            curator: curator.to_owned(),
            waiting,
        }))
    }

    /// Why `task`'s lessons, `text` its `lessons.md`, cannot close it: a credential in the file, as lessons are
    /// pushed and curated. None when none is.
    pub(crate) fn credential(&self, task: &Task, text: &str) -> Option<String> {
        let found = self.config.approvals.secret(text)?;
        let path = self.store.root().join(&task.id).join(TaskFile::Lessons.name());
        Some(format!(
            "{} holds a credential ({found}); lessons are pushed and curated, so remove it.",
            path.display()
        ))
    }

    /// The sessions of `task`'s members who owe a lessons row and have none in `text`, its `lessons.md`; `roster`
    /// names who owes none.
    pub(crate) fn owing(&self, task: &Task, text: &str, roster: &Roster) -> Result<Vec<String>, CompanyError> {
        let exempt: Vec<&str> = roster.owe_none(task, self.build)?.into_iter().collect();
        let owing = Table::from(text).owing(task, &exempt);
        Ok(owing.iter().map(|owing| owing.session.to_owned()).collect())
    }
}

/// A line of the marks or a row of the table refused, as the member reads it.
fn refused(error: LessonError) -> CompanyError {
    Refusal::new(format!("{error}.")).into()
}
