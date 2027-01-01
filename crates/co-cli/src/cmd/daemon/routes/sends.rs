//! The messages members send and what ends them.

use std::sync::Arc;

use co_messages::{
    answer::Served,
    awaited,
    envelope::SendRoute,
    members::KeptBlockers,
    msg::{
        answer_files::{
            AnswerFiles,
            NoteFiles,
            NoteFilesRoute,
        },
        awaited::OpenBlockers,
        notices::WatcherSends,
        press::judged::Judges,
        resolve::Resolving,
        taken::TakenRoute,
    },
    queue::{
        GateRoute,
        ResolveRoute,
    },
};
use co_watch::{
    calls::{
        CalledSends,
        HearRoute,
        LeaveRoute,
        ReadingRoute,
        SeatTakes,
        ServedTakes,
    },
    designdrafts::HandInRoute,
};

use super::Handlers;
use crate::cmd::daemon::{
    Daemon,
    common::Common,
    managers::Managers,
    taking::Taking,
};

impl Common<'_> {
    /// What gives the seats of the reviews, and tells who has one.
    pub fn seat_takes(&self) -> SeatTakes {
        SeatTakes {
            board: self.board.clone(),
            sends: WatcherSends {
                room: self.room.clone(),
                staff: self.staff.clone(),
                clock: self.clock.clone(),
                settings: self.daemon.settings.clone(),
            },
            news: self.calls.clone(),
            movers: Arc::new(self.merge_looks.clone()),
            staff: self.staff.clone(),
            store: Arc::clone(&self.daemon.store),
            idle: Arc::clone(&self.idle),
            exchange: self.next.clone(),
        }
    }

    /// The handlers of a message sent, taken or resolved, of the lists of what is waited for, and of the notice
    /// of a failed update.
    pub fn sends(&self) -> Handlers {
        let Daemon { home, .. } = self.daemon;
        let state = home.state_dir(&self.daemon.id);
        let identify = &self.identify;
        let sending = self.sending();
        let files = AnswerFiles {
            files: self.files(),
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
        let blockers = OpenBlockers(Arc::new(KeptBlockers {
            staff: self.staff.clone(),
            build: self.daemon.build.clone(),
        }));
        let called = CalledSends {
            sending: sending.clone(),
            board: self.board.clone(),
            news: self.calls.clone(),
            offers: self.next.clone(),
        };
        let takes = self.seat_takes();
        vec![
            Arc::new(Taking {
                build: self.daemon.build.clone(),
                settings: self.daemon.settings.clone(),
                parts: Arc::clone(&self.daemon.parts),
                hearers: vec![
                    Arc::new(self.calls.clone()),
                    Arc::new(self.merge_looks.clone()),
                    Arc::clone(&self.standings) as _,
                ],
            }),
            Arc::new(Managers::of(&sending, home, &state)),
            Arc::new(Served::<SendRoute, _>::of(called, identify.clone())),
            Arc::new(self.board.clone()),
            Arc::new(ServedTakes {
                takes: takes.clone(),
                identify: identify.clone(),
            }),
            Arc::new(Served::<LeaveRoute, _>::of(takes.clone(), identify.clone())),
            Arc::new(Served::<ReadingRoute, _>::of(
                takes.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<HearRoute, _>::of(takes, identify.clone())),
            Arc::new(Served::<HandInRoute, _>::of(
                Arc::clone(&self.drafts),
                identify.clone(),
            )),
            Arc::new(Served::<ResolveRoute, _>::of(resolving, identify.clone())),
            Arc::new(Served::<NoteFilesRoute, _>::of(notes, identify.clone())),
            Arc::new(Served::<TakenRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<GateRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::DoneRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::PutRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::ListRoute, _>::of(
                sending,
                identify.clone(),
            )),
            Arc::new(Served::<awaited::BlockersRoute, _>::of(
                blockers,
                identify.clone(),
            )),
        ]
    }
}
