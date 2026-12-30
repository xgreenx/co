use std::sync::Arc;

use co_core::{
    Env,
    Refusal,
};
use co_watch::conversations::exchange::Exchange;

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        exchanging::{
            ChatProcesses,
            LiveChats,
        },
        opening::{
            Reader,
            TakesReviews,
        },
        serves::Serves,
    },
    hook::NOTED,
};

impl Starting<'_> {
    /// Starts [`Exchange`], for the company's daemon alone: it ends the processes of members' chats.
    pub(crate) fn exchange(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            github,
            hearing,
            next_heard,
            board,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        self.start(Exchange {
            store: Arc::clone(&daemon.store),
            home: daemon.home.clone(),
            id: daemon.id.clone(),
            build: daemon.build.clone(),
            chats: LiveChats {
                board: board.clone(),
                looks: daemon.looks(room, github, Arc::clone(staff) as _),
                processes: ChatProcesses {
                    hearing: Arc::clone(hearing),
                    home: daemon.home.clone(),
                },
            },
            opens: Box::new(TakesReviews {
                seats: self.common.seat_takes(),
                runs: self.common.runs_told(),
                reader: Reader {
                    store: Arc::clone(&daemon.store),
                    build: daemon.build.clone(),
                    env: Env::current(),
                },
                seat: self.common.own_seat.clone(),
                home: daemon.home.clone(),
            }),
            noted: NOTED.to_vec(),
            rung: next_heard.clone(),
            waits: false,
            ends: None,
        })
    }
}
