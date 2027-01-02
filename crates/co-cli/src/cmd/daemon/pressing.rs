//! What a press of the owner's page reads on GitHub and starts there, as the daemon does both.

use std::{
    cell::OnceCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    path::PathBuf,
    slice,
    sync::{
        Arc,
        OnceLock,
        mpsc::{
            self,
            Receiver,
            SyncSender,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Acts,
    ActsError,
    At,
    Build,
    ChangeName,
    Config,
    Env,
    Home,
    Live,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    SystemClock,
    TEAM_LEAD,
    UnreadFiles,
    WATCHER,
    company::REPOSITORY,
    daemon::Handler,
};
use co_github::{
    Act,
    Acting,
    Approval,
    AskAgain,
    Carry,
    Copies,
    FileDiff,
    Gh,
    GitHub as _,
    Known,
    MainRow,
    Mirrors,
    Part,
    SecondLook,
};
use co_ledger::stages::Stages;
use co_lints::Gap;
use co_messages::{
    button::{
        Buttons,
        fixed::Look,
    },
    envelope::Received,
    members::{
        KeptStaff,
        Staff,
    },
    messages::{
        mailroom::{
            AskedResearch,
            Mailroom,
        },
        record::{
            MergeLine,
            MessageId,
        },
        room::Room,
    },
    msg::{
        buttons::KeptButtons,
        merge::Whose,
        press::{
            Busy,
            Looks,
            Pressing,
            Waiting,
            routes::Presses,
            words_alone::WordsAlone,
        },
        requests::{
            Asked,
            KeptRequests,
            Stood,
        },
        self_merge::{
            Complete,
            Standing,
        },
    },
    queue::HeldPr,
    send::Sending,
    word::{
        FileRooms,
        Speakers,
    },
};
use co_review::{
    ahead::Ahead,
    by_itself::{
        Judging,
        MergeLines,
    },
    company::Company,
    holds::{
        HeadLints,
        Holds,
        TellsStages,
        Untold,
    },
    state::Kept,
};
use co_store::{
    Joint,
    action::Action,
    assignments::Assignments,
    called::called,
    exchanges::Exchanges,
    roster::{
        Roster,
        Session,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        ReadStore,
        Store,
    },
    task::Tasks as _,
};
use co_watch::{
    appapprovals::{
        AppApprovals,
        ApprovalNews,
        Looked as Approved,
        Rounds,
    },
    coworkers::Replying,
    event::GitHubEvent,
    leftapprovals::LeftApprovalsDuty,
    lints::HeadLooks,
    mergelooks::{
        Awaits,
        LooksAtMerges,
        MergeLooks,
    },
    offers::{
        Judges,
        OfferNews,
    },
    ownmerges::Reviewed,
    prs::Hears,
    selfmerge::{
        Judged,
        Judges as LineJudges,
        SelfMerging,
    },
    stages::StageReads,
    standings::OpenRequests,
    state::StateError,
    turns::TurnServed,
};

use super::{
    Daemon,
    copies::CopyUse,
    headtests::HeadRuns,
    moving::{
        Moving,
        RoomMoves,
    },
    serves::Serves,
};
use crate::{
    cmd::{
        doers::CompanyDoers,
        self_merge::Tried,
        settings::head::HeadCheck,
        update::{
            BUILDS,
            proofs::Proofs,
        },
    },
    main_head::MainHead,
};

/// An act or a merge line as GitHub and the store tell of it, read anew for each look.
pub struct LiveLooks {
    github: Arc<Gh>,
    settings: Settings,
    build: Build,
    store: Arc<Store>,
    known: Known,
    second_look: Live<SecondLook>,
    room: Arc<Room>,
    staff: Arc<dyn Staff>,
    stages: LiveStages,
    /// What moves the members' rows on.
    moving: Moving,
    pub(crate) lints: HeadLooks,
    /// The copies in which git says what a new commit brings, apart from those that another duty fetches anew.
    mirrors: Mirrors,
    /// The copies in which the head of a request is read.
    copies: Arc<Copies>,
    /// The main checkout.
    main: PathBuf,
    /// The home whose skills the check of the company's settings knows.
    home: Home,
}

/// The daemon's own reads of how far the rows are, once it has made them.
#[derive(Clone, Default)]
pub struct LiveStages(Arc<OnceLock<Arc<StageReads<Gh>>>>);

impl LiveStages {
    /// Asks `reads` from now on.
    pub fn follow(&self, reads: Arc<StageReads<Gh>>) {
        self.0.get_or_init(|| reads);
    }
}

impl TellsStages for &LiveStages {
    fn stages(&self) -> Option<Stages> {
        ReadStages(self.0.get()?).stages()
    }
}

/// How far the rows are, as the daemon's reads tell it.
pub(crate) struct ReadStages<'r, G>(pub(crate) &'r StageReads<G>);

impl<G: Send + Sync> TellsStages for ReadStages<'_, G> {
    fn stages(&self) -> Option<Stages> {
        let told = self.0.untimed();
        told.inspect_err(|error| tracing::debug!(%error, "co daemon: the tasks' logs alone say who is at work"))
            .ok()
    }
}

