//! An item a manager adds to the owner's list: a question of its task where only the owner's word ends it.

use co_core::Refusal;
use co_core::details::{Belongs, Draft, Hold};
use co_store::task::Tasks as _;

use super::Questioning;
use crate::answer::{self, Answer};
use crate::awaited::{Add, AddRoute, Item};
use crate::question::{About, AskRoute, Asking, Placed, Whom};

impl Add {
    /// It as a question of its task, which each member and each row of that task it holds up waits for. None for an item
    /// of no task, and for one its link or its button ends.
    fn question(&self) -> Result<Option<Asking>, Refusal> {
        let (Some(Belongs::Task(task)), None, None) = (&self.details.task, &self.link, &self.button) else {
            return Ok(None);
        };
        let held = self.details.holds.iter().flatten();
        let needs = held.filter_map(|hold| match hold {
            Hold::Member(name) => Some(Ok(Whom::Member(name.clone()))),
            Hold::Row { task: of, row } if of == task => Some(row.parse().map(Whom::Row)),
            Hold::Row { .. } | Hold::Wait(_) => None,
        });
        let needs = needs
            .collect::<Result<_, _>>()
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(Some(Asking {
            about: About {
                task: task.clone(),
                row: None,
            },
            what: self.what.clone(),
            why: self.details.why.clone().unwrap_or_default(),
            choices: self.details.choices.clone().unwrap_or_default(),
            recommend: Some(self.recommend.clone()),
            because: self.details.because.clone(),
            topic: None,
            kept_by: None,
            needs,
            told: Vec::new(),
            owner: Some(Box::new(Draft {
                choices: None,
                ..self.details.clone()
            })),
            blocks: false,
        }))
    }
}

impl Answer<AddRoute> for Questioning {
    /// Puts the item on the list for a manager: as a question of its task while that is open, else as an item alone.
    fn answer(&self, by: &answer::Asking, add: Add) -> Result<Item, Refusal> {
        self.sending.managers_alone(by)?;
        let asking = add.question()?.filter(|asking| {
            self.store
                .load(asking.about.task.as_str())
                .is_ok_and(|task| task.open())
        });
        let Some(asking) = asking else {
            return Answer::<AddRoute>::answer(&self.sending, by, add);
        };
        // Names every detail it lacks at once.
        add.details.over(None, &add.recommend)?;
        let Placed { id, item, .. } = Answer::<AskRoute>::answer(self, by, asking)?;
        let listed = self
            .sending
            .room
            .read(|mailroom| mailroom.items().find(|listed| Some(listed.n) == item));
        listed.ok_or_else(|| Refusal::new(format!("{id} is asked, and the owner's list does not show it yet")))
    }
}
