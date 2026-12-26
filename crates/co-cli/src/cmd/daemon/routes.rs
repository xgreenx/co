//! The daemon's routes: each one's handler, all over one room, one read of the staff and one clock.

use std::collections::BTreeMap;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use super::fresh::Freshness;
use super::moving::Moving;
use super::news::News;
use super::own_runs::OwnRuns;
use super::passing::Passing;
use super::pieces::Pieces;
use super::rests::Rests;
use super::states::States;
use co_core::daemon::Handler;
use co_core::{
    At, Build, Clock, Env, LauncherRoots, PullRequestRef, Refusal, SessionRecords, StaffLimits, System, SystemClock,
};
use co_disk::RunLog;
use co_docker::OwnersMachine;
use co_github::{FetchLogin, Gh, KeptCarry, Mirrors, Source};
use co_ledger::Projects;
use co_ledger::decisions::KeptLedger;
use co_ledger::notes::Showings;
use co_messages::answer::{Identify, Served};
use co_messages::awaited;
use co_messages::door::{Company as SignInCompany, DoorNews, Passkeys, Providers, SignInDesk, SignIns, Turns};
use co_messages::envelope::{
    EndedRoute, FindRoute, HeldRoute, InboxRoute, PostRoute, PromptRoute, ReadRoute, SendRoute, ShowRoute, StandsRoute,
    WaitRoute,
};
use co_messages::files::Files;
use co_messages::members::{KeptBlockers, KeptStaff, Walk};
use co_messages::messages::room::Room;
use co_messages::msg::answer_files::{AnswerFiles, NoteFiles, NoteFilesRoute};
use co_messages::msg::awaited::Following;
use co_messages::msg::begun::Begun;
use co_messages::msg::buttons::KeptButtons;
use co_messages::msg::decisions::{DecisionsRoute, StoreDecisions};
use co_messages::msg::delivered::Deliveries;
use co_messages::msg::due::Ringing;
use co_messages::msg::held::HoldNotices;
use co_messages::msg::notices::{WakeNotices, WatcherSends};
use co_messages::msg::press::judged::Judges;
use co_messages::msg::press::routes::{Challenges, Presses};
use co_messages::msg::press::words_alone::WordsAlone;
use co_messages::msg::prompt::Prompting;
use co_messages::msg::question::{Deciding, Questioning};
use co_messages::msg::reads::Reading;
use co_messages::msg::resolve::Resolving;
use co_messages::msg::stands::Standing;
use co_messages::msg::taken::TakenRoute;
use co_messages::msg::traffic::Carried;
use co_messages::msg::wait::{LOOK, Wait};
use co_messages::question;
use co_messages::queue::{
    GateRoute, HoldRoute, HoldsRoute, LastMergeLinesRoute, MergeLinesRoute, OpenRoute, ResolveRoute, SelfMergeRoute,
    SelfMergeSwitchRoute, SelfMergesRoute, UnholdRoute,
};
use co_messages::send::Sending;
use co_messages::server::{Limits, Server};
use co_messages::underway::Underway;
use co_messages::word::{self, WordMail, Words, WorkNotices};
use co_page::day::Days;
use co_page::decisions::EveryDecision;
use co_page::deploys::TaskDeploys;
use co_page::disk::{DiskLooker, DiskLooks};
use co_page::follow::Follows;
use co_page::history::TaskHistory;
use co_page::look::Looks;
use co_page::mail::Unread;
use co_page::members::Crews;
use co_page::merges::{ListedTitles, RequestMerges, Titles};
use co_page::notes::LiveNotes;
use co_page::roles::{Commits, RoleSetups};
use co_page::rows::TaskPlan;
use co_page::runs::{KnownChecks, RecentRuns, RunQueue, ToldChecks};
use co_page::seen::Seen;
use co_page::steps::TaskSteps;
use co_page::stumble::Stumbles;
use co_page::switches::Switched;
use co_page::table::WorkTable;
use co_page::talk::TaskTalk;
use co_page::tasks::OpenTasks;
use co_page::waits::OwnerWaits;
use co_page::wishes::WishList;
use co_page::written::Written;
use co_review::company::CompanyError;
use co_review::decided::Holdings as _;
use co_review::state::StateRoute;
use co_run::Runs;
use co_shown::{Line, PageFile, Site};
use co_staff::staff::Standings;
use co_store::board::Boards;
use co_store::publish::LOG;
use co_store::queue::Queues;
use co_store::roster::Callers;
use co_usage::Tally;
use co_watch::calls::{CallBoard, CallNews, CalledSends};
use co_watch::conflicts::ConflictNews;
use co_watch::conflicts::given::{GivenRoute, Givens};
use co_watch::deploys::RunNews;
use co_watch::dockerkeep::DockerDesk;
use co_watch::duty::Records;
use co_watch::headchecks::HeadChecks;
use co_watch::hook::{Arrivals, GitHubSettlements, Misses};
use co_watch::next::{NextRoute, Nexts};
use co_watch::offers::OfferNews;
use co_watch::prs::{Hears, Prs};
use co_watch::stages::StageReads;
use co_watch::standings::{OpenRequests, RequestSources};
use co_watch::unnamed::StoreScreens;
use co_watch::versions::Versions;

