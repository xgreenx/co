//! A task's `lessons.md`: each member's lessons, or `none`, written at flow step 12 through `co lessons`, and the
//! curator's mark on each.

use co_core::{MANAGER, NoteId, PyLines};
use co_store::task::Task;
use jiff::civil::Date;
use regex::Regex;
use std::fmt;
use std::sync::LazyLock;
use thiserror::Error;

/// The columns of a lessons table, in the order `co lessons` writes them.
const COLUMNS: [Column; 7] = [
    Column::Role,
    Column::Member,
    Column::Trigger,
    Column::Lesson,
    Column::Evidence,
    Column::Date,
    Column::Curator,
];

/// A curator's mark line: `<n> accepted <target>[, <how>]` or `<n> rejected <why>`.
static MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9]+) (accepted|rejected):? +(\S.*)$").expect("the mark pattern is a valid regex")
});

/// The column each cell of a row stands in; none for a header cell that names no column of `COLUMNS`.
type Columns = Vec<Option<Column>>;

/// A column of a lessons table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Column {
    Role,
    Member,
    Trigger,
    Lesson,
    Evidence,
    Date,
    Curator,
}

/// One row of a lessons table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lesson {
    /// The position of the member who wrote it.
    pub role: String,
    /// The member's name.
    pub member: String,
    /// What led to it.
    pub trigger: String,
    /// What was learned, or `none`.
    pub lesson: String,
    /// What shows it.
    pub evidence: String,
    /// The day it was written.
    pub date: String,
    /// The curator's mark, empty until curated.
    pub curator: String,
}

/// The first table of a `lessons.md` whose header names a `role` and a `lesson` column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    lessons: Vec<Lesson>,
    /// Tables written before the `member` column existed match members by position alone.
    by_member: bool,
    /// Each lesson's line in the text and the columns its cells stand in, so a mark finds its curator cell.
    places: Vec<(usize, Columns)>,
}

/// The curator's word on one row: accepted into a file of `knowledge/roles/`, or rejected, and where or why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Accepted: the file it goes into, `developer.md`, and how.
    Accepted(String),
    /// Rejected, and why.
    Rejected(String),
}

/// The curator's marks, by row number from 1, in the order they were given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks(Vec<(usize, Mark)>);

/// Why a lessons line, a mark or a marking is refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LessonError {
    /// A member's line that is neither `trigger | lesson | evidence` nor a note's id nor `none`.
    #[error("not `trigger | lesson | evidence`: {0:?}")]
    Unshaped(String),
    /// A curator's line that is no mark.
    #[error("not `<n> accepted|rejected <where or why>`: {0:?}")]
    Unmarked(String),
    /// A row marked twice in one curation.
    #[error("row {0} is marked twice")]
    Twice(usize),
    /// An accepted lesson whose target is no file of `knowledge/roles/`.
    #[error("{word:?} is no target; an accepted lesson goes to one of {targets}: {line:?}")]
    Target {
        /// The target named.
        word: String,
        /// The targets there are.
        targets: String,
        /// The line.
        line: String,
    },
    /// A mark on a row the table does not have.
    #[error("no row {row}: the table has {rows}")]
    NoRow {
        /// The row marked.
        row: usize,
        /// How many rows the table has.
        rows: usize,
    },
    /// A mark on a row that holds one.
    #[error("row {row} holds a mark: {held}")]
    Held {
        /// The row.
        row: usize,
        /// Its mark.
        held: String,
    },
    /// A mark on a row of a table with no curator column.
    #[error("row {0}'s table has no curator column")]
    NoCurator(usize),
}

impl Column {
    /// The column a lowercased header cell names.
    fn named(header: &str) -> Option<Column> {
        COLUMNS.into_iter().find(|column| column.name() == header)
    }

    /// Its name in a header.
    fn name(self) -> &'static str {
        match self {
            Column::Role => "role",
            Column::Member => "member",
            Column::Trigger => "trigger",
            Column::Lesson => "lesson",
            Column::Evidence => "evidence",
            Column::Date => "date",
            Column::Curator => "curator",
        }
    }
}

impl Lesson {
    /// Whether `other` is this member saying the same, whatever its day and its mark.
    pub fn repeats(&self, other: &Lesson) -> bool {
        const SAID: [Column; 5] = [
            Column::Role,
            Column::Member,
            Column::Trigger,
            Column::Lesson,
            Column::Evidence,
        ];
        SAID.into_iter().all(|column| self.cell(column) == other.cell(column))
    }

    /// Whether the row holds no lesson to keep or mark: it says `none`, or names a note, which has its own reader.
    pub fn none(&self) -> bool {
        self.lesson.trim().to_lowercase() == "none" || self.note().is_some()
    }

    /// The note it names in place of a lesson.
    pub fn note(&self) -> Option<NoteId> {
        self.lesson.trim().parse().ok()
    }