/// What the daemon's own lints said.
struct Looked<'l>(&'l HeadLooks);

impl HeadLints for Looked<'_> {
    fn stops(
        &self,
        change: &ChangeName,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        Ok(self.0.stops(change, head, passed))
    }
}

/// The holds in the daemon's own mailroom.
struct RoomHolds<'l>(&'l LiveLooks);

impl Holds for RoomHolds<'_> {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let LiveLooks { room, staff, .. } = self.0;
        Ok(room.held(&staff.reach()?.directory, slice::from_ref(pr)))
    }

    fn may_be(&self) -> bool {
        self.0.room.holds_any()
    }
}

impl LiveLooks {
    /// The settings for one look.
    pub fn settings(&self) -> Arc<SettingsSet> {
        self.settings.now()
    }

    /// The tasks and the staff log.
    pub(crate) fn reading(&self) -> &ReadStore {
        self.store.reading()
    }

    /// How far the rows are; none before the daemon made its reads of them.
    pub(crate) fn stages(&self) -> Option<Stages> {
        (&self.stages).stages()
    }

    /// Who of `roster` has which row and which seat, and where its chat goes on with that.
    pub fn assignments(&self, roster: &Roster) -> Result<Assignments, Refusal> {
        let chats = Exchanges::chats(&self.settings(), roster).map_err(Refusal::of)?;
        Assignments::of(self.store.reading(), (roster, &chats)).map_err(Refusal::of)
    }

    /// The messages that the member of `session` read since `at`.
    pub fn read_since(&self, session: &str, at: At) -> Vec<MessageId> {
        self.room
            .read(|mailroom| mailroom.inbox(session).read_since(at))
    }

    /// The same, but for what the watcher's `duty` told it.
    pub fn read_beside(
        &self,
        duty: &str,
        session: &str,
        at: At,
    ) -> Result<Vec<MessageId>, Refusal> {
        self.room.read_beside(duty, session, at)
    }

    /// The messages `ids` as a session receives them.
    pub fn received(&self, ids: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        self.room.received(ids, &self.staff.reach()?.directory)
    }

    /// Whether the member of `session` may answer at `one`, by the settings of whose chats change their conversation.
    pub fn may_answer(
        &self,
        one: &AskedResearch,
        session: &str,
        roster: &Roster,
    ) -> Result<bool, Refusal> {
        let chats = Exchanges::chats(&self.settings(), roster).map_err(Refusal::of)?;
        Ok(one.may_answer(session, roster, |other| chats.contains(other)))
    }

    /// Each research that something waits at and nobody works on, the one that waits longest first.
    pub fn unrun_research(&self) -> Vec<AskedResearch> {
        self.room.read(Mailroom::unrun_research)
    }

