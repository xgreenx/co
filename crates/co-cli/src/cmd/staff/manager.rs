//! What a manager reads at start and after each compaction: the two standing lines, what is open, and the owner's
//! decisions in force on the open tasks, as whole lines within one hook's output.

use co_core::{
    At,
    HookRoom,
    MANAGER,
    OneLine as _,
    Refusal,
    TaskId,
    company::OWNER,
};
use co_ledger::{
    Day,
    decisions::Ledger,
    needs::Question,
};
use co_messages::queue::Item;
use co_store::{
    raised::TaskQuestions,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Task,
        Tasks,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
};

use crate::cmd::staff::Stands;

/// What a manager reads.
pub(crate) struct ManagerCard<'c> {
    /// The manager's co command.
    co: &'c str,
    /// Its open items, one line each: its queue, the blocks it answers and what waits on the owner, the newest of each
    /// first.
    open: Section,
    /// The owner's decisions in force on the open tasks, one line each, the newest first.
    decisions: Section,
}

/// A heading and the lines under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Section {
    pub(crate) heading: String,
    pub(crate) lines: Vec<String>,
}

/// The lines of a section that fit, and how many did not.
pub(crate) struct Fitted {
    pub(crate) text: String,
    pub(crate) left_out: usize,
}

/// The card's last line: how many lines did not fit, and the command that prints them.
struct LeftOut<'c> {
    open: usize,
    decisions: usize,
    co: &'c str,
}

impl<'c> ManagerCard<'c> {
    /// The card over `store` for a manager of whom the daemon tells `stands`.
    pub(crate) fn of(
        store: &ReadStore,
        stands: &dyn Stands,
        co: &'c str,
    ) -> Result<ManagerCard<'c>, Refusal> {
        let every = store.tasks()?;
        let tasks: Vec<&Task> = every.iter().filter(|task| task.open()).collect();
        let mut open = match stands.items() {
            Ok(items) => items.iter().map(|item| Queued(item).to_string()).collect(),
            Err(why) => vec![format!("{why}; run `{co} msg inbox`")],
        };
        let ids: Vec<TaskId> = tasks
            .iter()
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = stands.questions(&ids).unwrap_or_else(|why| {
            open.push(format!(
                "whether a question holds a task is not known: {why}"
            ));
            TaskQuestions::default()
        });
        let mut blocks: Vec<(At, String)> = Vec::new();
        for task in &tasks {
            for raised in questions
                .holding(task)
                .iter()
                .filter(|raised| raised.to == MANAGER)
            {
                let what = raised.what().unwrap_or_default();
                blocks.push((raised.since, format!("{} {}: {what}", task.id, raised.id)));
            }
        }
        let asked = Question::open(store, &tasks)?
            .into_iter()
            .map(|ask| (ask.since, format!("{} {}", ask.task, ask.what)))
            .collect();
        for (who, mut waiting) in [("you", blocks), (&*OWNER, asked)] {
            waiting.sort_by_key(|(since, _)| Reverse(*since));
            open.extend(waiting.into_iter().map(|(since, what)| {
                let day = Day::from(Timestamp::from(since).utc_day());
                format!("{what} (waits on {who} since {day})")
            }));
        }
        let ids: BTreeSet<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        let decisions = Ledger::of(store)?
            .newest()
            .into_iter()
            .filter(|decision| {
                decision
                    .task
                    .as_deref()
                    .is_some_and(|task| ids.contains(task))
            })
            .map(|decision| {
                format!(
                    "{} {} {}",
                    decision.id,
                    decision.said.day(),
                    decision.settles
                )
            })
            .collect();
        Ok(ManagerCard {
            co,
            open: Section {
                heading: "Open items:".to_owned(),
                lines: open,
            },
            decisions: Section {
                heading: format!(
                    "{OWNER}'s decisions in force on the open tasks, newest first:"
                ),
                lines: decisions,
            },
        })
    }

    /// The card's text in `room`: open items take at most half of it, decisions the rest.
    pub(crate) fn text(&self, mut room: HookRoom) -> String {
        let co = self.co;
        let mut text = format!(
            "Before any question to {OWNER}, run `{co} recall <the question's own words>` and cite its hit, or `none`. \
             Record each decision {OWNER} takes with `{co} decision add` in the same turn.\n"
        );
        room.take(&text);
        let most = LeftOut {
            open: self.open.lines.len(),
            decisions: self.decisions.lines.len(),
            co,
        };
        room.take(&most.to_string());
        let open = self.open.fitted(room.half());
        room.take(&open.text);
        let decisions = self.decisions.fitted(room);
        let left_out = LeftOut {
            open: open.left_out,
            decisions: decisions.left_out,
            co,
        };
        text.push_str(&open.text);
        text.push_str(&decisions.text);
        text.push_str(&left_out.to_string());
        text
    }
}

impl Section {
    /// The heading and the first lines that fit `room`, each on one line; nothing where not even one fits below it.
    pub(crate) fn fitted(&self, mut room: HookRoom) -> Fitted {
        let mut text = format!("{}\n", self.heading);
        let mut fit = 0;
        // Without room for the heading none of its lines has any.
        let lines = room.take(&text).then_some(&self.lines);
        for line in lines.into_iter().flatten() {
            let line = format!("  {}\n", line.one_line());
            if !room.take(&line) {
                break;
            }
            text.push_str(&line);
            fit += 1;
        }
        Fitted {
            text: if fit > 0 { text } else { String::new() },
            left_out: self.lines.len() - fit,
        }
    }
}

impl fmt::Display for LeftOut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LeftOut {
            open,
            decisions,
            co,
        } = self;
        if open + decisions == 0 {
            return Ok(());
        }
        writeln!(
            f,
            "Left out: {open} open items and {decisions} decisions; `{co} staff card` prints every one."
        )
    }
}

/// One item of the manager's queue, as its card names it.
struct Queued<'i>(&'i Item);

impl fmt::Display for Queued<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Item::Ask { id, from, at, .. } => {
                write!(f, "{id} from {from} at {at} waits on your answer")
            }
            Item::Unread { id, from, at, .. } => {
                write!(f, "{id} from {from} at {at} is unread")
            }
            Item::Learned { task } => write!(f, "{task} waits on what you learned"),
        }
    }
}
