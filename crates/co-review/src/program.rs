//! The small task of a note a program could take the place of: a row `free (developer)` of a plan's table for them.
//! A second note on the same command joins the open row. A row closed as `done` ends its notes, since the program does
//! their work; one closed as `dropped` leaves them, as they are all there is.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    sync::LazyLock,
};

use co_core::{
    Cell as _,
    NoteId,
    OneLine as _,
    TaskId,
    company::PROGRAM_REPOSITORY,
    pattern,
};
use co_ledger::{
    Signature,
    notes::{
        Ending,
        Move,
        Moving,
        Note,
        Notes,
        Program,
        State,
        Without,
    },
};
use co_store::{
    LastPlanned,
    Plan,
    Row,
    spec::SERVES_NONE,
    store::{
        ReadStore,
        Write,
    },
};
use regex::Regex;

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        Planned,
    },
};

/// The heading of the plan's table of these rows.
pub const HEADING: &str = "## Notes a program could take the place of";
/// The table's columns.
const COLUMNS: [&str; 5] = ["task", "owner", "files it owns", "feature", "state"];
/// What the taker does first.
const FIRST: &str = "First look whether it is worth a program: count it over 7 days of sessions. One that refuses something \
                     goes live only with the owner's word on that count. The notes serve until \
                     the row is `done`, and stay if it is `dropped`.";
/// A row's text: the note it was made for, its command and all its notes, with whatever a lead wrote between them or
/// after. A row whose command or list a lead took out is still the first note's.
static ROW: LazyLock<Regex> =
    pattern!(r"^\*\*(N-\d+)\.\*\*(?:.*? `([^`]+)`: .* Notes: (N-\d+(?:, N-\d+)*)\.)?");

/// What a note says of the program that could take its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmallTask<'a> {
    /// The note.
    pub note: NoteId,
    /// The command the program would act on, as `git push`.
    pub command: &'a str,
    /// What it would do.
    pub does: &'a str,
    /// What shows the harm without it: a line of a session, or a decision's id.
    pub without: Cow<'a, str>,
}

/// A row of the table: its notes, and what a second note joins it by.
struct Asked {
    notes: Vec<NoteId>,
    /// None for a row whose text a lead wrote anew.
    joins: Option<Joins>,
}

/// What a second note joins a row by.
struct Joins {
    command: String,
    /// The row's notes as its text lists them.
    listed: String,
}

impl Asked {
    /// What `row` asks for; none for a row of another kind.
    fn of(row: &Row) -> Option<Asked> {
        let found = ROW.captures(&row.label)?;
        let listed = found.get(3).map_or("", |listed| listed.as_str());
        let first = found.get(1)?.as_str();
        Some(Asked {
            notes: listed
                .split(", ")
                .chain([first])
                .filter_map(|id| id.parse().ok())
                .collect(),
            joins: found.get(2).map(|command| Joins {
                command: command.as_str().to_owned(),
                listed: format!("Notes: {listed}."),
            }),
        })
    }
}

