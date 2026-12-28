//! The daemon's routes: each one's handler, all over one room, one read of the staff and one clock.

mod company;
mod docker;
mod events;
mod mail;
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
use co_disk::RunLog;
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
    disk::{
        DiskLooker,
        DiskLooks,
    },
    tasks::OpenTasks,
};
use co_watch::hook::Misses;

use super::{
    common::Common,
    pressing::{
        PressNews,
        Takes,
        Tended,
    },
    removable::LockedPaths,
};
use crate::cmd::slack::{
    members::Members,
    released::ReleasedTasks,
    shelf::{
        ShelfSources,
        ToldPages,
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
        ShelfSources {
            copies: Mirrors {
                folder: self.daemon.home.slack_sources(),
                source: Source::github(FetchLogin::Nobody),
            },
            github: self.github.clone(),
            pages: vec![Arc::new(told), self.versions.clone()],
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
        }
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

    /// The machine's disk: one for the page's look, for the press that deletes and for a run without a press, so that no
    /// two of them go on at once.
    pub(crate) fn disk(&self) -> DiskLooks {
        self.disk.get_or_init(|| self.looks()).clone()
    }

    fn looks(&self) -> DiskLooks {
        DiskLooks::of(DiskLooker {
            build: self.daemon.build.clone(),
            home: self.daemon.home.path().to_owned(),
            runner: Arc::new(System::default()),
            clock: self.clock.clone(),
            room: self.room.clone(),
            store: Arc::clone(self.daemon.store.reading()),
            log: self
                .daemon
                .home
                .state_dir(&self.daemon.id)
                .join(RunLog::FILE),
            screens: self.screens.clone(),
            docker: self.docker(),
            closes: Arc::new(LockedPaths {
                build: self.daemon.build.clone(),
                home: self.daemon.home.path().to_owned(),
            }),
        })
    }

    /// The machine that Docker runs in, for the owner's page.
    fn docker(&self) -> Option<Arc<dyn OwnersMachine>> {
        let desk = self.docker.clone();
        desk.map(|desk| Arc::new(desk) as Arc<dyn OwnersMachine>)
    }

    /// The server of every route: the messages', the company's views', GitHub's events', which tells `arrived` of
    /// each, the listener's word of missed ones, which goes to `missing`, and the tally's; and the presses that its
    /// daemon goes on with.
    pub fn server(
        &self,
        arrived: SyncSender<()>,
        missing: SyncSender<()>,
        chat: Option<Members>,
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
        let disk = self.disk();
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
                disk: Arc::new(disk.clone()),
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
        beside.extend([waits.clone() as _, Arc::new(disk.clone()) as _]);
        let mut handlers = self.events(arrived, Arc::new(news), buttons, beside)?;
        handlers.extend(streamed.handlers);
        handlers.extend(
            desk.map(|desk| desk.handlers(&self.identify))
                .unwrap_or_default(),
        );
        handlers.extend(challenges);
        handlers.extend(
            chat.map(|chat| chat.handlers(&self.identify))
                .unwrap_or_default(),
        );
        handlers.push(Arc::new(Misses {
            missing,
            carry: self.carry.clone(),
        }));
        for group in [
            self.company(),
            self.docker_holds(),
            self.mail(),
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
        handlers.push(Arc::new(disk));
        handlers.push(self.tally.clone());
        let server = Server::of(handlers, Limits::DAEMON)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        Ok((server, takes.map(|takes| Tended { takes, heard })))
    }
}