    /// The lesson one of a member's lines gives, `trigger | lesson | evidence`, a note's id or `none`, dated `today`.
    pub fn of_line(role: &str, member: &str, line: &str, today: Date) -> Result<Lesson, LessonError> {
        let line = line.trim();
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        let (trigger, lesson, evidence) = match fields[..] {
            [none] if none.to_lowercase() == "none" => ("", "none", ""),
            [note] if note.parse::<NoteId>().is_ok() => ("", note, ""),
            [trigger, lesson, evidence] if !lesson.is_empty() => (trigger, lesson, evidence),
            _ => return Err(LessonError::Unshaped(line.to_owned())),
        };
        Ok(Lesson {
            role: role.to_owned(),
            member: member.to_owned(),
            trigger: trigger.to_owned(),
            lesson: lesson.to_owned(),
            evidence: evidence.to_owned(),
            date: today.to_string(),
            curator: String::new(),
        })
    }

    /// The lesson a row of the full table holds.
    fn of(cells: &[String], columns: &[Option<Column>]) -> Lesson {
        let cell = |column: Column| {
            columns
                .iter()
                .position(|c| *c == Some(column))
                .and_then(|at| cells.get(at))
                .cloned()
                .unwrap_or_default()
        };
        Lesson {
            role: cell(Column::Role),
            member: cell(Column::Member),
            trigger: cell(Column::Trigger),
            lesson: cell(Column::Lesson),
            evidence: cell(Column::Evidence),
            date: cell(Column::Date),
            curator: cell(Column::Curator),
        }
    }

    /// What it holds in `column`.
    fn cell(&self, column: Column) -> &str {
        match column {
            Column::Role => &self.role,
            Column::Member => &self.member,
            Column::Trigger => &self.trigger,
            Column::Lesson => &self.lesson,
            Column::Evidence => &self.evidence,
            Column::Date => &self.date,
            Column::Curator => &self.curator,
        }
    }
}

impl fmt::Display for Lesson {
    /// Its row of the full table, as [`Table`] reads it back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("|")?;
        for column in COLUMNS {
            match self.cell(column) {
                "" => f.write_str(" |")?,
                cell => write!(f, " {} |", cell.replace('|', "\\|"))?,
            }
        }
        Ok(())
    }
}

/// A table line's cells between its outer pipes, each trimmed and with `\|` read as `|`.
fn cells(line: &str) -> Vec<String> {
    let parts = pipes(line.trim());
    let inner = match parts.len() {
        0..=2 => &[][..],
        n => &parts[1..n - 1],
    };
    inner.iter().map(|cell| cell.trim().replace("\\|", "|")).collect()
}

/// `line` cut at each `|` no backslash escapes.
fn pipes(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        if c == '|' && !escaped {
            parts.push(&line[start..at]);
            start = at + 1;
        }
        escaped = c == '\\';
    }
    parts.push(&line[start..]);
    parts
}

impl From<&str> for Table {
    /// The first table of `text` whose header names a `role` and a `lesson` column; an empty one when it has none.
    fn from(text: &str) -> Self {
        let rows: Vec<(usize, Vec<String>)> = text
            .py_lines()
            .into_iter()
            .enumerate()
            .filter(|(_, line)| line.trim().starts_with('|'))
            .map(|(at, line)| (at, cells(line)))
            .collect();
        for (i, (_, header)) in rows.iter().enumerate() {
            let names: Vec<String> = header.iter().map(|h| h.to_lowercase()).collect();
            if !(names.iter().any(|n| n == "role") && names.iter().any(|n| n == "lesson")) {
                continue;
            }
            let columns: Columns = names.iter().map(|n| Column::named(n)).collect();
            // A row with a cell more than its header was written by `co lessons`, under a header older than `member`.
            let body: Vec<(usize, &Vec<String>, Columns)> = rows[i + 1..]
                .iter()
                .filter(|(_, row)| row.iter().any(|c| !c.is_empty()))
                .filter(|(_, row)| !row.iter().all(|c| c.chars().all(|ch| "-: ".contains(ch))))
                .map(|(at, row)| {
                    let columns = match row.len() <= names.len() {
                        true => columns.clone(),
                        false => COLUMNS.into_iter().map(Some).collect(),
                    };
                    (*at, row, columns)
                })
                .collect();
            return Table {
                lessons: body.iter().map(|(_, row, columns)| Lesson::of(row, columns)).collect(),
                by_member: names.iter().any(|n| n == "member"),
                places: body.into_iter().map(|(at, _, columns)| (at, columns)).collect(),
            };
        }
        Table {
            lessons: Vec::new(),
            by_member: true,
            places: Vec::new(),
        }
    }
}

impl Table {
    /// Its rows, in order.
    pub fn lessons(&self) -> &[Lesson] {
        &self.lessons
    }