impl<'a> SmallTask<'a> {
    /// What `note` asks of the program it names; none when it names none.
    pub fn of(note: &'a Note) -> Option<SmallTask<'a>> {
        let Program { command, does } = note.form.program.as_ref()?;
        let without = match &note.form.without {
            Without::Harm(place) => place.quote.as_str().into(),
            Without::Steps { first, last, count } => {
                format!("{count} steps, from {} to {}", first.quote, last.quote).into()
            }
            Without::Said { id } => id.to_string().into(),
            Without::Unshown { why } => why.as_str().into(),
        };
        Some(SmallTask {
            note: note.id,
            command,
            does,
            without,
        })
    }

    /// The command as a row holds it: no backtick, one space between words.
    fn command(&self) -> String {
        self.command.replace('`', "").one_line()
    }

    /// What the note adds to a row's text.
    fn said(&self) -> String {
        let without = self.without.one_line();
        format!(
            "{}. Without it: \"{without}\" ({}).",
            self.does(),
            self.note
        )
    }

    /// What the program would do, on one line.
    fn does(&self) -> String {
        self.does.one_line().trim_end_matches('.').to_owned()
    }

    /// `text`, a plan, with this small task in it: as it is where a row already names the note, whatever its state;
    /// in the open row on the same command, whose text it leaves as it is where that says the same of the program;
    /// else in a row of its own, free for a developer.
    pub fn into_plan(&self, text: &str) -> String {
        let plan = Plan::from(text);
        let asked: Vec<(Row, Asked)> = plan
            .rows()
            .into_iter()
            .filter_map(|row| Asked::of(&row).map(|asked| (row, asked)))
            .collect();
        if asked
            .iter()
            .any(|(_, asked)| asked.notes.contains(&self.note))
        {
            return text.to_owned();
        }
        let command = self.command();
        let (note, said) = (self.note, self.said().cell());
        let open = asked
            .iter()
            .filter(|(row, _)| row.open())
            .filter_map(|(row, asked)| asked.joins.as_ref().map(|joins| (row, joins)))
            .find(|(_, joins)| joins.command == command);
        match open {
            Some((row, joins)) => {
                let notes = joins.listed.trim_end_matches('.');
                let does = self.does().cell();
                let told = match row.line.contains(&does) {
                    true => format!("{notes}, {note}."),
                    false => format!("Also: {said} {notes}, {note}."),
                };
                let joined = row.line.replacen(&joins.listed, &told, 1);
                plan.with_line(&row.line, &joined)
            }
            None => {
                let label = format!(
                    "**{note}.** `{command}`: {} {FIRST} Notes: {note}.",
                    self.said()
                );
                plan.with_row(
                    HEADING,
                    &COLUMNS,
                    &[
                        &label,
                        "free (developer)",
                        &PROGRAM_REPOSITORY,
                        SERVES_NONE,
                        "open",
                    ],
                )
            }
        }
    }
}

/// The notes of the rows `after` closes as `done` that `before` held open: a program does their work now.
pub fn built(before: &str, after: &str) -> BTreeSet<NoteId> {
    let notes = |text: &str, wanted: fn(&Row) -> bool| -> BTreeSet<NoteId> {
        let rows = Plan::from(text).rows().into_iter().filter(wanted);
        rows.filter_map(|row| Asked::of(&row))
            .flat_map(|asked| asked.notes)
            .collect()
    };
    &notes(before, Row::open) & &notes(after, Row::done)
}

impl Company<'_> {
    /// Writes a row into the plan of `task_id` for each live note a program could take the place of that no row there
    /// names; the plan it replaced and the one written, equal when there was none to write.
    pub fn note_tasks(&self, task_id: &str) -> Result<Planned, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let notes = Notes::of(write)?;
            let last = LastPlanned::of(store, task_id)?;
            let file = HandFile::Plan;
            let with_rows = |held: &str| {
                let asked = notes
                    .live()
                    .filter_map(|standing| SmallTask::of(&standing.note));
                let text =
                    asked.fold(held.to_owned(), |text, task| task.into_plan(&text));
                match last.refusal(held).filter(|_| text != held) {
                    Some(refusal) => Err(CompanyError::from(refusal)),
                    None => Ok(text),
                }
            };
            let (before, after) =
                write.replace(task_id, file.file(), with_rows, file.name())?;
            Ok(Planned {
                file,
                before,
                after,
                owes: Vec::new(),
                lost: Vec::new(),
            })
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Ends, as `by`, the notes of the rows a plan's write closed as done, inside that write, whose texts before and
    /// after are given; a note that is over stays as it ended.
    pub(crate) fn end_built(
        &self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        by: &str,
        (before, after): (&str, &str),
    ) -> Result<(), CompanyError> {
        for id in built(before, after) {
            let notes = Notes::of(write)?;
            if notes
                .note(id)
                .is_ok_and(|standing| !matches!(standing.state, State::Ended(_)))
            {
                let because = format!("its row of {task_id} is done");
                let moving = Moving {
                    to: Move::Ended { why: Ending::Built },
                    because: &because,
                };
                let signature = Signature {
                    by,
                    at: write.now().into(),
                };
                let (_, line) =
                    notes.move_to(id, moving, signature, &self.config.approvals)?;
                write.add_rows(&[line], &format!("{id} built"))?;
            }
        }
        Ok(())
    }
}
