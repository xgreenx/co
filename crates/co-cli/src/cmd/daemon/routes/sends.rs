//! The messages members send and what ends them.

use std::sync::Arc;

use co_messages::answer::Served;
use co_messages::awaited;
use co_messages::envelope::SendRoute;
use co_messages::files::Files;
use co_messages::members::KeptBlockers;
use co_messages::msg::answer_files::{AnswerFiles, NoteFiles, NoteFilesRoute};
use co_messages::msg::awaited::Following;
use co_messages::msg::moved::MoveRoute;
use co_messages::msg::notices::WatcherSends;
use co_messages::msg::press::judged::Judges;
use co_messages::msg::resolve::Resolving;
use co_messages::msg::taken::TakenRoute;
use co_messages::queue::{GateRoute, ResolveRoute};
use co_watch::calls::{CalledSends, HearRoute, SeatTakes, TakeRoute};
use co_watch::unbegun::MovesByHand;

use super::Handlers;
use crate::cmd::daemon::Daemon;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::managers::Managers;
use crate::cmd::daemon::present::Present;
use crate::cmd::daemon::taking::Taking;

impl Common<'_> {
    /// The handlers of a message sent, taken or resolved, of the lists of what is waited for, and of the notice
    /// of a failed update.
    pub fn sends(&self) -> Handlers {
        let Daemon { home, .. } = self.daemon;
        let state = home.state_dir(&self.daemon.id);
        let identify = &self.identify;
        let sending = self.sending();
        let files = AnswerFiles {
            files: Files::beside(&self.daemon.home.words_dir(&self.daemon.id)),
            judges: Judges {
                screens: self.screens.clone(),
                works: self.staff.clone(),
            },
        };
        let notes = NoteFiles {
            files: files.clone(),
            room: self.room.clone(),
        };
        let resolving = Resolving {
            sending: sending.clone(),
            files,
        };
        let following = Following {
            sending: sending.clone(),
            blockers: Arc::new(KeptBlockers {
                staff: self.staff.clone(),
                build: self.daemon.build.clone(),
            }),
        };
        let called = CalledSends {
            sending: sending.clone(),
            board: self.board.clone(),
        };
        let takes = SeatTakes {
            board: self.board.clone(),
            sends: WatcherSends {
                room: self.room.clone(),
                staff: self.staff.clone(),
                clock: self.clock.clone(),
                settings: self.daemon.settings.clone(),
            },
        };
        let by_hand = MovesByHand {
            sends: takes.sends.clone(),
            begun: self.begun.clone(),
            staff: self.staff.clone(),
            attendance: Present(self.daemon.standings(&self.room)),
        };
        vec![
            Arc::new(Taking {
                build: self.daemon.build.clone(),
                settings: self.daemon.settings.clone(),
                watched: self.daemon.parts.watched.clone(),
                calls: self.calls.clone(),
            }),
            Arc::new(Managers::of(&sending, home, &state)),
            Arc::new(Served::<SendRoute, _>::of(called, identify.clone())),
            Arc::new(self.board.clone()),
            Arc::new(Served::<TakeRoute, _>::of(takes.clone(), identify.clone())),
            Arc::new(Served::<HearRoute, _>::of(takes, identify.clone())),
            Arc::new(Served::<ResolveRoute, _>::of(resolving, identify.clone())),
            Arc::new(Served::<NoteFilesRoute, _>::of(notes, identify.clone())),
            Arc::new(Served::<TakenRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<MoveRoute, _>::of(by_hand, identify.clone())),
            Arc::new(Served::<GateRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<awaited::DoneRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<awaited::ListRoute, _>::of(sending, identify.clone())),
            Arc::new(Served::<awaited::BlockersRoute, _>::of(
                following.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::FollowRoute, _>::of(following, identify.clone())),
        ]
    }
}