    /// The members of `task` the table has no row of, leaving out the `exempt` sessions. The manager is matched by its
    /// position; every other member by its name, or by position alone in a table without the member column. A row
    /// with an empty member cell counts for no named member, and stands for one the task never named.
    pub fn owing<'t>(&self, task: &'t Task, exempt: &[&str]) -> Vec<Owing<'t>> {
        task.members
            .iter()
            .filter(|(session, _)| !exempt.contains(&session.as_str()))
            .map(|(session, role)| Owing {
                session,
                role,
                name: task.names.get(session).map_or("", String::as_str),
            })
            .filter(|owing| !self.wrote(owing))
            .collect()
    }

    /// Whether a row stands for `member` in its position.
    fn wrote(&self, member: &Owing<'_>) -> bool {
        self.lessons.iter().any(|row| {
            row.role == member.role && (member.role == MANAGER || !self.by_member || row.member == member.name)
        })
    }

    /// The text this table was parsed from with each mark in its row's curator cell. A row that does not exist or
    /// holds a mark is refused, and then none is set.
    pub fn marked(&self, text: &str, marks: &Marks) -> Result<String, LessonError> {
        let read = text.lines_with_ends();
        let mut lines: Vec<String> = read.iter().map(|(line, end)| format!("{line}{end}")).collect();
        for (n, mark) in &marks.0 {
            let n = *n;
            let lesson = match n {
                0 => None,
                n => self.lessons.get(n - 1),
            };
            let Some(lesson) = lesson else {
                return Err(LessonError::NoRow {
                    row: n,
                    rows: self.lessons.len(),
                });
            };
            if !lesson.curator.is_empty() {
                return Err(LessonError::Held {
                    row: n,
                    held: lesson.curator.clone(),
                });
            }
            let (at, columns) = &self.places[n - 1];
            let Some(cell) = columns.iter().position(|c| *c == Some(Column::Curator)).map(|c| c + 1) else {
                return Err(LessonError::NoCurator(n));
            };
            let (bare, end) = read[*at];
            let mut cells: Vec<String> = pipes(bare).into_iter().map(str::to_owned).collect();
            let missing = (cell + 2).saturating_sub(cells.len());
            let last = cells.len() - 1;
            cells.splice(last..last, std::iter::repeat_n(" ".to_owned(), missing));
            cells[cell] = format!(" {mark} ");
            lines[*at] = format!("{}{end}", cells.join("|"));
        }
        Ok(lines.concat())
    }
}

/// A member of a task its lessons table has no row of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owing<'t> {
    /// Its company session.
    pub session: &'t str,
    /// Its position on the task.
    pub role: &'t str,
    /// Its name on the staff; empty for a session the task never named, the manager's.
    pub name: &'t str,
}

impl fmt::Display for Owing<'_> {
    /// `<position> <name>`, as `co step` lists the rows still owed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(format!("{} {}", self.role, self.name).trim())
    }
}

impl fmt::Display for Mark {
    /// As the curator cell holds it, each `|` of its text escaped.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (word, text) = match self {
            Mark::Accepted(text) => ("accepted", text),
            Mark::Rejected(text) => ("rejected", text),
        };
        write!(f, "{word}: {}", pipes(text).join("\\|"))
    }
}

impl Marks {
    /// Each row's mark in `text`, one line per row; `targets` are the files of `knowledge/roles/` without their
    /// `.md`.
    pub fn parse<'t>(text: &str, targets: impl IntoIterator<Item = &'t str>) -> Result<Marks, LessonError> {
        let targets: Vec<&str> = targets.into_iter().collect();
        let mut read: Vec<(usize, Mark)> = Vec::new();
        for line in text
            .py_lines()
            .into_iter()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            let unmarked = || LessonError::Unmarked(line.to_owned());
            let found = MARK.captures(line).ok_or_else(unmarked)?;
            let (n, word, said) = (&found[1], &found[2], &found[3]);
            let n: usize = n.parse().map_err(|_| unmarked())?;
            if read.iter().any(|(m, _)| *m == n) {
                return Err(LessonError::Twice(n));
            }
            let mark = match word {
                "accepted" => {
                    let target = target(said).filter(|(name, _)| targets.contains(name));
                    let Some((name, end)) = target else {
                        let mut sorted = targets.clone();
                        sorted.sort_unstable();
                        return Err(LessonError::Target {
                            word: said.split_whitespace().next().unwrap_or_default().to_owned(),
                            targets: sorted.join(", "),
                            line: line.to_owned(),
                        });
                    };
                    Mark::Accepted(format!("{name}.md{}", &said[end..]))
                }
                _ => Mark::Rejected(said.to_owned()),
            };
            read.push((n, mark));
        }
        Ok(Marks(read))
    }

    /// Whether it holds no mark.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The rows it marks, in the order they were given.
    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().map(|(n, _)| *n)
    }
}

/// The file of `knowledge/roles/` an accepted mark names at its start, `developer` or `developer.md`, and where its
/// name ends: it ends the mark or stands before `,`, `;`, `:` or a space.
fn target(said: &str) -> Option<(&str, usize)> {
    let name_end = said
        .find(|c: char| !(c.is_ascii_lowercase() || c == '-'))
        .unwrap_or(said.len());
    if name_end == 0 {
        return None;
    }
    let ends = |at: usize| said[at..].chars().next().is_none_or(|c| ",;: ".contains(c));
    let end = match said[name_end..].starts_with(".md") && ends(name_end + 3) {
        true => name_end + 3,
        false if ends(name_end) => name_end,
        false => return None,
    };
    Some((&said[..name_end], end))
}