use crate::cmd::page::secret::PageSecretAt;
use crate::main_head::MainSettings;
use crate::provenance::Provenance;

use super::deciding::LedgerDecides;
use super::hearing::StoreHearing;
use super::managers::Managers;
use super::now::Now;
use super::present::{AtLimits, Present, RestingAtLimits};
use super::pressing::{PressNews, Takes, Tended};
use super::{BUILD, Daemon, MIRRORS};
use crate::cmd::msg::ring::Machine;
use crate::cmd::pages::{KeptPages, TellsOrders, TellsPages};
use crate::cmd::slack::members::Members;
use crate::cmd::slack::released::ReleasedTasks;
use crate::cmd::slack::shelf::{ShelfSources, ToldPages};

/// The titles that the board's kept requests hold.
struct OwnTitles(Arc<Prs<Gh>>);

impl Titles for OwnTitles {
    fn titles(&self, prs: &[PullRequestRef]) -> Result<BTreeMap<PullRequestRef, Line>, Refusal> {
        self.0.own_titles(prs)
    }
}

/// The checks that the daemon's own reads of GitHub last told of.
struct LastChecks(Arc<HeadChecks<Gh>>);

impl KnownChecks for LastChecks {
    fn told(&self, since: At) -> Vec<ToldChecks> {
        let told = self.0.told(since.into()).into_iter();
        told.map(|(pr, ci, read)| ToldChecks {
            pr,
            ci,
            read: read.into(),
        })
        .collect()
    }
}

/// Handlers of the server's routes.
type Handlers = Vec<Arc<dyn Handler>>;

/// What the handlers of a daemon's routes share.
pub struct Routes<'d> {
    daemon: &'d Daemon,
    room: Arc<Room>,
    staff: Arc<KeptStaff>,
    github: Arc<Gh>,
    clock: Arc<SystemClock>,
    /// The judgements of members' stops.
    hearing: Arc<StoreHearing>,
    limits: Arc<StaffLimits>,
    /// What the routes have read of GitHub to tell which earlier verdicts count.
    carry: Arc<KeptCarry>,
    /// The judge of what the owner's page shows.
    screens: Arc<StoreScreens>,
    /// Which asks their members have begun.
    begun: Arc<Begun>,
    /// The owner's words from the page.
    words: Arc<Words>,
    /// How far the owner read the talk of each task.
    seen: Arc<Seen>,
    /// What the routes hear for the duties and show of theirs.
    followed: Followed,
    /// The pinned versions.
    versions: Arc<Versions<Gh>>,
    /// Who wrote to whom, as the page shows it.
    carried: Arc<Carried>,
    /// What GitHub last told of the open requests.
    standings: Arc<OpenRequests>,
}

/// What the routes hear for the duties that follow GitHub, and show of theirs.
pub struct Followed {
    /// What hears of the runs of the workflows that deploy something.
    pub runs: Arc<RunNews>,
    /// Those that go on.
    pub underway: Arc<Underway>,
    /// What hears of a push to a base and of a pull request.
    pub conflicts: Arc<ConflictNews>,
    /// What hears of a pull request with a merge line.
    pub offers: OfferNews,
    /// The same for the lines that merge by themselves: each duty takes what it hears.
    pub merges: OfferNews,
    /// What hears of the requests whose reviewers are called.
    pub calls: CallNews,
    /// Their open seats, by which an ask by hand is refused.
    pub board: CallBoard,
    /// Where members ask for Docker's machine; none where no settings describe one.
    pub docker: Option<DockerDesk>,
}