    /// Each action that something waits at, whoever works on it.
    pub fn waited_at(&self) -> BTreeSet<Action> {
        self.room.read(Mailroom::waited_at)
    }

    /// The company over the daemon's own mailroom, by the settings `set`.
    pub fn company<'a>(&'a self, set: &'a SettingsSet) -> Company<'a> {
        Company {
            config: &set.config,
            build: &set.build,
            store: &self.store,
            session: Session::watcher(),
            carry: Box::new(Some(self.carry())),
            holds: Box::new(RoomHolds(self)),
            lints: Box::new(Looked(&self.lints)),
            tests: Box::new(HeadRuns {
                set,
                main: &self.main,
                home: &self.home,
                copies: &self.copies,
            }),
            questions: Box::new(&*self.room),
            stages: Box::new(&self.stages),
            moves: Box::new(RoomMoves {
                store: self.store.reading(),
                moving: &self.moving,
            }),
            conversation: Box::new(Untold),
        }
    }

    /// What this machine kept of the versions, read with `env`.
    pub(crate) fn proofs<'l>(&'l self, env: &'l Env) -> Proofs<'l> {
        let LiveLooks {
            main, home, github, ..
        } = self;
        Proofs::of(main, env, &**github, &home.work().join(BUILDS))
    }

    /// What it asks.
    pub fn github(&self) -> &Gh {
        &self.github
    }

    /// Which approves count at a head.
    fn carry(&self) -> Carry<'_> {
        Carry::new(&*self.github, self.known.clone(), Carry::monotonic())
            .looking(SecondLook::clone(&self.second_look.now()))
    }

    /// What the buttons do. A sentence that can't be read is left out; the act stays what it is.
    fn buttons(&self) -> Buttons {
        Buttons::of(&self.build).unwrap_or_else(|error| {
            tracing::error!(%error, sentences = "unread", "co daemon: the page's buttons say nothing of what they do");
            Buttons::default()
        })
    }
}

impl Judges for LiveLooks {
    fn whose(&self, line: &MergeLine) -> Result<Whose, Refusal> {
        let env = Env::current();
        let files = HeadCheck {
            repository: &REPOSITORY,
            checkout: &self.main,
            home: &self.home,
            env: &env,
            staff: &*self.store,
        };
        let acts = Acts::installed(&self.build).map_err(Refusal::of)?;
        let set = self.settings.now();
        Ok(self.company(&set).whose(
            &*self.github,
            (&self.buttons(), acts.approves_as_owner()),
            &files,
            line,
        )?)
    }
}

impl Rounds for LiveLooks {
    fn approval(&self, pr: &PullRequestRef) -> Result<Approval, Refusal> {
        let set = self.settings.now();
        Ok(self.company(&set).approval(&*self.github, pr)?)
    }
}

impl Reviewed for LiveLooks {
    fn lacks(&self, pr: &PullRequestRef, head: &Sha) -> Result<Option<String>, Refusal> {
        let set = self.settings.now();
        Ok(self.company(&set).lacks_at(&*self.github, pr, head)?)
    }
}

/// A merge line that may merge by itself, by the rules that the newest commit of the main branch holds: neither an edit
/// in the main checkout nor what the daemon read as it started gives one a merge.
pub struct LiveLines {
    looks: LiveLooks,
    /// Where the words of each judgement are kept for whoever asks; none for what judges for these.
    kept: Option<MergeLooks<LiveLines>>,
}

impl LooksAtMerges for LiveLines {
    type Ahead = LinesAhead;

    fn ahead(&self, prs: &[PullRequestRef]) -> LinesAhead {
        LineJudges::ahead(self, prs)
    }

    fn look(&self, pr: &PullRequestRef, ahead: &LinesAhead) -> Result<Awaits, Refusal> {
        self.judging(pr, ahead, |company, by| {
            let found = &company.tried(&*self.looks.github, by, pr)?;
            Ok(Tried { url: pr, found }.awaits())
        })
    }

