use std::sync::Arc;

use co_core::{
    Env,
    Refusal,
    SessionRecords,
    System,
};
use co_watch::conversations::{
    exchange::Exchange,
    stirs::Stirs,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        copies::CopyUse,
        exchanging::{
            ChatProcesses,
            LiveChats,
        },
        opening::{
            ClaudeCount,
            Reader,
            TakesReviews,
            WithRules,
            WithSize,
        },
        ringer::OwnRinger,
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
            next,
            next_heard,
            board,
            ringer,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        let records = SessionRecords(daemon.home.claude_sessions());
        let rings = next.clone();
        let stirs = Stirs::of(records, move || rings.ring()).map_err(|error| {
            Refusal::new(format!(
                "co daemon: nothing tells of a chat's rest: {error}"
            ))
        })?;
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
                stirs,
                ringer: ringer.as_ref().map(OwnRinger::live),
            },
            opens: Box::new(WithSize {
                counts: ClaudeCount {
                    runner: System::default(),
                    env: Env::current(),
                },
                store: Arc::clone(&daemon.store),
                build: daemon.build.clone(),
                home: daemon.home.clone(),
                opens: WithRules {
                    store: Arc::clone(&daemon.store),
                    build: daemon.build.clone(),
                    home: daemon.home.clone(),
                    opens: TakesReviews {
                        seats: self.common.seat_takes(),
                        runs: self.common.runs_told(),
                        reader: Reader {
                            store: Arc::clone(&daemon.store),
                            build: daemon.build.clone(),
                            env: Env::current(),
                            copies: daemon.mirrors(CopyUse::Callers),
                        },
                        seat: self.common.own_seat.clone(),
                    },
                },
            }),
            noted: NOTED.to_vec(),
            rung: next_heard.clone(),
            waits: false,
            looks_at: None,
        })
    }
}
