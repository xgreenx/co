//! The small task of a note a program could take the place of: a row `free (developer)` of a plan's table for them.
//! A second note on the same command joins the open row. A row closed as `done` ends its notes, since the program does
//! their work; one closed as `dropped` leaves them, as they are all there is.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    fmt,
    sync::LazyLock,
};

use co_core::{
    Cell as _,
    DEVELOPER,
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
    OwnerCell,
    Plan,
    Row,
    StateCell,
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
/// The parts of a row's first cell, as [`Asked`] writes them.
static ROW: LazyLock<Regex> = pattern!(
    r"^\*\*(?<note>N-\d+)\.\*\*(?:(?<before>.*?) `(?<command>[^`]+)`: (?<text>.*) Notes: (?<notes>N-\d+(?:, N-\d+)*)\.)?(?<rest>.*)$"
);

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

/// The first cell of a row of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked<'l> {
    /// The note it was made for.
    note: NoteId,
    /// None once a lead took the command or the list of notes out.
    program: Option<Wanted<'l>>,
    /// What a lead wrote behind all that.
    rest: &'l str,
}

/// The program that a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted<'l> {
    /// What a lead wrote before the command.
    before: &'l str,
    /// The command it would act on.
    command: Cow<'l, str>,
    /// What it would do, for each note.
    text: Cow<'l, str>,
    /// All its notes.
    notes: Vec<NoteId>,
}

impl<'l> Asked<'l> {
    /// What `label` asks for; none for the first cell of another kind of row.
    fn of(label: &'l str) -> Option<Asked<'l>> {
        let found = ROW.captures(label)?;
        let part = |name| found.name(name).map(|part| part.as_str());
        let program = part("notes").map(|notes| {
            Some(Wanted {
                before: part("before")?,
                command: part("command")?.into(),
                text: part("text")?.into(),
                notes: notes
                    .split(", ")
                    .map(|id| id.parse().ok())
                    .collect::<Option<_>>()?,
            })
        });
        Some(Asked {
            note: part("note")?.parse().ok()?,
            program: program.flatten(),
            rest: part("rest")?,
        })
    }

    /// Each note that the row stands for.
    fn notes(self) -> impl Iterator<Item = NoteId> {
        let program = self.program.map(|program| program.notes);
        [self.note].into_iter().chain(program.unwrap_or_default())
    }
}

impl fmt::Display for Asked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "**{}.**", self.note)?;
        if let Some(Wanted {
            before,
            command,
            text,
            notes,
        }) = &self.program
        {
            let notes: Vec<String> = notes.iter().map(ToString::to_string).collect();
            let notes = notes.join(", ");
            write!(f, "{before} `{command}`: {text} Notes: {notes}.")?;
        }
        f.write_str(self.rest)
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
        let rows = plan.rows();
        let asked = || {
            rows.iter()
                .filter_map(|row| Some((row, Asked::of(&row.label)?)))
        };
        if asked().any(|(_, asked)| asked.notes().any(|note| note == self.note)) {
            return text.to_owned();
        }
        // The cells of a plan have their bars escaped.
        let command = self.command().cell();
        let open = asked()
            .filter(|(row, _)| row.open())
            .find_map(|(row, asked)| {
                let program = asked.program?;
                let same = program.command == command;
                same.then_some((row, asked.note, program, asked.rest))
            });
        let Some((row, note, mut program, rest)) = open else {
            let label = Asked {
                note: self.note,
                program: Some(Wanted {
                    before: "",
                    command: self.command().into(),
                    text: format!("{} {FIRST}", self.said()).into(),
                    notes: vec![self.note],
                }),
                rest: "",
            };
            return plan.with_row(
                HEADING,
                &COLUMNS,
                &[
                    &label.to_string(),
                    &OwnerCell::Free(DEVELOPER).to_string(),
                    &PROGRAM_REPOSITORY,
                    SERVES_NONE,
                    &StateCell::Open.to_string(),
                ],
            );
        };
        if !program.text.contains(&self.does().cell()) {
            program.text =
                format!("{} Also: {}", program.text, self.said().cell()).into();
        }
        program.notes.push(self.note);
        let joined = Asked {
            note,
            program: Some(program),
            rest,
        };
        let line = row.line.replacen(&row.label, &joined.to_string(), 1);
        plan.with_line(&row.line, &line)
    }
}

/// The notes of the rows `after` closes as `done` that `before` held open: a program does their work now.
pub fn built(before: &str, after: &str) -> BTreeSet<NoteId> {
    let notes = |text: &str, wanted: fn(&Row) -> bool| -> BTreeSet<NoteId> {
        let rows = Plan::from(text).rows().into_iter().filter(wanted);
        rows.flat_map(|row| {
            Asked::of(&row.label)
                .into_iter()
                .flat_map(Asked::notes)
                .collect::<Vec<_>>()
        })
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
                took_over: None,
                owes: Vec::new(),
                lost: Vec::new(),
                audits: Vec::new(),
                worded: Vec::new(),
                differs: Vec::new(),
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