    fn joint(&self, pr: &PullRequestRef) -> Result<Option<Joint>, Refusal> {
        Ok(self.looks.company(&self.looks.settings()).joint(pr)?)
    }

    fn ended(&self, prs: &[PullRequestRef]) -> Result<BTreeSet<PullRequestRef>, Refusal> {
        let states = self.looks.github.pr_states(prs).map_err(Refusal::of)?;
        let (states, unread) = states.apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co daemon: whether these ended is not known");
        }
        let ended = states
            .into_iter()
            .filter(|(_, state)| *state != PrState::Open);
        Ok(ended.map(|(pr, _)| pr).collect())
    }
}

impl LiveLines {
    /// What `judge` finds of `pr` by the rules of the main branch's newest commit, with what was read `ahead`.
    fn judging<T>(
        &self,
        pr: &PullRequestRef,
        ahead: &LinesAhead,
        judge: impl FnOnce(
            &mut Company<'_>,
            &Judging<'_, RoomLines<'_>, HeadCheck<'_>>,
        ) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let env = Env::current();
        let main = MainHead::of(&env, &self.looks.main);
        let set = self.looks.settings();
        let Newest {
            head,
            config,
            mains,
        } = ahead.newest(&main, &set)?;
        let mut company = Company {
            config,
            ..self.looks.company(&set)
        };
        let files = HeadCheck {
            repository: &REPOSITORY,
            checkout: &self.looks.main,
            home: &self.looks.home,
            env: &env,
            staff: &*self.looks.store,
        };
        let by = Judging {
            lines: &RoomLines(&self.looks.room),
            mains,
            files: &files,
            ahead: &ahead.requests,
            own: self.brings(pr, &main, head)?,
        };
        judge(&mut company, &by)
    }

    /// Whether the daemon itself linked `pr` as the request of a version, and brings the versions still, as `newest` of
    /// the main branch says.
    fn brings(
        &self,
        pr: &PullRequestRef,
        main: &MainHead<'_>,
        newest: &str,
    ) -> Result<bool, Refusal> {
        let listing = self.looks.store.tasks()?;
        let task = listing.task_of(&pr.into());
        main.brings(
            newest,
            task.and_then(|task| task.prs.get(pr)).map(String::as_str),
        )
    }
}

/// The merge lines in the daemon's own mailroom.
struct RoomLines<'l>(&'l Room);

impl MergeLines for RoomLines<'_> {
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self
            .0
            .read(|mailroom| mailroom.last_merge_lines(pr).cloned().collect()))
    }
}

/// What the main branch says of merges at its newest commit.
struct Newest {
    head: String,
    config: Config,
    mains: Vec<MainRow>,
}

/// What [`LiveLines`] reads once for many lines.
#[derive(Default)]
pub struct LinesAhead {
    newest: OnceCell<Newest>,
    requests: Ahead,
}

impl LinesAhead {
    fn newest(&self, main: &MainHead<'_>, set: &SettingsSet) -> Result<&Newest, Refusal> {
        if let Some(newest) = self.newest.get() {
            return Ok(newest);
        }
        let head = main.newest()?;
        let newest = Newest {
            config: main.gated_at(&head, &set.config)?,
            mains: main.mains(&head)?,
            head,
        };
        Ok(self.newest.get_or_init(|| newest))
    }
}

impl LineJudges for LiveLines {
    type Ahead = LinesAhead;

    fn ahead(&self, prs: &[PullRequestRef]) -> LinesAhead {
        let set = self.looks.settings();
        LinesAhead {
            newest: OnceCell::new(),
            requests: self.looks.company(&set).ahead(&*self.looks.github, prs),
        }
    }

