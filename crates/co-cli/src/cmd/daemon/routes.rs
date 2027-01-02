//! The daemon's routes: each one's handler, all over one room, one read of the staff and one clock.

mod cargo;
mod checks;
mod company;
mod coworkers;
mod disk;
mod docker;
mod events;
mod mail;
mod memory;
mod merges;
mod orders;
mod prompts;
mod questions;
mod sends;
mod sign_in;
mod tasks;
mod work;

use std::sync::{
    Arc,
    Mutex,
    mpsc::SyncSender,
};

use co_core::{
    Env,
    Refusal,
    System,
    daemon::Handler,
};
use co_docker::OwnersMachine;
use co_github::{
    FetchLogin,
    Gh,
    Mirrors,
    Source,
};
use co_messages::{
    door::SignInDesk,
    msg::{
        buttons::KeptButtons,
        press::{
            judged::Judges,
            routes::{
                Challenges,
                Presses,
            },
            words_alone::WordsAlone,
        },
    },
    server::{
        Limits,
        Server,
    },
    word::{
        WordMail,
        WorkNotices,
    },
};
use co_page::{
    link::Sizes,
    tasks::OpenTasks,
};
use co_store::board::TellsCarried;
use co_watch::hook::Misses;

use super::{
    common::Common,
    pressing::{
        PressNews,
        Takes,
        Tended,
    },
};
use crate::cmd::{
    doers::FetchesAs as _,
    slack::{
        released::ReleasedTasks,
        shelf::{
            ShelfSources,
            ToldPages,
        },
        site::Sites,
    },
};

/// Handlers of the server's routes.
type Handlers = Vec<Arc<dyn Handler>>;

impl Common<'_> {
    /// What the company's application in Slack answers from.
    pub fn slack_sources(&self) -> ShelfSources<Gh> {
        let told = ToldPages {
            env: Env::current(),
            main: self.daemon.main.clone(),
        };
        let copies = Mirrors {
            folder: self.daemon.home.slack_sources(),
            source: Source::github(FetchLogin::Nobody),
            forks: Arc::default(),
        };
        let login = self.daemon.build.fetches_as();
        ShelfSources {
            signed: Mirrors {
                source: self.daemon.serves.source(login, &self.daemon.home),
                ..copies.clone()
            },
            copies,
            sites: Sites {
                env: Env::current(),
                runner: Arc::new(System::default()),
            },
            github: self.github.clone(),
            pages: vec![Arc::new(told)],
        }
    }

    /// The tasks it may tell of to whoever gives tasks.
    pub fn released(&self) -> ReleasedTasks {
        ReleasedTasks(self.open_tasks())
    }

    /// The open tasks, as the owner's page shows them.
    fn open_tasks(&self) -> OpenTasks {
        OpenTasks {
            questions: self.room.clone(),
            store: Arc::clone(self.daemon.store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
            written: Arc::clone(&self.written),
            ledger: Arc::clone(&self.ledger),
            sizes: self.sizes(),
            movers: Arc::new(self.merge_looks.clone()),
            carried: self.tells_carried(),
        }
    }

    /// How much the open requests change.
    fn sizes(&self) -> Arc<dyn Sizes> {
        Arc::new(events::LastChecks(self.checks.clone()))
    }

    /// Which verdicts of earlier commits count and which reviews the open requests need, as they stand at each ask.
    pub(crate) fn tells_carried(&self) -> Box<TellsCarried> {
        self.standings.turns(&self.daemon.settings)
    }

    /// What carries out the owner's words and sends them to who reads them; `wakes` tells what tends to them.
    pub fn word_mail(&self, wakes: SyncSender<()>) -> WordMail {
        WordMail {
            store: Arc::clone(&self.daemon.store),
            words: Arc::clone(&self.words),
            room: Arc::clone(&self.room),
            staff: self.staff.clone(),
            settings: self.daemon.settings.clone(),
            notices: WorkNotices {
                room: Arc::clone(&self.room),
                staff: self.staff.clone(),
                clock: self.clock.clone(),
                turn: Mutex::default(),
            },
            questions: self.questioning(),
            clock: self.clock.clone(),
            wakes,
        }
    }

    /// The machine that Docker runs in, for the owner's page.
    fn docker(&self) -> Option<Arc<dyn OwnersMachine>> {
        let desk = self.docker.clone();
        desk.map(|desk| Arc::new(desk) as Arc<dyn OwnersMachine>)
    }

    /// The server of every route: the messages', the company's views', GitHub's events', which tells `arrived` of
    /// each, the listener's word of missed ones, which goes to `missing` and `arrived`, the tally's and those of the
    /// `chat`; and the presses that its daemon goes on with.
    pub fn server(
        &self,
        arrived: SyncSender<()>,
        missing: SyncSender<()>,
        chat: Vec<Arc<dyn Handler>>,
    ) -> Result<(Server, Option<Tended>), Refusal> {
        let (news, heard) = PressNews::of(Arc::clone(&self.room));
        let judges = Judges {
            screens: self.screens.clone(),
            works: self.staff.clone(),
        };
        let desk = self.sign_in();
        let door = desk.as_ref().map(SignInDesk::page);
        let challenges =
            door.map(|door| Arc::new(Challenges(Arc::clone(door))) as Arc<dyn Handler>);
        let pressing = self.daemon.buttons(
            (&self.room, &self.standings),
            &self.github,
            self.staff.clone(),
        );
        let words = Arc::new(self.word_mail(news.wakes()));
        let takes = match (pressing, door) {
            (Some(pressing), door) => Some(Takes::All(Presses {
                door: door.map(Arc::clone),
                buttons: Arc::new(KeptButtons::of(pressing.clone())),
                pressing,
                words,
                seen: self.seen.clone(),
                disk: Arc::new(self.disk.clone()),
                docker: self.docker(),
                judges,
            })),
            (None, Some(door)) if self.daemon.is_copy() => {
                Some(Takes::Words(WordsAlone {
                    door: Arc::clone(door),
                    words,
                    seen: self.seen.clone(),
                    judges,
                }))
            }
            (None, _) => None,
        };
        let buttons = takes.as_ref().and_then(Takes::buttons);
        let waits = Arc::new(self.waits(buttons.clone()));
        let streamed = self.streamed();
        let mut beside = streamed.sources;
        beside.extend([waits.clone() as _, Arc::new(self.disk.clone()) as _]);
        let mut handlers =
            self.events(arrived.clone(), Arc::new(news), buttons, beside)?;
        handlers.extend(streamed.handlers);
        handlers.extend(
            desk.map(|desk| desk.handlers(&self.identify))
                .unwrap_or_default(),
        );
        handlers.extend(challenges);
        handlers.extend(chat);
        handlers.push(Arc::new(Misses {
            missing,
            arrived,
            carry: self.carry.clone(),
            checks: Arc::clone(&self.checks),
        }));
        for group in [
            self.cargo(),
            self.checks_counted(),
            self.company(),
            self.replies(),
            self.disk_frees(),
            self.docker_holds(),
            self.mail(),
            self.memory()?,
            self.merges(),
            self.orders(),
            self.prompts(),
            self.questions(),
            self.sends(),
            self.tasks(waits),
            self.work(),
        ] {
            handlers.extend(group);
        }
        handlers.extend(takes.clone().map(Takes::handlers).unwrap_or_default());
        handlers.push(Arc::new(self.disk.clone()));
        handlers.push(self.tally.clone());
        let server = Server::of(handlers, Limits::DAEMON)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        Ok((server, takes.map(|takes| Tended { takes, heard })))
    }
}