impl<'d> Routes<'d> {
    /// The routes of `daemon` over `room`, reading the members through `staff` and judging what the page shows by
    /// `screens`.
    pub fn of(
        daemon: &'d Daemon,
        room: Arc<Room>,
        staff: Arc<KeptStaff>,
        screens: Arc<StoreScreens>,
        followed: Followed,
    ) -> Result<Routes<'d>, Refusal> {
        let clock = Arc::new(SystemClock);
        let hearing = StoreHearing::of(&daemon.home, Arc::clone(&staff), clock.clone()).keeping(daemon.saved_reads());
        let github = daemon.github();
        let limits = Arc::new(daemon.limits()?);
        let folder = daemon.home.words_dir(&daemon.id);
        let seen = Seen::open(&folder, Arc::clone(&room), clock.clone());
        let words = Words::open(
            &folder,
            Arc::new(Now {
                room: Arc::clone(&room),
                staff: Arc::clone(&staff),
                limits: Arc::clone(&limits),
                build: daemon.build.clone(),
            }),
            daemon.config.approvals.clone(),
            clock.clone(),
        );
        let versions = Versions::of(
            Build::at(daemon.main.join(BUILD)),
            github.clone(),
            screens.clone(),
            clock.clone(),
        );
        let carried = Carried {
            room: Arc::clone(&room),
            staff: staff.clone(),
            works: staff.clone(),
            screens: screens.clone(),
            clock: clock.clone(),
            judged: Mutex::default(),
        };
        Ok(Routes {
            versions: Arc::new(versions),
            carried: Arc::new(carried),
            standings: Arc::new(OpenRequests::of(Arc::clone(&room))),
            words: Arc::new(words),
            seen: Arc::new(seen),
            room,
            staff,
            carry: Arc::clone(&daemon.carry),
            github,
            clock,
            hearing: Arc::new(hearing),
            limits,
            screens,
            begun: Arc::default(),
            followed,
            daemon,
        })
    }

    /// The owner's words.
    pub fn words(&self) -> Arc<Words> {
        Arc::clone(&self.words)
    }

    /// The judgements of members' stops the handlers ask.
    pub fn hearing(&self) -> Arc<StoreHearing> {
        Arc::clone(&self.hearing)
    }

    /// The company as it stands, for what somebody names in it.
    pub fn now(&self) -> Now {
        Now {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.staff),
            limits: Arc::clone(&self.limits),
            build: self.daemon.build.clone(),
        }
    }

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
            written: Written::default(),
        }
    }

    /// Which asks their members have begun, as each tool call's `msg.post` marks them.
    pub fn begun(&self) -> Arc<Begun> {
        Arc::clone(&self.begun)
    }

    /// What answers on the tasks' questions, by the members and by the owner.
    pub fn questioning(&self) -> Questioning {
        let decides = LedgerDecides {
            store: Arc::clone(&self.daemon.store),
            config: self.daemon.config.clone(),
            build: self.daemon.build.clone(),
        };
        Questioning {
            sending: self.sending(),
            store: Arc::clone(self.daemon.store.reading()),
            routing: self.daemon.config.routing.clone(),
            build: self.daemon.build.clone(),
            deciding: Arc::new(Deciding::by(Arc::new(decides), Arc::clone(&self.words))),
        }
    }

    /// What sends the members' messages.
    pub fn sending(&self) -> Sending {
        Sending {
            room: self.room.clone(),
            staff: self.staff.clone(),
            secrets: Arc::new(self.daemon.config.approvals.clone()),
            settlements: Arc::new(GitHubSettlements(self.github.clone())),
            hearing: self.hearing.clone(),
            clock: self.clock.clone(),
            limits: self.limits.clone(),
            roles: Arc::new(self.daemon.config.roles.clone()),
        }
    }

    /// What carries out the owner's words and sends them to who reads them; `wakes` tells what tends to them.
    pub fn word_mail(&self, wakes: SyncSender<()>) -> WordMail {
        WordMail {
            store: Arc::clone(&self.daemon.store),
            words: Arc::clone(&self.words),
            room: Arc::clone(&self.room),
            staff: self.staff.clone(),
            limits: Arc::clone(&self.limits),
            notices: WorkNotices {
                room: Arc::clone(&self.room),
                staff: self.staff.clone(),
                clock: self.clock.clone(),
                turn: Mutex::default(),
            },
            questions: self.questioning(),
            routing: self.daemon.config.routing.clone(),
            clock: self.clock.clone(),
            wakes,
        }
    }

    /// The machine's disk: one for the page's look and for the press that deletes, so that both go by the same look.
    fn disk(&self) -> DiskLooks {
        DiskLooks::of(DiskLooker {
            build: self.daemon.build.clone(),
            home: self.daemon.home.path().to_owned(),
            runner: Arc::new(System::default()),
            clock: self.clock.clone(),
            room: self.room.clone(),
            store: Arc::clone(self.daemon.store.reading()),
            log: self.daemon.home.state_dir(&self.daemon.id).join(RunLog::FILE),
            screens: self.screens.clone(),
            docker: self.docker(),
        })
    }

    /// The machine that Docker runs in, for the owner's page.
    fn docker(&self) -> Option<Arc<dyn OwnersMachine>> {
        let desk = self.followed.docker.clone();
        desk.map(|desk| Arc::new(desk) as Arc<dyn OwnersMachine>)
    }

    /// The server of every route: the messages', the company's views', GitHub's events', which tells `arrived` of
    /// each, the listener's word of missed ones, which goes to `missing`, and `tally`'s; and the presses that its
    /// daemon goes on with.
    pub fn server(
        &self,
        tally: Arc<Tally>,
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
        let challenges = door.map(|door| Arc::new(Challenges(Arc::clone(door))) as Arc<dyn Handler>);
        let disk = self.disk();
        let pressing = self.daemon.buttons(&self.room, &self.github, self.staff.clone());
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
            (None, Some(door)) if self.daemon.is_copy() => Some(Takes::Words(WordsAlone {
                door: Arc::clone(door),
                words,
                seen: self.seen.clone(),
                judges,
            })),
            (None, _) => None,
        };
        let buttons = takes.as_ref().and_then(Takes::buttons);
        let mut handlers = self.events(arrived, Arc::new(news), buttons.clone())?;
        handlers.extend(desk.map(|desk| desk.handlers(&self.identify())).unwrap_or_default());
        handlers.extend(challenges);
        handlers.extend(chat.map(|chat| chat.handlers(&self.identify())).unwrap_or_default());
        handlers.push(Arc::new(Misses {
            missing,
            carry: self.carry.clone(),
        }));
        handlers.extend(self.messages(takes.clone()));
        handlers.extend(self.views(buttons));
        handlers.push(Arc::new(disk));
        handlers.push(tally);
        let server = Server::of(handlers, Limits::DAEMON).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        Ok((server, takes.map(|takes| Tended { takes, heard })))
    }

    /// The owner's sign-in at the page, by the settings as origin's main holds them; none, with an error
    /// in the log, where they do not read, and none where they name no sign-in.
    fn sign_in(&self) -> Option<SignInDesk> {
        let desk = self.sign_in_desk();
        let desk = desk.inspect_err(|error| tracing::error!(%error, "co daemon: nobody signs in at the owner's page"));
        desk.ok().flatten()
    }

    fn sign_in_desk(&self) -> Result<Option<SignInDesk>, Refusal> {
        let Daemon { build, home, id, .. } = self.daemon;
        if !PageFile::path(build).exists() {
            return Ok(None);
        }
        let runner = Arc::new(System::default());
        let Some(site) = Site::on_main(build, &*runner)? else {
            return Ok(None);
        };
        let hosts = site.hosts();
        let Some(sign_in) = site.sign_in else { return Ok(None) };
        let passkeys = hosts
            .try_map(|host| Passkeys::new(host, self.clock.clone()))
            .map_err(|error| Refusal::new(format!("no random bytes: {error}")))?;
        let providers = Providers {
            all: sign_in.providers.clone(),
            hosts,
            secrets: PageSecretAt::folder(home),
            runner,
            turns: Turns::default(),
            clock: self.clock.clone(),
        };
        let company = SignInCompany {
            staff: self.staff.clone(),
            chats: self.hearing.clone(),
            clock: self.clock.clone(),
        };
        let news = DoorNews {
            room: Arc::clone(&self.room),
            staff: self.staff.clone(),
            clock: self.clock.clone(),
        };
        let page = SignIns::open(home.state_dir(id).join(SignIns::FILE), sign_in, passkeys, company);
        Ok(Some(SignInDesk::of(Arc::new(page), providers, news)))
    }

    /// What names the member behind a request.
    fn identify(&self) -> Arc<dyn Identify> {
        let home = &self.daemon.home;
        let callers = Callers {
            records: SessionRecords(home.claude_sessions()),
            launchers: LauncherRoots::of(home, Arc::new(System::default())),
        };
        Arc::new(Walk::of(callers, self.staff.clone()))
    }

    /// The handlers of `co msg`, the ringer, the managers' notice of a failed update, and what `takes` the page's
    /// presses and words.
    fn messages(&self, takes: Option<Takes>) -> Handlers {
        let Daemon { home, store, id, .. } = self.daemon;
        let state = home.state_dir(&self.daemon.id);
        let deliveries = Arc::new(Deliveries::open(state.join(Deliveries::FILE), home.claude_projects()));
        let identify = self.identify();
        let wait = Wait::new(
            self.room.clone(),
            self.hearing.clone(),
            Arc::clone(&deliveries),
            self.clock.clone(),
            LOOK,
        );
        let decisions = Arc::new(StoreDecisions::of(
            Arc::clone(self.daemon.store.reading()),
            self.staff.clone(),
            self.daemon.build.clone(),
            self.room.clone(),
            self.clock.clone(),
        ));
        let prompting = Prompting {
            room: self.room.clone(),
            staff: self.staff.clone(),
            hearing: self.hearing.clone(),
            deliveries: Arc::clone(&deliveries),
            begun: self.begun(),
            decisions: decisions.clone(),
            starts: self.followed.runs.clone(),
            clock: self.clock.clone(),
        };
        let reading = Reading {
            room: self.room.clone(),
            staff: self.staff.clone(),
            owing: self.staff.clone(),
            deliveries,
            clock: self.clock.clone(),
        };
        let standing = Standing {
            store: Arc::clone(store.reading()),
            stops: self.hearing.clone(),
        };
        let held = HoldNotices {
            room: self.room.clone(),
            staff: self.staff.clone(),
            store: Arc::clone(store.reading()),
            present: self.hearing.clone(),
            clock: self.clock.clone(),
            turn: Mutex::new(()),
        };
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
        let through = takes.map(Takes::handlers).unwrap_or_default();
        let ringing = Ringing {
            room: self.room.clone(),
            staff: self.staff.clone(),
            clock: self.clock.clone(),
        };
        let questioning = self.questioning();
        let moving = Moving {
            room: self.room.clone(),
            runs: Arc::new(OwnRuns::of(home.clone())),
        };
        let passing = Passing {
            offers: self.daemon.offers(&self.room, &self.staff),
            sends: WatcherSends {
                room: self.room.clone(),
                staff: Arc::<KeptStaff>::clone(&self.staff),
                clock: self.clock.clone(),
                limits: self.limits.clone(),
            },
            identify: identify.clone(),
        };
        let pieces = Pieces {
            looks: self.daemon.looks(&self.room, &self.github),
            store: Arc::clone(&self.daemon.store),
            moving: moving.clone(),
            identify: identify.clone(),
            on_the_way: Mutex::default(),
        };
        let states = States {
            looks: self.daemon.looks(&self.room, &self.github),
            standings: Arc::clone(&self.standings),
        };
        let news = News {
            looks: self.daemon.looks(&self.room, &self.github),
            store: Arc::clone(&self.daemon.store),
            identify: identify.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let rests = Rests {
            looks: self.daemon.looks(&self.room, &self.github),
            store: Arc::clone(&self.daemon.store),
            room: self.room.clone(),
            moving,
            identify: identify.clone(),
            said: Mutex::default(),
        };
        let freshness = Freshness {
            looks: self.daemon.looks(&self.room, &self.github),
            room: self.room.clone(),
            store: Arc::clone(&self.daemon.store),
            identify: identify.clone(),
            work: self.daemon.home.work(),
        };
        let nexts = Nexts {
            store: Arc::clone(store.reading()),
            standings: Arc::clone(&self.standings),
            holds: Arc::new(sending.clone()),
            items: Arc::new(reading.clone()),
            questions: Arc::new(questioning.clone()),
            raised: Arc::new(questioning.clone()),
            ledger: KeptLedger::of(Arc::clone(store.reading())),
            taken: Arc::new(reading.clone()),
            records: Records::of(home, id),
        };
        let called = CalledSends {
            sending: sending.clone(),
            board: self.followed.board.clone(),
        };
        let givens = Givens {
            records: Records::of(home, id),
            mirrors: self.daemon.mirrors(MIRRORS),
        };
        let mut handlers: Handlers = vec![
            Arc::new(Managers::of(&sending, home, &state)),
            Arc::new(ringing),
            Arc::new(Served::<WaitRoute, _>::of(wait, identify.clone())),
            Arc::new(Served::<PromptRoute, _>::of(prompting.clone(), identify.clone())),
            Arc::new(Served::<PostRoute, _>::of(prompting, identify.clone())),
            Arc::new(Served::<DecisionsRoute, _>::of(decisions, identify.clone())),
            Arc::new(Served::<StandsRoute, _>::of(standing, identify.clone())),
            Arc::new(Served::<HeldRoute, _>::of(held, identify.clone())),
            Arc::new(Served::<SendRoute, _>::of(called, identify.clone())),
            Arc::new(self.followed.board.clone()),
            Arc::new(Served::<ResolveRoute, _>::of(resolving, identify.clone())),
            Arc::new(Served::<NoteFilesRoute, _>::of(notes, identify.clone())),
            Arc::new(Served::<TakenRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<GateRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<SelfMergeSwitchRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<SelfMergeRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<SelfMergesRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<HoldRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<UnholdRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<HoldsRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<awaited::AddRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::EditRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::DoneRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<awaited::ListRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<awaited::BlockersRoute, _>::of(
                following.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::FollowRoute, _>::of(following, identify.clone())),
            self.carried.clone(),
            Arc::new(Served::<word::ShowRoute, _>::of(self.words.clone(), identify.clone())),
            Arc::new(Served::<word::AnswerRoomRoute, _>::of(
                self.words.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<InboxRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<FindRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<ShowRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<ReadRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<EndedRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<MergeLinesRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<LastMergeLinesRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<OpenRoute, _>::of(reading, identify.clone())),
            Arc::new(Served::<question::AskRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::AnswerRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::RaisedRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::JoinRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::MineRoute, _>::of(questioning, identify.clone())),
            Arc::new(Served::<GivenRoute, _>::of(givens, identify.clone())),
            Arc::new(Served::<NextRoute, _>::of(nexts, identify.clone())),
            Arc::new(Served::<StateRoute, _>::of(states, identify.clone())),
            Arc::new(rests),
            Arc::new(freshness),
            Arc::new(pieces),
            Arc::new(passing),
            Arc::new(news),
        ];
        if let Some(docker) = &self.followed.docker {
            handlers.extend::<Handlers>(vec![
                Arc::new(Served::<co_docker::HoldRoute, _>::of(docker.clone(), identify.clone())),
                Arc::new(Served::<co_docker::ExtendRoute, _>::of(
                    docker.clone(),
                    identify.clone(),
                )),
                Arc::new(Served::<co_docker::DoneRoute, _>::of(docker.clone(), identify.clone())),
                Arc::new(Served::<co_docker::LookRoute, _>::of(docker.clone(), identify)),
            ]);
        }
        handlers.extend(through);
        handlers
    }

    /// Has the thread of the open requests' standings read them from now on, their checks through `checks`.
    fn follow_requests(&self, checks: Arc<HeadChecks<Gh>>) -> Result<(), Refusal> {
        let clock = self.clock.clone();
        let looks = RequestSources {
            store: Arc::clone(self.daemon.store.reading()),
            merge: self.daemon.config.approvals.merge.clone(),
            github: self.github.clone(),
            carry: self.carry.clone(),
            checks: Box::new(move |prs| checks.read(prs, clock.now())),
        };
        let started = Arc::clone(&self.standings).follow(looks);
        started.map_err(|error| {
            Refusal::new(format!(
                "co daemon: the thread of the open requests did not start: {error}"
            ))
        })
    }

    /// The handlers of GitHub's events, which tell `arrived`, `presses` and `buttons` of each, of the PRs they change,
    /// of a wake's end, of the pinned versions, and of the titles of the requests the page lists.
    fn events(
        &self,
        arrived: SyncSender<()>,
        presses: Arc<PressNews>,
        buttons: Option<Arc<KeptButtons>>,
    ) -> Result<Handlers, Refusal> {
        let Daemon { home, store, id, .. } = self.daemon;
        let staff = self.staff.clone();
        let checks = Arc::new(HeadChecks::of(self.github.clone(), self.room.clone()));
        self.follow_requests(checks.clone())?;
        let route = self
            .daemon
            .notices(&self.room, staff.clone(), checks.clone(), self.clock.clone())?;
        let prs = Arc::new(Prs::of(
            staff.clone(),
            checks.clone(),
            self.screens.clone(),
            self.clock.clone(),
            self.room.clone(),
        ));
        let stages = StageReads {
            staff: staff.clone(),
            store: Arc::clone(store.reading()),
            standings: self.standings.clone(),
            github: self.github.clone(),
            config: self.daemon.config.clone(),
            build: self.daemon.build.clone(),
            limits: self.limits.clone(),
            room: self.room.clone(),
            built: Provenance::here().commit().map(str::to_owned),
            held: Mutex::default(),
            clock: self.clock.clone(),
        };
        let stages = Arc::new(stages);
        let followed = Arc::clone(&stages).follow();
        followed
            .map_err(|error| Refusal::new(format!("co daemon: the thread of the stages did not start: {error}")))?;
        let pages = Arc::new(KeptPages {
            config: self.daemon.config.clone(),
            build: self.daemon.build.clone(),
            store: Arc::clone(store.reading()),
            room: self.room.clone(),
            stages: Arc::clone(&stages),
        });
        let table = WorkTable {
            store: Arc::clone(store.reading()),
            staff: staff.clone(),
            questions: self.room.clone(),
            screens: self.screens.clone(),
            stages: stages.clone(),
        };
        let queue = Runs::home(home)
            .inspect_err(|error| tracing::error!(%error, "co daemon: the page shows no run of this machine"))
            .ok();
        let runs = RecentRuns::of(
            Arc::new(LastChecks(checks)),
            queue.map(|queue| Arc::new(queue) as Arc<dyn RunQueue>),
            staff.clone(),
            self.screens.clone(),
            self.clock.clone(),
        );
        let wakes = WakeNotices {
            room: self.room.clone(),
            staff,
            clock: self.clock.clone(),
            store: Arc::clone(store.reading()),
            publish_log: home.state_dir(id).join(LOG),
            told: Arc::default(),
        };
        // The carry first: those after it read a PR's base as they hear of it.
        let mut hears: Vec<Arc<dyn Hears>> = vec![
            self.carry.clone(),
            prs.clone(),
            self.standings.clone(),
            presses,
            self.followed.runs.clone(),
            self.followed.conflicts.clone(),
            Arc::new(self.followed.offers.clone()),
            Arc::new(self.followed.merges.clone()),
            Arc::new(self.followed.calls.clone()),
        ];
        hears.extend(buttons.map(|buttons| buttons as Arc<dyn Hears>));
        let approves = route.approves();
        let arrivals = Arrivals { route, hears, arrived };
        let titles = ListedTitles {
            merges: Arc::new(self.merges()),
            titles: Arc::new(OwnTitles(prs.clone())),
        };
        let runs = Arc::new(runs);
        Ok(vec![
            Arc::new(arrivals),
            Arc::new(approves),
            prs,
            stages,
            Arc::new(TellsPages(Arc::clone(&pages))),
            Arc::new(TellsOrders(pages)),
            Arc::new(table),
            self.versions.clone(),
            Arc::new(wakes),
            Arc::new(titles),
            Arc::new(self.crews(Arc::clone(&runs))),
            runs,
        ])
    }

    /// What each member does, and why one that does nothing stands still, which may wait for a test of `runs`.
    fn crews(&self, runs: Arc<RecentRuns>) -> Crews<Standings, RecentRuns, Carried> {
        let standings = || self.daemon.standings(&self.room, StaffLimits::clone(&self.limits));
        let limits = AtLimits {
            present: Present(standings()),
            machine: Machine::of(self.daemon.home.clone(), Arc::clone(&self.staff), self.clock.clone()),
        };
        Crews {
            staff: standings(),
            screens: self.screens.clone(),
            limits: Arc::new(RestingAtLimits::of(limits)),
            kept: Arc::clone(&self.staff),
            store: Arc::clone(self.daemon.store.reading()),
            questions: self.room.clone(),
            runs,
            messages: Arc::clone(&self.carried),
            clock: self.clock.clone(),
        }
    }

    /// The list of the requests on hold and of those that merged by themselves.
    fn merges(&self) -> RequestMerges {
        RequestMerges {
            room: self.room.clone(),
            staff: self.staff.clone(),
            alone: Arc::new(MainSettings {
                main: self.daemon.main.clone(),
                config: self.daemon.config.clone(),
            }),
            screens: self.screens.clone(),
            clock: self.clock.clone(),
        }
    }

    /// The handlers of the company's views: the board, the queue, the staff list and the owner's page, which says where
    /// its `buttons` stand.
    fn views(&self, buttons: Option<Arc<KeptButtons>>) -> Handlers {
        let Daemon { home, store, id, .. } = self.daemon;
        let setups = RoleSetups {
            main: self.daemon.main.clone(),
            routing: self.daemon.config.routing.clone(),
            build: self.daemon.build.clone(),
            skills: home.claude_skills(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            commits: Commits::default(),
        };
        let build = self.daemon.build.clone();
        let boards = Boards {
            store: Arc::clone(store.reading()),
            github: self.github.clone(),
            publish_log: home.state_dir(id).join(LOG),
            limits: StaffLimits::clone(&self.limits),
            questions: self.room.clone(),
            decisions: Box::new(move |store| {
                let counts = Projects::of(&build).map_err(CompanyError::from);
                let counts = counts.and_then(|projects| store.holding_counts(&projects));
                counts.unwrap_or_else(|error| {
                    tracing::warn!(%error, "co daemon: the board shows no count of decisions");
                    BTreeMap::new()
                })
            }),
        };
        let queues = Queues {
            store: Arc::clone(store.reading()),
            carry: self.carry.clone(),
            limits: StaffLimits::clone(&self.limits),
        };
        let standings = self.daemon.standings(&self.room, StaffLimits::clone(&self.limits));
        let open = self.open_tasks();
        let rows = TaskPlan {
            questions: self.room.clone(),
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        let learned = LiveNotes {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            shown: Showings::log(&self.daemon.home),
        };
        let decisions = EveryDecision {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let days = Days {
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        };
        let looks = Looks {
            build: self.daemon.build.clone(),
        };
        let stumbles = Stumbles::of(
            self.daemon.build.clone(),
            WatcherSends {
                room: self.room.clone(),
                staff: Arc::<KeptStaff>::clone(&self.staff),
                clock: self.clock.clone(),
                limits: self.limits.clone(),
            },
            &home.state_dir(id),
        );
        let waits = OwnerWaits {
            store: Arc::clone(store.reading()),
            room: self.room.clone(),
            words: self.words.clone(),
            buttons,
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            clock: self.clock.clone(),
            build: self.daemon.build.clone(),
        };
        let talk = Arc::new(TaskTalk {
            store: Arc::clone(store.reading()),
            words: self.words.clone(),
            room: self.room.clone(),
            staff: self.staff.clone(),
            at_work: self.daemon.standings(&self.room, StaffLimits::clone(&self.limits)),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
            clock: self.clock.clone(),
        });
        let unread = Unread {
            talk: Arc::clone(&talk),
            seen: Arc::clone(&self.seen),
        };
        let history = TaskHistory {
            store: Arc::clone(store.reading()),
            room: self.room.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let deploys = TaskDeploys {
            underway: self.followed.underway.clone(),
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
        let follows = Follows::of(self.room.clone(), self.clock.now().into());
        let switched = Switched {
            staff: self.staff.clone(),
            quiet: self.daemon.quiet_file(),
        };
        vec![
            Arc::new(setups),
            Arc::new(boards),
            Arc::new(deploys),
            Arc::new(steps),
            Arc::new(wishes),
            Arc::new(self.merges()),
            Arc::new(queues),
            Arc::new(standings),
            Arc::new(rows),
            Arc::new(learned),
            Arc::new(decisions),
            Arc::new(days),
            Arc::new(looks),
            Arc::new(stumbles),
            Arc::new(follows),
            Arc::new(open),
            Arc::new(switched),
            Arc::new(waits),
            talk,
            Arc::new(unread),
            Arc::new(history),
        ]
    }
}
