//! The page's views of the tasks.

use std::sync::Arc;

use co_messages::msg::buttons::KeptButtons;
use co_page::deploys::TaskDeploys;
use co_page::history::TaskHistory;
use co_page::mail::Unread;
use co_page::rows::TaskPlan;
use co_page::steps::TaskSteps;
use co_page::talk::TaskTalk;
use co_page::waits::OwnerWaits;
use co_page::wishes::WishList;
use co_staff::staff::Standings;

use super::Handlers;
use crate::cmd::daemon::Daemon;
use crate::cmd::daemon::common::Common;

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
        let wishes = WishList {
            questions: self.room.clone(),
            build: self.daemon.build.clone(),
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        vec![
            Arc::new(deploys),
            Arc::new(steps),
            Arc::new(wishes),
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
