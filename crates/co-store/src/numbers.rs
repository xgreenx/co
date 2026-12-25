//! The number each open task holds, the same wherever and whenever it is worked out: the tasks' logs say when each
//! opened and closed, and their past does not change.

use std::collections::{BTreeMap, BTreeSet};

use co_core::At;

use crate::task::{Step, Task};

/// The number of each open task. Going through every task's openings and closings in the order of time, ids deciding a
/// tie, a task that opens takes the number it held before where that is free, else the lowest that no open task holds;
/// one that closes frees its own. No two open tasks share one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    open: BTreeMap<String, usize>,
}

/// A task that opens or closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Move {
    Opens,
    Closes,
}

impl Numbers {
    /// The numbers of `tasks`, the closed ones among them: they held numbers once.
    pub fn of<'a>(tasks: impl IntoIterator<Item = &'a Task>) -> Numbers {
        let mut moves: Vec<(At, &str, usize, Move)> = Vec::new();
        for task in tasks {
            let Some(created) = task.events.first() else {
                continue;
            };
            moves.push((created.at, &task.id, 0, Move::Opens));
            let mut open = true;
            for (at, stepped) in task.steps.iter().enumerate() {
                let closes = stepped.step == Step::Done;
                if closes == open {
                    open = !closes;
                    let moved = if closes { Move::Closes } else { Move::Opens };
                    moves.push((stepped.at, &task.id, at + 1, moved));
                }
            }
        }
        moves.sort_unstable();
        let mut held = BTreeSet::new();
        let mut last: BTreeMap<&str, usize> = BTreeMap::new();
        let mut open: BTreeMap<String, usize> = BTreeMap::new();
        for (_, id, _, moved) in moves {
            match moved {
                Move::Opens => {
                    let before = last.get(id).copied().filter(|number| !held.contains(number));
                    let number = before.unwrap_or_else(|| {
                        let mut free = 0;
                        while held.contains(&free) {
                            free += 1;
                        }
                        free
                    });
                    held.insert(number);
                    last.insert(id, number);
                    open.insert(id.to_owned(), number);
                }
                Move::Closes => {
                    if let Some(number) = open.remove(id) {
                        held.remove(&number);
                    }
                }
            }
        }
        Numbers { open }
    }

    /// The number of the open task `id`; none for one that is closed or unknown.
    pub fn number(&self, id: &str) -> Option<usize> {
        self.open.get(id).copied()
    }
}