    fn standing(
        &self,
        pr: &PullRequestRef,
        ahead: &LinesAhead,
    ) -> Result<Standing, Refusal> {
        self.judging(pr, ahead, |company, by| {
            if !by.own
                && !company
                    .config
                    .approvals
                    .merge
                    .by_itself()
                    .contains(&pr.repo)
            {
                return Ok(Standing::ByHand);
            }
            let mut found = || {
                let found = company.by_itself(&*self.looks.github, by, pr)?;
                let awaits = Tried {
                    url: pr,
                    found: &found,
                }
                .awaits();
                Ok((found, awaits))
            };
            let found = match &self.kept {
                Some(kept) => kept.keeps(pr, found)?,
                None => found()?.0,
            };
            let standing = found.standing();
            let Standing::Merges(complete) = &standing else {
                return Ok(standing);
            };
            if complete.line.by != WATCHER {
                return Ok(standing);
            }
            let env = Env::current();
            let proofs = self.looks.proofs(&env);
            let head = complete.act.head();
            let why = match proofs.unwatched(head)? {
                // Where they failed the way closes the request.
                None if proofs.unchecked(head)? => Vec::new(),
                None => return Ok(standing),
                Some(before) if proofs.stopped()? => vec![format!(
                    "{before}, which serves, has not passed its look (a {}: \
                     `co version back`, or `co version next --seen \"<why>\"`)",
                    called(TEAM_LEAD)
                )],
                Some(_) => Vec::new(),
            };
            // The end of the look, or of the checks, has it judged again.
            Ok(Standing::Left {
                why,
                base: true,
                bond: false,
                readers: BTreeMap::new(),
            })
        })
    }

    fn unstopped(&self, complete: &Complete) -> Result<(), Refusal> {
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        if complete.line.by == WATCHER {
            let env = Env::current();
            self.looks.proofs(&env).merges(complete.act.head())?;
            let (pr, head) = (&complete.line.pr, complete.act.head());
            company.version_stands(&*self.looks.github, pr, head)?;
        }
        Ok(company.unstopped_by_itself(&*self.looks.github, complete)?)
    }
}

impl Looks for LiveLooks {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        let set = self.settings.now();
        let mut company = self.company(&set);
        Ok(company.look_at(&self.github, Some(self.carry()), &self.buttons(), act)?)
    }

    fn mended(&self, act: &Act) -> Result<Option<Sha>, Refusal> {
        match act {
            Act::Merge { pr, head, base, .. } => {
                let mended = self.mirrors.mended(&self.github, pr, head, base);
                mended.map_err(Refusal::of)
            }
            Act::Approve { .. }
            | Act::Comment { .. }
            | Act::StartWorkflow { .. }
            | Act::Rerun { .. }
            | Act::Cancel { .. }
            | Act::ApproveRun { .. }
            | Act::PublishRelease { .. } => Ok(None),
        }
    }
}

/// The pull requests that the daemon keeps, as a button and an open press read them.
pub struct PressedRequests {
    looks: LiveLooks,
    standings: Arc<OpenRequests>,
}

impl KeptRequests for PressedRequests {
    fn stood(&self, pr: &PullRequestRef) -> Option<Stood> {
        self.standings.told().of(pr)?.stood()
    }

    fn look(&self, act: &Act) -> Result<Option<Look>, Refusal> {
        let LiveLooks { github, store, .. } = &self.looks;
        let told = self.standings.told();
        let kept = act.pr().and_then(|pr| {
            let standing = told.of(pr)?;
            let (merge, activity) = standing.told()?;
            Some((
                pr,
                standing,
                standing.ci.as_ref()?,
                merge,
                activity,
                standing.stood()?,
            ))
        });
        let Some((pr, standing, ci, merge, activity, stood)) = kept else {
            return Ok(None);
        };
        let Some(files) = standing.whole_files() else {
            // GitHub is asked once more for the files it did not list.
            return match standing.lists_soon(store.now()) {
                true => Ok(None),
                false => self.looks.look(act).map(Some),
            };
        };
        let files = files.map(<[FileDiff]>::to_vec);
        let set = self.looks.settings();
        let (mut company, buttons) = (self.looks.company(&set), self.looks.buttons());
        let kept = Kept {
            ci,
            merge,
            activity,
            files: standing,
            carry: told.carried(),
            at: stood.read.into(),
        };
        // What is kept tells of the verdicts on the open tasks' requests alone.
        let look = match told.links(pr) {
            true => company.kept_press(&**github, &buttons, act, (kept, files)),
            false => {
                let kept = kept.carried_by(self.looks.carry());
                company.kept_press(&**github, &buttons, act, (kept, files))
            }
        };
        Ok(look?)
    }

