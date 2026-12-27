//! The rows of plans that a wish names in its own words: `T-0001 A, B; its button T-0002 C1 to C3`.

use co_core::{
    DecisionId,
    TaskId,
};
use co_store::Row;

/// A row's name in a wish, and the row of that name where the task's plan has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    /// The task.
    pub(crate) task: TaskId,
    /// The row's id.
    pub(crate) id: String,
    /// Whether the plan has it.
    pub(crate) found: bool,
}

/// What stands between two row ids that name every row of the plan from one to the other.
const TO: &str = "to";

/// The tasks `cell` names.
pub(crate) fn tasks(cell: &str) -> impl Iterator<Item = TaskId> {
    let words = cell.split(|c: char| !(c.is_alphanumeric() || c == '-'));
    words.filter_map(|word| word.parse().ok())
}

/// The rows `cell` names, `plan` giving the rows of each task's plan. A word after a task counts where that plan has a
/// row of this id; a word that stands alone between two marks and starts like an id counts where it has none too.
pub(crate) fn named<'p>(cell: &str, plan: impl Fn(&TaskId) -> &'p [Row]) -> Vec<Named> {
    let mut found = Vec::new();
    let mut task: Option<TaskId> = None;
    let mut clause: Vec<&str> = Vec::new();
    let mut end = |task: &Option<TaskId>, clause: &mut Vec<&str>| {
        let words = std::mem::take(clause);
        if let Some(task) = task {
            let rows = plan(task);
            found.extend(Planned { task, rows }.of_clause(&words));
        }
    };
    for word in cell.split_whitespace() {
        if word.starts_with("https:") {
            end(&task, &mut clause);
            continue;
        }
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        match bare.parse::<TaskId>() {
            Ok(next) => {
                end(&task, &mut clause);
                task = Some(next);
            }
            Err(_) if !bare.is_empty() => clause.push(bare),
            Err(_) => {}
        }
        if word.ends_with([',', ';', ':']) {
            end(&task, &mut clause);
        }
    }
    end(&task, &mut clause);
    let mut once: Vec<Named> = Vec::new();
    for row in found {
        if !once.contains(&row) {
            once.push(row);
        }
    }
    once
}

/// The rows of a task's plan, which a wish names.
struct Planned<'p> {
    task: &'p TaskId,
    rows: &'p [Row],
}

impl Planned<'_> {
    /// Those that `words`, one clause, name.
    fn of_clause(&self, words: &[&str]) -> Vec<Named> {
        let ids: Vec<&str> = self.rows.iter().map(Row::id).collect();
        let place = |word: &str| ids.iter().position(|id| *id == word);
        let name = |id: &str| Named {
            task: self.task.clone(),
            id: id.to_owned(),
            found: place(id).is_some(),
        };
        match words {
            [only] if place(only).is_some() || like_an_id(only) => vec![name(only)],
            [first, TO, last] if like_an_id(first) && like_an_id(last) => {
                match (place(first), place(last)) {
                    (Some(first), Some(last)) if first <= last => {
                        ids[first..=last].iter().map(|id| name(id)).collect()
                    }
                    _ => vec![name(first), name(last)],
                }
            }
            _ => words
                .iter()
                .filter(|word| place(word).is_some())
                .map(|word| name(word))
                .collect(),
        }
    }
}

/// Whether `word` could be a row's id: a capital first, then letters, digits, `-` and `_`; a decision's id is none.
fn like_an_id(word: &str) -> bool {
    let decision = word.parse::<DecisionId>().is_ok();
    !decision
        && word.starts_with(char::is_uppercase)
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}
