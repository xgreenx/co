//! The page's views of the tasks.

use std::sync::Arc;

use co_messages::msg::buttons::KeptButtons;
use co_page::{
    deploys::TaskDeploys,
    history::TaskHistory,
    mail::Unread,
    rows::TaskPlan,
    steps::TaskSteps,
    talk::TaskTalk,
    waits::OwnerWaits,
    wishes::WishList,
};
use co_staff::staff::Standings;

use super::Handlers;
use crate::cmd::daemon::{
    Daemon,
    common::Common,
};

impl Common<'_> {
    /// What waits for the owner, which says where `buttons` stand.
    pub fn waits(&self, buttons: Option<Arc<KeptButtons>>) -> OwnerWaits {
        OwnerWaits {
            ledger: Arc::clone(&self.ledger),
            room: self.room.clone(),
            words: self.words.clone(),
            buttons,
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            clock: self.clock.clone(),
            build: self.daemon.build.clone(),
        }
    }

    /// The owner's wishes, with the state of the rows that make them.
    pub fn wishes(&self) -> WishList {
        WishList {
            questions: self.room.clone(),
            build: self.daemon.build.clone(),
            store: Arc::clone(self.daemon.store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        }
    }

    /// The handlers of the tasks, their rows, talk and history, and of what `waits` for the owner.
    pub fn tasks(&self, waits: Arc<OwnerWaits>) -> Handlers {
        let Daemon { store, .. } = self.daemon;
        let open = self.open_tasks();
        let rows = TaskPlan {
            questions: self.room.clone(),
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        let talk = Arc::new(self.talk());
        let unread = Unread {
            talk: Arc::clone(&talk),
            seen: Arc::clone(&self.seen),
        };
        let history = TaskHistory {
            ledger: Arc::clone(&self.ledger),
            room: self.room.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let deploys = TaskDeploys {
            underway: self.underway.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        let steps = TaskSteps {
            questions: self.room.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        vec![
            Arc::new(deploys),
            Arc::new(steps),
            Arc::new(rows),
            Arc::new(open),
            waits,
            talk,
            Arc::new(unread),
            Arc::new(history),
        ]
    }

    /// What was said about each task.
    pub fn talk(&self) -> TaskTalk<Standings> {
        TaskTalk {
            store: Arc::clone(self.daemon.store.reading()),
            ledger: Arc::clone(&self.ledger),
            words: self.words.clone(),
            room: self.room.clone(),
            staff: self.staff.clone(),
            at_work: self.daemon.standings(&self.room),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
            clock: self.clock.clone(),
        }
    }
}