    fn ask(&self, pr: &PullRequestRef) {
        self.standings.ask(pr);
    }

    fn moves(&self) -> u64 {
        self.standings.looked()
    }
}

impl Daemon {
    /// What the page's buttons do, for the company's daemon alone: one over a copy of the store must start nothing on
    /// GitHub. None, with an error in the log, where nobody can tell who does an act.
    pub fn buttons(
        &self,
        (room, standings): (&Arc<Room>, &Arc<OpenRequests>),
        github: &Arc<Gh>,
        staff: Arc<dyn Staff>,
    ) -> Option<Pressing> {
        if self.serves != Serves::Company {
            return None;
        }
        self.pressing((room, standings), github, &staff)
            .inspect_err(|error| tracing::error!(%error, presses = "refused", "co daemon: the page's buttons take no press"))
            .ok()
    }

    /// What moves the members' rows on, by the asks and the questions of `room` and by their runs.
    pub(crate) fn moving(&self, room: &Arc<Room>) -> Moving {
        Moving {
            room: Arc::clone(room),
            runs: Arc::clone(&self.own_runs),
        }
    }

    /// What reads an act or a merge line over `room` and from `github`.
    pub fn looks(
        &self,
        room: &Arc<Room>,
        github: &Arc<Gh>,
        staff: Arc<dyn Staff>,
    ) -> LiveLooks {
        LiveLooks {
            github: Arc::clone(github),
            settings: self.settings.clone(),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
            known: self.known.clone().for_merges(),
            second_look: self.parts.second_look.clone(),
            room: Arc::clone(room),
            staff,
            stages: self.stages.clone(),
            moving: self.moving(room),
            lints: self.head_looks.clone(),
            mirrors: self.mirrors(CopyUse::Presses),
            copies: Arc::clone(&self.linter.copies),
            main: self.main.clone(),
            home: self.home.clone(),
        }
    }

    /// The last judgement of each request, for whoever asks what keeps it from merging by itself.
    pub fn merge_looks(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        requests: &Arc<OpenRequests>,
    ) -> Result<MergeLooks<LiveLines>, StateError> {
        let judge = LiveLines {
            looks: self.looks(room, &self.github(), Arc::clone(staff) as _),
            kept: None,
        };
        MergeLooks::of(
            self.home.state_dir(&self.id).join("merge-looks.json"),
            judge,
            Arc::clone(room),
            (Arc::clone(staff), requests.turns(&self.settings)),
            Arc::new(SystemClock),
        )
    }

    /// What merges complete merge lines by themselves, with what the routes `news` hear. One that waits for its index alone
    /// has that built first by `turns`.
    pub fn self_merging(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        sending: Sending,
        (news, kept, turns): (OfferNews, MergeLooks<LiveLines>, Arc<TurnServed>),
    ) -> Result<SelfMerging<Gh, LiveLines, CompanyDoers>, ActsError> {
        let github = self.github();
        Ok(SelfMerging {
            staff: Arc::clone(staff),
            sending,
            judge: LiveLines {
                looks: self.looks(room, &github, Arc::clone(staff) as _),
                kept: Some(kept),
            },
            acting: CompanyDoers::installed(
                &github,
                &self.build,
                &self.settings,
                (&self.home, &self.id),
                self.mirrors(CopyUse::Reverts),
            )?,
            acts: Acts::installed(&self.build)?,
            again: AskAgain::default(),
            github,
            turns,
            news,
            judged: Judged::default(),
        })
    }

    /// What gives the App's approvals and takes them back; none where the company has no App.
    pub fn app_approvals(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        news: ApprovalNews,
    ) -> Result<Option<AppApprovals<Gh, CompanyDoers, LiveLooks>>, ActsError> {
        if !Acts::app_named(&self.build)? {
            return Ok(None);
        }
        let github = self.github();
        Ok(Some(AppApprovals {
            staff: Arc::clone(staff),
            settings: self.settings.clone(),
            acting: CompanyDoers::installed(
                &github,
                &self.build,
                &self.settings,
                (&self.home, &self.id),
                self.mirrors(CopyUse::Reverts),
            )?,
            rounds: self.looks(room, &github, Arc::clone(staff) as _),
            github,
            news,
            looked: Approved::default(),
        }))
    }

    /// What writes down what coworkers are owed, and posts it from the App's account where the company has one; none for a daemon
    /// over a copy of the store, which writes nothing on GitHub.
    pub fn replying(&self) -> Option<Replying> {
        if self.serves != Serves::Company {
            return None;
        }
        let acting = self.replies_by_app().unwrap_or_else(|error| {
            tracing::error!(%error, replies = "unsent", "co daemon: nobody posts what coworkers are owed");
            None
        });
        Some(Replying {
            store: Arc::clone(&self.store),
            acting,
            settings: self.settings.clone(),
        })
    }

    /// What posts from the App's account; none where the company has no App.
    fn replies_by_app(&self) -> Result<Option<Arc<dyn Acting + Send + Sync>>, ActsError> {
        if !Acts::app_named(&self.build)? {
            return Ok(None);
        }
        let doers = CompanyDoers::installed(
            &self.github(),
            &self.build,
            &self.settings,
            (&self.home, &self.id),
            self.mirrors(CopyUse::Reverts),
        )?;
        Ok(Some(Arc::new(doers)))
    }

    /// What takes back an approval that a dead run left; none where the company approves in no repository.
    pub fn left_approvals(
        &self,
    ) -> Result<Option<LeftApprovalsDuty<CompanyDoers>>, ActsError> {
        let repos = Acts::installed(&self.build)?.approves_as_owner().to_vec();
        if repos.is_empty() {
            return Ok(None);
        }
        let acting = CompanyDoers::installed(
            &self.github(),
            &self.build,
            &self.settings,
            (&self.home, &self.id),
            self.mirrors(CopyUse::Reverts),
        )?;
        Ok(Some(LeftApprovalsDuty {
            acting,
            repos,
            store: Arc::clone(self.store.reading()),
            tried: Vec::new(),
        }))
    }

    fn pressing(
        &self,
        (room, standings): (&Arc<Room>, &Arc<OpenRequests>),
        github: &Arc<Gh>,
        staff: &Arc<dyn Staff>,
    ) -> Result<Pressing, ActsError> {
        let doers = CompanyDoers::installed(
            github,
            &self.build,
            &self.settings,
            (&self.home, &self.id),
            self.mirrors(CopyUse::Reverts),
        )?;
        Ok(Pressing {
            room: Arc::clone(room),
            staff: Arc::clone(staff),
            store: Arc::clone(self.store.reading()),
            clock: Arc::new(SystemClock),
            acts: Arc::new(Acts::installed(&self.build)?),
            looks: Arc::new(self.looks(room, github, Arc::clone(staff))),
            requests: Arc::new(PressedRequests {
                looks: self.looks(room, github, Arc::clone(staff)),
                standings: Arc::clone(standings),
            }),
            asked: Asked::default(),
            acting: Arc::new(doers),
            secrets: Arc::new(self.settings.clone()),
            busy: Busy::default(),
            waiting: Waiting::open(self.home.state_dir(&self.id).join(Waiting::FILE)),
        })
    }
}

/// Hears of the acts that were pressed and have not ended.
pub struct PressNews {
    room: Arc<Room>,
    news: SyncSender<()>,
}

impl PressNews {
    /// What hears GitHub's events, and where it tells of one that may be about an open press over `room`.
    pub fn of(room: Arc<Room>) -> (PressNews, Receiver<()>) {
        let (news, heard) = mpsc::sync_channel(1);
        (PressNews { room, news }, heard)
    }

    /// Tells of a look at the open requests: one of them may be what an open press waits for.
    pub fn looked(&self) {
        let waits = |mailroom: &Mailroom| {
            mailroom
                .open_presses()
                .any(|press| press.act().is_some_and(|act| act.pr().is_some()))
        };
        if self.room.read(waits) {
            // One that waits already covers this one.
            let _ = self.news.try_send(());
        }
    }

    /// What wakes the thread that goes on with the presses and the words.
    pub fn wakes(&self) -> SyncSender<()> {
        self.news.clone()
    }
}

impl Hears for PressNews {
    /// An event of a pull request comes with the look at the open requests that follows it.
    fn hear(&self, event: &GitHubEvent) {
        let about = |act: &Act| {
            act.pr().is_none()
                && *act.repo() == event.repo
                && event.head.as_ref() == Some(act.head())
        };
        let open = |act: Option<Act>| act.is_some_and(|act| about(&act));
        if self
            .room
            .read(|mailroom| mailroom.open_presses().any(|press| open(press.act())))
        {
            // One that waits already covers this one.
            let _ = self.news.try_send(());
        }
    }
}

/// What takes what the owner sends from the page.
#[derive(Clone)]
pub enum Takes {
    /// The company's daemon: words and presses.
    All(Presses),
    /// One over a copy of the store: words alone.
    Words(WordsAlone),
}

impl Takes {
    /// Goes on with what came from the page.
    fn tend(&self) {
        match self {
            Takes::All(presses) => presses.tend(),
            Takes::Words(alone) => {
                alone.door.tend();
                alone.words.tend();
            }
        }
    }

    /// What answers the page: whether a file may come, since a word can name one, who may speak, and what became of
    /// what was sent.
    pub(crate) fn handlers(self) -> Vec<Arc<dyn Handler>> {
        let (door, mail) = match &self {
            Takes::All(presses) => (presses.door.clone(), &presses.words),
            Takes::Words(alone) => (Some(Arc::clone(&alone.door)), &alone.words),
        };
        let speakers = Speakers { door: door.clone() };
        let rooms = FileRooms {
            door,
            words: Arc::clone(&mail.words),
        };
        let sent: Arc<dyn Handler> = match self {
            Takes::All(presses) => Arc::new(presses),
            Takes::Words(alone) => Arc::new(alone),
        };
        vec![Arc::new(rooms), Arc::new(speakers), sent]
    }

    /// Where each button stands; none over a copy, which has none.
    pub fn buttons(&self) -> Option<Arc<KeptButtons>> {
        match self {
            Takes::All(presses) => Some(Arc::clone(&presses.buttons)),
            Takes::Words(_) => None,
        }
    }
}

/// What takes the page's presses and words, and what tells of the acts.
pub struct Tended {
    /// What takes them.
    pub takes: Takes,
    /// What [`PressNews`] tells.
    pub heard: Receiver<()>,
}

impl Tended {
    /// How long what came from the page waits until it is gone on with again. GitHub is asked then only of a press
    /// about no pull request: an event may be lost, and a late act sends none.
    const PERIOD: Duration = Duration::from_secs(60);

    /// Goes on with what the last daemon left, then with each act as it ends, on a thread of its own; another one reads
    /// where the buttons stand. The log has to be open.
    pub fn follow(self) -> io::Result<()> {
        let Tended { takes, heard } = self;
        if let Some(buttons) = takes.buttons() {
            thread::Builder::new()
                .name("co buttons".to_owned())
                .spawn(move || buttons.follow())?;
        }
        let follow = move || {
            loop {
                Part::here().does(|| takes.tend());
                if heard.recv_timeout(Self::PERIOD)
                    == Err(mpsc::RecvTimeoutError::Disconnected)
                {
                    return;
                }
            }
        };
        thread::Builder::new()
            .name("co presses".to_owned())
            .spawn(follow)
            .map(drop)
    }
}
