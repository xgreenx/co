//! `stages.read`: how far each open row is, on a store whose requests a GitHub in memory tells.

use std::{
    collections::BTreeSet,
    fs,
    slice,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Body,
    Build,
    Decision,
    Found,
    HelpGiven,
    LookEnded,
    LookOpened,
    LookTaken,
    LookWaits,
    PrDecided,
    PrHelped,
    PrJoined,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    SeenOnce,
    Sha,
    StaffLimits,
    TakeSaid,
    Taken,
    Verdict,
    company::PROGRAM_REPOSITORY,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    cost::Cost,
    github::{
        Asked,
        FakeGitHub,
        ci_at,
    },
    pr,
    settings::settings,
    tasks::{
        AT,
        HEAD,
        TaskFolder,
        URL,
        commit_id,
        linked,
        pull,
        session,
        verdict_of,
    },
};
use co_github::{
    Brought,
    Carry,
    Ci,
    GitHub as _,
    GitHubError,
    KeptCarry,
    Known,
    RollupState,
    Settlement,
    Title,
};
use co_ledger::{
    gripes::Minutes,
    stages::{
        Ask,
        Stages,
        TimeUsed,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::room::Part,
};
use co_run::{
    Adder,
    End,
    Lane,
    Runs,
    What,
};
use co_store::{
    Stage,
    log::LogRow as _,
    order::Subtask,
    roster::{
        Change,
        Except,
    },
    steps::StepRow,
    task::{
        KeptFiles,
        TaskFile,
    },
};
use co_watch::{
    event::GitHubEvent,
    hook::Kind,
    placeline::{
        Finished,
        PlaceLine,
        Tip,
    },
    program::Program,
    prs::Hears as _,
    rowruns::RowRuns,
    stages::{
        LastTold,
        Learned,
        StageReads,
    },
    standings::{
        OpenRequests,
        RequestSources,
    },
    together::Counted,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    covers::Asks,
    crowded::event,
    moves::room,
    places::Leaves as _,
    program::Holding,
    runends::hint,
};

/// A second request of `Oven`.
const OTHER: &str = pr!(10);
const AUTHOR: &str = "local_developer";
const MERGE: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The commit this program was built at, as a release build names it.
const BUILT: &str = "bbbbbbbb";

/// The staffed task with a plan, and the route over it.
struct Epic {
    folder: TaskFolder,
    task: String,
    _kept: TempDir,
}

impl Epic {
    /// A task whose rows are `Oven`, taken by the member who linked [`URL`] for it; `Door`, which nobody began; and
    /// `Sign`, which waits for `Door`.
    fn open() -> Epic {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let plan = "| task | owner | after | state |\n|---|---|---|---|\n\
                    | Oven: it bakes | dry-developer (took; was free (developer)) | | open |\n\
                    | Door: it opens | free (developer) | | open |\n\
                    | Sign: it hangs | free (developer) | Door | open |\n";
        fs::write(
            folder.root().join(&task).join(TaskFile::Plan.to_string()),
            plan,
        )
        .expect("a plan");
        let list = ["Write the type", "Print it", "Look at it live"]
            .map(|step| step.parse().expect("a step"));
        let list = Vec::from(list).try_into().expect("steps");
        let at = AT.parse().expect("a moment");
        let steps = [
            StepRow::written(at, AUTHOR, "Oven", list),
            StepRow::done(
                at,
                AUTHOR,
                "Oven",
                &"Write the type".parse().expect("a step"),
            ),
        ];
        let steps = steps
            .map(|row| serde_json::to_string(&row).expect("a line") + "\n")
            .concat();
        fs::write(
            folder.root().join(&task).join(TaskFile::Steps.to_string()),
            steps,
        )
        .expect("the steps");
        let epic = Epic {
            folder,
            task,
            _kept: tempfile::tempdir().expect("a folder"),
        };
        epic.links(URL);
        epic
    }

    /// The author did `step` of `Oven`.
    fn does(&self, step: &str) {
        let at = AT.parse().expect("a moment");
        let row = StepRow::done(at, AUTHOR, "Oven", &step.parse().expect("a step"));
        let path = self
            .folder
            .root()
            .join(&self.task)
            .join(TaskFile::Steps.to_string());
        let held = fs::read_to_string(&path).expect("the steps");
        let line = serde_json::to_string(&row).expect("a line");
        fs::write(path, format!("{held}{line}\n")).expect("the steps");
    }

    /// The plan is `plan`, and points give a time.
    fn timed(&self, plan: &str) {
        fs::write(self.folder.root().join(&self.task).join("plan.md"), plan)
            .expect("a plan");
        let times = "[points]\n1 = \"15m\"\n3 = \"40m\"\n";
        fs::write(self._kept.path().join("times.toml"), times).expect("the times");
    }

    /// The author takes `row`.
    fn takes(&self, row: &str) {
        let taken = Taken {
            role: "developer".to_owned(),
            member: AUTHOR.to_owned(),
            name: "dry-developer".to_owned(),
            row: row.to_owned(),
            repos: Vec::new(),
            word: None,
            said: TakeSaid::default(),
        };
        let taken = self
            .folder
            .append(&self.task, &session(AUTHOR), taken.into(), None);
        taken.expect("a take");
    }

    /// The author links the request at `url` for `Oven`.
    fn links(&self, url: &str) {
        let row = PrRow {
            url: pull(url).into(),
            row: "Oven".to_owned(),
            beside: Vec::new(),
        };
        for body in [linked(url), row.into()] {
            self.folder
                .append(&self.task, &session(AUTHOR), body, None)
                .expect("a link");
        }
    }

    /// The task records the request at `url` as merged.
    fn merges(&self, url: &str) {
        self.settles(url, PrState::Merged);
    }

    /// The task records the request at `url` as closed.
    fn closes(&self, url: &str) {
        self.settles(url, PrState::Closed);
    }

    fn settles(&self, url: &str, state: PrState) {
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        self.folder
            .append(&self.task, &session("co-watch"), settled.into(), None)
            .expect("a settle");
    }

    /// The route before anything of `github`, in GitHub's place, was read.
    fn unread(&self, github: FakeGitHub) -> StageReads<FakeGitHub> {
        let github = Arc::new(github);
        // A log of messages begins once in a folder, and each daemon of a test begins one.
        let mail = TempDir::new_in(self._kept.path()).expect("a folder").keep();
        let room = room(&mail);
        let store = Arc::clone(self.folder.shared().reading());
        let line = PlaceLine::open(
            self._kept.path().join(PlaceLine::FILE),
            Arc::clone(&room),
            Arc::new(Hands::at(AT.parse().expect("a time"))),
        )
        .expect("a line");
        StageReads {
            staff: Arc::new(KeptStaff::of(Arc::clone(&store))),
            store,
            standings: Arc::new(OpenRequests::of(Arc::clone(&room))),
            github: Arc::clone(&github),
            yes: Arc::new(Asks::of(true)),
            settings: settings(StaffLimits::default()),
            build: Build::at(self._kept.path()),
            room,
            program: Some(Arc::new(Holding::of(
                &github,
                &PROGRAM_REPOSITORY.parse().unwrap(),
                BUILT,
            ))),
            held: Mutex::default(),
            line: Arc::new(line),
            runs: Arc::new(RowRuns::of(None)),
            last: LastTold::open(self._kept.path().join(LastTold::FILE)),
            clock: Arc::new(Hands::at(AT.parse().expect("a moment"))),
        }
    }

    /// The route once the daemon's threads read `github`.
    fn reads(&self, github: FakeGitHub) -> StageReads<FakeGitHub> {
        let reads = self.unread(github);
        self.look(&reads);
        reads.learn().expect("the merges");
        reads
    }

    /// A look of the daemon's at the GitHub of `reads`.
    fn look(&self, reads: &StageReads<FakeGitHub>) {
        let (looks, kept) = self.look_at_heads(reads);
        reads
            .standings
            .list(&looks, &kept, reads.standings.changes());
    }

    /// The same before any request's files are listed, with what lists them.
    fn look_at_heads(
        &self,
        reads: &StageReads<FakeGitHub>,
    ) -> (RequestSources, KeptFiles) {
        let github = Arc::clone(&reads.github);
        let looks = RequestSources {
            store: Arc::clone(&reads.store),
            settings: reads.settings.clone(),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github.clone(),
                Known::new(self._kept.path()),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| github.checks(prs)),
        };
        let kept = KeptFiles::default();
        reads.standings.look(&looks, &kept).expect("a look");
        (looks, kept)
    }
}

/// A GitHub on which [`URL`] is open with checks that passed.
fn github() -> FakeGitHub {
    let ci = ci_at(HEAD, Some(RollupState::Success), "oven", "main");
    FakeGitHub {
        ci: [(URL.to_owned(), ci)].into(),
        ..FakeGitHub::default()
    }
}

/// A merge that GitHub knows.
trait MergesOne {
    /// Has GitHub tell that the request at `url`, one of the program, merged, and whether this program `holds` that; which
    /// read asks the second.
    fn merges(&mut self, url: &str, holds: bool) -> Asked;
}

impl MergesOne for FakeGitHub {
    fn merges(&mut self, url: &str, holds: bool) -> Asked {
        let settlement = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "An oven".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            base: "main".to_owned(),
            branch: "oven".to_owned(),
            fork: false,
            head: commit_id(HEAD),
            commit: Some(commit_id(MERGE)),
        };
        self.settled.insert(url.to_owned(), settlement);
        let of = (
            PROGRAM_REPOSITORY.to_string(),
            MERGE.to_owned(),
            BUILT.to_owned(),
        );
        match holds {
            true => self.holds.insert(of.clone()),
            false => self.lacks.insert(of.clone()),
        };
        Asked::Contains(of.0, of.1, of.2)
    }
}

/// Where a row stands.
trait StageOf {
    fn stage_of(&self, row: &str) -> Option<Stage>;
}

impl StageOf for Stages {
    fn stage_of(&self, row: &str) -> Option<Stage> {
        let found = self.rows.iter().find(|(key, _)| key.row == row);
        found.map(|(_, standing)| standing.stage)
    }
}

/// The rows of a task with their steps, and their sum. Breaks: ask the requests of no row; leave the steps out.
#[test]
fn each_open_row_has_its_stage() {
    let epic = Epic::open();
    let stages = epic
        .reads(github())
        .serve(Ask::default())
        .expect("the store reads");
    let found = ["Oven", "Door", "Sign"].map(|row| stages.stage_of(row));
    let expected = [Stage::InReview, Stage::NotStarted, Stage::Waiting].map(Some);
    assert_eq!(found, expected, "{stages:#?}");
    assert_eq!(stages.failed, None);

    let id = epic.task.parse().expect("a task");
    let sum = "1 in review; 1 not started; 1 waiting";
    assert_eq!(stages.counted(&id).to_string(), sum);
    let oven = stages
        .rows
        .iter()
        .find(|(_, row)| row.stage == Stage::InReview);
    let (key, _) = oven.expect("the row in review");
    let shown = stages.shown(key).expect("shown");
    let oven = shown.at(Timestamp::now()).to_string();
    assert!(oven.starts_with("in review, 1 of 3 steps done: "), "{oven}");
    assert!(
        oven.contains(URL) && oven.contains("last change 2026-12-17T10:00:00"),
        "{oven}"
    );
}

/// `row`, without points.
fn counted(row: &str) -> Counted {
    let row: Subtask = row.parse().expect("a row");
    Counted::from(row)
}

/// `dry-developer`'s change on `branch` at `head`, which waits for a place, with the draft `own` where it has one.
fn finished(own: Option<&str>, head: &str) -> Finished {
    Finished {
        member: AUTHOR.to_owned(),
        name: "dry-developer".to_owned(),
        repo: pull(URL).repo,
        own: own.map(pull),
        rows: match own {
            Some(_) => Vec::new(),
            None => vec![counted("T-0001/Oven")],
        },
        tip: Tip {
            branch: "oven".to_owned(),
            head: commit_id(head),
        },
        since: AT.parse().expect("a moment"),
        told: None,
        mends: None,
        room: false,
        first: None,
        works: None,
        moved: None,
        warned: false,
        ran_out: false,
        files: Vec::new(),
        lines: None,
        alone: false,
        version: false,
        took: 0,
        together: None,
        apart: None,
        asked: false,
        unbuilt: false,
        unread: false,
    }
}

/// The time of a row tells what its work went to: its member's runs, and the wait of its finished change for a place, by the
/// row's name or by its draft. An ask opens no file of a run. Breaks: count another member's run, one of another row, or one
/// that nobody waits for;
/// find the wait by the row's name alone; read the queue at the ask; or lose a run whose file comes after that of a later one.
#[test]
fn the_time_of_a_row_tells_its_runs_and_its_wait_for_a_place() {
    let epic = Epic::open();
    epic.timed(
        "| task | owner | points | state |\n|---|---|---|---|\n\
         | Oven: it bakes | dry-developer (took; was free (developer)) | 3 | open |\n",
    );
    epic.takes("Oven");
    let taken: Timestamp = AT.parse().expect("a moment");
    let at = |minutes| taken + SignedDuration::from_mins(minutes);
    let queue = tempfile::tempdir().expect("a folder");
    let runs = Runs::at(queue.path()).expect("a queue");
    let adds = |(owner, row): (&str, &str), times: [Option<i64>; 3], in_turn| {
        let what = What {
            owner: owner.to_owned(),
            task: Some(epic.task.parse().expect("a task")),
            row: Some(row.to_owned()),
            repo: None,
            clone: "/work/oven".into(),
            folder: "".into(),
            commit: None,
            of_commit: false,
            tree: None,
            command: vec!["cargo".to_owned(), "test".to_owned()],
            lane: Lane::Main,
            front: None,
            alone: false,
            mac: None,
            server: None,
            public: false,
            part: None,
            carries: Vec::new(),
            carried_by: None,
            in_turn,
            picked: None,
            push: None,
            trial: false,
            adder: Adder::default(),
            github: None,
        };
        let [added, started, ended] = times.map(|time| time.map(at));
        let place = runs
            .add(what, added.expect("a time").into())
            .expect("a run");
        let mut entry = place.entry().clone();
        entry.started = started.map(At::from);
        entry.ended = ended.map(At::from);
        entry.end = Some(End::Passed);
        let file = queue.path().join(format!("{}.json", entry.id));
        fs::write(&file, serde_json::to_string(&entry).expect("json")).expect("a file");
        runs.leaves(place);
        file
    };
    let ran = |of, times| adds(of, times, None);
    let own = ("dry-developer", "Oven");
    ran(own, [Some(1), Some(3), Some(8)]);
    adds(own, [Some(8), Some(15), Some(19)], Some(hint()));
    ran(("dry-peer", "Oven"), [Some(8), Some(8), Some(30)]);
    ran(("dry-developer", "Door"), [Some(8), Some(8), Some(30)]);
    let late = ran(own, [Some(9), Some(9), Some(13)]);
    let hidden = queue.path().join("hidden");
    fs::rename(&late, &hidden).expect("not there yet");
    ran(own, [Some(13), Some(13), Some(14)]);

    let kept = Arc::new(RowRuns::of(Some(runs.clone())));
    kept.renew(at(20)).expect("the queue reads");
    fs::rename(&hidden, &late).expect("it comes");
    kept.renew(at(20)).expect("the queue reads");
    let mut drafted = github();
    drafted.ci.get_mut(URL).expect("the request").draft = true;
    let reads = StageReads {
        runs: kept,
        clock: Arc::new(Hands::at(at(34))),
        ..epic.reads(drafted)
    };
    let since = |minutes| Finished {
        since: at(minutes).into(),
        ..finished(Some(URL), HEAD)
    };
    reads.line.join(since(20));
    // The first ask reads the plan and the steps.
    reads.serve(Ask::default()).expect("the store reads");
    let (stages, cost) = Cost::of(&github(), || {
        reads.serve(Ask::default()).expect("the store reads")
    });
    assert_eq!(cost.used.files, 0, "no run");
    let time = stages.rows.values().next().and_then(|row| row.time);
    let parts = time.expect("a time").parts_at(at(34));
    let minutes = |minutes: Minutes| minutes.0;
    assert_eq!(minutes(parts.queue), 2);
    let work = parts.of_work.expect("the parts of its work");
    assert_eq!(
        [work.writing, work.tests, work.place, work.mends].map(minutes),
        [8, 10, 14, 0]
    );
}

/// Breaks: tell of no change of the line, and its author passes for writing until something else moves; or tell of one that
/// leaves the same changes waiting.
#[test]
fn a_change_of_who_waits_for_a_place_is_told() {
    let epic = Epic::open();
    let reads = epic.unread(github());
    let heard = Finished {
        told: Some(AT.parse().expect("a moment")),
        ..finished(None, HEAD)
    };
    let mut joined = [
        finished(None, HEAD),
        finished(None, HEAD),
        finished(None, MERGE),
        heard,
    ]
    .into_iter();
    let told = joined.by_ref().map(|change| {
        let before = reads.room.moves(Part::Line);
        reads.line.join(change);
        reads.room.moves(Part::Line) - before
    });
    let told: Vec<u64> = told.collect();
    assert_eq!(
        told,
        [1, 0, 1, 1],
        "it joins, stands there, has another head, hears of a place"
    );

    reads.line.join(finished(None, HEAD));
    let pushed = GitHubEvent {
        branch: Some("oven".to_owned()),
        head: Some(commit_id(MERGE)),
        ..event(Kind::Push, None)
    };
    let before = reads.room.moves(Part::Line);
    for _ in 0..2 {
        reads.line.hear(&pushed);
    }
    assert_eq!(reads.room.moves(Part::Line), before + 1, "it leaves once");
}

/// Breaks: go by the draft alone, whatever was pushed to it since; go on after its author heard of a place; or let the
/// branch of another row free this one.
#[test]
fn a_finished_change_that_waits_for_a_place_leaves_nothing_to_write() {
    let stood = |has_request: bool, github, waits: Finished| {
        let epic = Epic::open();
        epic.takes("Oven");
        if !has_request {
            epic.closes(URL);
        }
        let reads = epic.reads(github);
        reads.line.join(waits);
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let row = stages.rows.into_iter().find(|(key, _)| key.row == "Oven");
        let (_, row) = row.expect("the row");
        (row.stage, row.writes)
    };
    let draft = || {
        let mut github = github();
        github.ci.get_mut(URL).expect("the request").draft = true;
        github
    };
    let (rests, works) = ((Stage::Waiting, Some(false)), (Stage::Working, Some(true)));
    assert_eq!(stood(true, draft(), finished(Some(URL), HEAD)), rests);
    assert_eq!(
        stood(true, draft(), finished(Some(URL), MERGE)),
        works,
        "a push came since"
    );
    let heard = Finished {
        told: Some(AT.parse().expect("a moment")),
        ..finished(Some(URL), HEAD)
    };
    assert_eq!(stood(true, draft(), heard), works);

    assert_eq!(stood(false, github(), finished(None, HEAD)), rests);
    let others = Finished {
        rows: vec![counted("T-0001/Door")],
        ..finished(None, HEAD)
    };
    assert_eq!(stood(false, github(), others), works);
}

/// A branch joined the line while its author had two rows without a request. Breaks: never look again which of them it is
/// for; free both while one is still to be written; or free the row of another member.
#[test]
fn a_branch_of_an_unclear_row_frees_the_last_one_left() {
    let unclear = |name: &str| Finished {
        name: name.to_owned(),
        rows: Vec::new(),
        ..finished(None, HEAD)
    };
    let writes = |rows: &[&str], waits: &[Finished]| {
        let epic = Epic::open();
        epic.closes(URL);
        let owner = "dry-developer (took; was free (developer))";
        let plan = format!(
            "| task | owner | after | state |\n|---|---|---|---|\n| Oven: it bakes | {owner} | | open |\n\
             | Door: it opens | {owner} | | open |\n"
        );
        fs::write(epic.folder.root().join(&epic.task).join("plan.md"), plan)
            .expect("a plan");
        for row in rows {
            epic.takes(row);
        }
        let reads = epic.reads(github());
        for (at, one) in waits.iter().enumerate() {
            let tip = Tip {
                branch: format!("branch-{at}"),
                ..one.tip.clone()
            };
            reads.line.join(Finished { tip, ..one.clone() });
        }
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let writes =
            |id: &str| stages.rows.iter().find(|(key, _)| key.row == id)?.1.writes;
        ["Oven", "Door"].map(writes)
    };
    let own = unclear("dry-developer");
    let both = ["Oven", "Door"];
    assert_eq!(
        writes(&both, slice::from_ref(&own)),
        [Some(true), Some(true)]
    );
    assert_eq!(
        writes(&both, &[own.clone(), own.clone()]),
        [Some(false), Some(false)]
    );
    assert_eq!(
        writes(&both, &[own.clone(), finished(None, HEAD)]),
        [Some(false), Some(false)],
        "the other one's row is known"
    );
    assert_eq!(writes(&["Oven"], &[own])[0], Some(false));
    assert_eq!(writes(&["Oven"], &[unclear("dry-peer")])[0], Some(true));
}

/// Break: count the review of a request from outside as stopped, though it goes on under a stop that excepts a row, and a
/// finished branch leaves it to be written.
#[test]
fn a_branch_frees_the_review_of_a_request_from_outside_under_a_stop() {
    let epic = Epic::open();
    epic.closes(URL);
    let outside = pr!(77);
    let owner = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| task | owner | files | state |\n|---|---|---|---|\n| Oven. {outside} | {owner} | none, a review | open |\n\
         | Door: it opens | {owner} | – | open |\n"
    );
    fs::write(epic.folder.root().join(&epic.task).join("plan.md"), plan).expect("a plan");
    let opened = PrOutside {
        url: pull(outside),
        author: "grace".to_owned(),
    };
    epic.folder
        .append(&epic.task, &session(AUTHOR), opened.into(), None)
        .expect("a request from outside");
    epic.takes("Oven");
    epic.takes("Door");
    let held = Change::Held {
        at: AT.parse().expect("a moment"),
        entry: "stop".to_owned(),
        words: "stop".to_owned(),
        except: Except::from([format!("{}/Sign", epic.task)]),
    };
    let staff = epic.folder.root().join("staff");
    fs::create_dir_all(&staff).expect("the staff's folder");
    let line = held.line().expect("a line") + "\n";
    fs::write(staff.join("events.jsonl"), line).expect("the stop");
    let reads = epic.reads(github());
    reads.line.join(Finished {
        rows: Vec::new(),
        ..finished(None, HEAD)
    });
    let stages = reads.serve(Ask::default()).expect("the store reads");
    let oven = stages.rows.iter().find(|(key, _)| key.row == "Oven");
    assert_eq!(oven.expect("the review").1.writes, Some(false));
}

/// The author of the request has `Oven`, the member whose change it took in has `Door`. Breaks: leave `Door` with its member,
/// who has nothing left to write; count a draft alone, and not a request with a red check or changes asked for; or free the
/// author too.
#[test]
fn a_change_that_another_member_took_in_leaves_nothing_to_write() {
    let writes = |judged: Option<Verdict>, change: &dyn Fn(&mut Ci)| {
        let epic = Epic::open();
        epic.takes("Oven");
        let taken = Taken {
            role: "developer".to_owned(),
            member: "local_peer".to_owned(),
            name: "dry-peer".to_owned(),
            row: "Door".to_owned(),
            repos: Vec::new(),
            word: None,
            said: TakeSaid::default(),
        };
        let row = PrRow {
            url: pull(URL).into(),
            row: "Oven".to_owned(),
            beside: vec!["Door".to_owned()],
        };
        let judged = judged.map(|verdict| ("local_team-lead", verdict.into()));
        let events = [("local_peer", taken.into()), (AUTHOR, row.into())];
        for (by, body) in events.into_iter().chain(judged) {
            epic.folder
                .append(&epic.task, &session(by), body, None)
                .expect("an event");
        }
        let mut github = github();
        change(github.ci.get_mut(URL).expect("the request"));
        let stages = epic
            .reads(github)
            .serve(Ask::default())
            .expect("the store reads");
        let rows = stages.rows.iter().filter(|(key, _)| key.row != "Sign");
        rows.map(|(key, row)| (key.row.clone(), row.writes))
            .collect::<Vec<_>>()
    };
    let authors_alone = [
        ("Door".to_owned(), Some(false)),
        ("Oven".to_owned(), Some(true)),
    ];
    assert_eq!(writes(None, &|ci| ci.draft = true), authors_alone);
    assert_eq!(
        writes(None, &|ci| ci.state = Some(RollupState::Failure)),
        authors_alone
    );
    let changes = verdict_of("team-lead", Decision::Changes);
    assert_eq!(writes(Some(changes), &|_| {}), authors_alone);
}

/// Break: ask the request's own task alone, and a row whose change another task's request took in reads as one to write.
#[test]
fn a_change_that_another_task_s_request_took_in_leaves_nothing_to_write() {
    let epic = Epic::open();
    let other = epic.folder.create("The roof", &session("local_manager")).id;
    let plan = "| task | owner | after | state |\n|---|---|---|---|\n\
                | Roof: it holds | dry-peer (took; was free (developer)) | | open |\n";
    fs::write(
        epic.folder
            .root()
            .join(&other)
            .join(TaskFile::Plan.to_string()),
        plan,
    )
    .expect("a plan");
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_peer".to_owned(),
        name: "dry-peer".to_owned(),
        row: "Roof".to_owned(),
        repos: Vec::new(),
        word: None,
        said: TakeSaid::default(),
    };
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    for body in [Body::from(taken), joined.into()] {
        epic.folder
            .append(&other, &session("local_peer"), body, None)
            .expect("an event");
    }
    let mut github = github();
    github.ci.get_mut(URL).expect("the request").draft = true;
    let stages = epic
        .reads(github)
        .serve(Ask::default())
        .expect("the store reads");
    let roof = stages.rows.iter().find(|(key, _)| key.row == "Roof");
    assert_eq!(roof.map(|(_, row)| row.writes), Some(Some(false)));
}

/// The time counts from the take and stops with the last merge, which the row then tells how long ago it was; a row that
/// nobody took has none. Breaks: count on after the merge; give a row of no taker a time; take the points of one row alone where two were taken together.
#[test]
fn a_taken_row_says_how_much_of_its_time_is_used() {
    let epic = Epic::open();
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n\
                | Oven: it bakes | dry-developer (took; was free (developer)) | 3 | open |\n\
                | Door: it opens | dry-developer (took; was free (developer)) | 1 | open |\n\
                | Sign: it hangs | free (developer) | 3 | open |\n";
    epic.timed(plan);
    epic.takes("Oven");
    epic.takes("Door");
    let mut reads = epic.reads(github());
    let mut shown = |minutes: i64| {
        let taken: Timestamp = AT.parse().expect("a moment");
        let now = taken + SignedDuration::from_mins(minutes);
        reads.clock = Arc::new(Hands::at(now));
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let rows = stages.rows.iter();
        let time = |time: TimeUsed| time.at(now).to_string();
        rows.map(|(key, row)| (key.row.clone(), row.time.map(time)))
            .collect::<Vec<_>>()
    };
    let rows = |used: &str| {
        ["Door", "Oven", "Sign"]
            .map(|row| (row.to_owned(), (row != "Sign").then(|| used.to_owned())))
    };
    let work = |used: &str| {
        let most = match used {
            "0 min" => String::new(),
            used => format!(", {used} of it writing"),
        };
        format!(
            "{used} of 55 min used: {used} of work{most}, 0 min for reviews, 0 min in queues;"
        )
    };
    assert_eq!(shown(40), rows(&format!("{} 15 min left", work("40 min"))));
    assert_eq!(
        shown(70),
        rows(&format!("{} 15 min over", work("1 h 10 min")))
    );

    epic.merges(URL);
    let merged = shown(70);
    assert_eq!(
        merged[0].1,
        Some(format!("{} 15 min over", work("1 h 10 min")))
    );
    assert_eq!(
        merged[1].1,
        Some(format!(
            "{} 55 min left; merged 1 h 10 min ago",
            work("0 min")
        ))
    );
}

/// Breaks: leave the help out of the row's line, or show it at another row.
#[test]
fn a_row_names_who_helped_with_its_request() {
    let epic = Epic::open();
    let help = PrHelped {
        url: pull(URL).into(),
        help: HelpGiven {
            name: "dry-peer".to_owned(),
            what: "merged main in".to_owned(),
            minutes: 10,
        },
    };
    epic.folder
        .append(&epic.task, &session("local_peer"), help.into(), None)
        .expect("a help");

    let stages = epic
        .reads(github())
        .serve(Ask::default())
        .expect("the store reads");

    let now = AT.parse().expect("a moment");
    let helped = stages.all_shown().filter(|(_, shown)| {
        shown
            .at(now)
            .to_string()
            .contains("helped by dry-peer, 10 min: merged main in")
    });
    let helped: Vec<&str> = helped.map(|(key, _)| key.row.as_str()).collect();
    assert_eq!(helped, ["Oven"]);
}

/// A row's time goes out as moments, so an answer a minute later, with nothing else changed, is the same; a reader counts
/// the minutes. Breaks: send the minutes used, which change each minute; or count to the last turn alone.
#[test]
fn a_row_s_time_is_the_same_a_minute_later() {
    let epic = Epic::open();
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n\
                | Oven: it bakes | dry-developer (took; was free (developer)) | 3 | open |\n";
    epic.timed(plan);
    epic.takes("Oven");
    let mut reads = epic.reads(github());
    let taken: Timestamp = AT.parse().expect("a moment");
    let mut time = |minutes: i64| {
        reads.clock = Arc::new(Hands::at(taken + SignedDuration::from_mins(minutes)));
        let stages = reads.serve(Ask::default()).expect("the store reads");
        stages.rows.values().next().and_then(|row| row.time)
    };
    let (first, later) = (time(20), time(21));
    assert_eq!(first, later);
    let later = later.expect("a time");
    let now = taken + SignedDuration::from_mins(21);
    assert!(
        later
            .at(now)
            .to_string()
            .starts_with("21 min of 40 min used: 21 min of work"),
        "{}",
        later.at(now)
    );
}

/// A board of what members work on next tells of each row what the page does, but for its time. Break: count the time there
/// too; leave out the steps.
#[test]
fn a_board_hears_everything_of_a_row_but_its_time() {
    let epic = Epic::open();
    epic.timed(
        "| task | owner | points | state |\n|---|---|---|---|\n\
         | Oven: it bakes | dry-developer (took; was free (developer)) | 3 | open |\n",
    );
    epic.takes("Oven");
    let reads = epic.reads(github());
    let mut shown = reads.serve(Ask::default()).expect("the store reads");
    let timed = |stages: &Stages| stages.rows.values().any(|row| row.time.is_some());
    assert!(timed(&shown), "{shown:#?}");
    for row in shown.rows.values_mut() {
        row.time = None;
    }
    assert_eq!(reads.untimed().expect("the store reads"), shown);
}

/// A row taken again after its last merge uses none of its time while nothing new is open, and tells how long ago it
/// merged; a request opened after that take starts its time. Breaks: count the wait for a version as used; or let the old
/// merge end the time of the new request.
#[test]
fn a_row_taken_again_after_its_merge_counts_only_a_new_request() {
    let epic = Epic::open();
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n\
                | Oven: it bakes | dry-developer (took; was free (developer)) | 3 | open |\n";
    epic.timed(plan);
    epic.takes("Oven");
    epic.merges(URL);
    let taken: Timestamp = AT.parse().expect("a moment");
    let again = taken + SignedDuration::from_hours(10);
    epic.folder.clock().set(again);
    epic.takes("Oven");

    let mut reads = epic.reads(github());
    let used = |reads: &mut StageReads<FakeGitHub>| {
        let now = again + SignedDuration::from_mins(5);
        reads.clock = Arc::new(Hands::at(now));
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let used = stages.rows.values().next().and_then(|row| row.time);
        used.map(|used| used.at(now).to_string())
    };
    assert_eq!(
        used(&mut reads).as_deref(),
        Some(
            "0 min of 40 min used: 0 min of work, 0 min for reviews, 0 min in queues; 40 min left; merged 10 h 5 min ago"
        )
    );

    epic.links(OTHER);
    let mut both = github();
    let ci = ci_at(HEAD, Some(RollupState::Success), "oven", "main");
    both.ci.insert(OTHER.to_owned(), ci);
    let mut reads = epic.reads(both);
    assert_eq!(
        used(&mut reads).as_deref(),
        Some(
            "5 min of 40 min used: 5 min of work, 5 min of it writing, 0 min for reviews, 0 min in queues; 35 min left"
        )
    );
}

/// The approves that a path of the request asks for come before those that every request needs. Break: pass over the
/// files that the daemon keeps.
#[test]
fn the_approves_its_files_ask_for_come_first() {
    let epic = Epic::open();
    let group = |role: &str| vec![role.to_owned()];
    let own = Verdict {
        required: [group("team-lead"), group("security-auditor")].into(),
        ..verdict_of("developer", Decision::Approve)
    };
    epic.folder
        .append(&epic.task, &session(AUTHOR), own.into(), None)
        .expect("a verdict");
    let mut github = github();
    github.add(URL, HEAD, &["src/oven.rs"]);
    let stages = epic
        .reads(github)
        .serve(Ask::default())
        .expect("the store reads");
    let oven = stages.rows.values().find(|row| row.requests == [pull(URL)]);
    let next = "waits for the approval of a security-auditor and a team-lead";
    assert_eq!(oven.map(|row| row.next.as_str()), Some(next), "{stages:#?}");
}

/// Breaks, each in turn: call a request ready to merge while others have yet to say whether the decision it names covers it;
/// leave a no to the reviewers; or show the wait before it is known which files it changes.
#[test]
fn a_request_waits_for_the_word_on_the_decision_it_names() {
    let next = |words: &[(&str, &str)], listed: bool| {
        let epic = Epic::open();
        let named = PrDecided {
            url: pull(URL).into(),
            decision: "P-0001".parse().expect("an id"),
        };
        epic.folder
            .append(&epic.task, &session(AUTHOR), named.into(), None)
            .expect("a decision");
        let ordinary = [("developer", ""), ("team-lead", "")];
        for (role, check) in ordinary.iter().chain(words) {
            let checks = [check].into_iter().filter(|check| !check.is_empty());
            let verdict = Verdict {
                required: [vec!["developer".to_owned()], vec!["team-lead".to_owned()]]
                    .into(),
                checks: checks.map(ToString::to_string).collect(),
                ..verdict_of(role, Decision::Approve)
            };
            let by = session(&format!("local_{role}-9"));
            epic.folder
                .append(&epic.task, &by, verdict.into(), None)
                .expect("a verdict");
        }
        let mut github = github();
        github.add(URL, HEAD, &["CODEOWNERS"]);
        let reads = epic.unread(github);
        match listed {
            true => epic.look(&reads),
            false => drop(epic.look_at_heads(&reads)),
        }
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let mut rows = stages.rows.into_values();
        let oven = rows.find(|row| row.requests == [pull(URL)]);
        oven.expect("the row").next
    };
    let covers = "covers:P-0001";
    let word = next(&[("architect", covers)], true);
    assert_eq!(word, "waits for the approval of a security-auditor");
    let unlisted = next(&[("architect", covers)], false);
    assert!(!unlisted.contains("security-auditor"), "{unlisted}");
    let no = next(
        &[
            ("architect", covers),
            ("security-auditor", "not-covered:P-0001"),
        ],
        true,
    );
    assert!(!no.contains("security-auditor"), "{no}");
    let both = next(&[("architect", covers), ("security-auditor", covers)], true);
    assert_ne!(both, no);
    assert!(!both.contains("approval"), "{both}");
}

/// A merged change of the program itself is live once the program that runs holds it, and GitHub is asked that once.
/// Breaks: take each merge for live; ask at each read.
#[test]
fn a_merge_of_the_program_waits_for_its_version() {
    let program = format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7");
    for (holds, expected) in [(true, Stage::Live), (false, Stage::Unreleased)] {
        let epic = Epic::open();
        epic.closes(URL);
        epic.links(&program);
        epic.merges(&program);
        epic.does("Print it");
        let mut github = github();
        let of = github.merges(&program, holds);
        let reads = epic.reads(github);
        for _ in 0..2 {
            let stages = reads.serve(Ask::default()).expect("the store reads");
            assert_eq!(stages.stage_of("Oven"), Some(expected), "{stages:#?}");
        }
        reads.learn().expect("the merges");
        assert_eq!(reads.github.count(&of), 1);
    }
}

/// A start of the daemon looks up every merge of the program, and GitHub is asked for their commits in one batch, never for
/// one of them alone: each start would else take hundreds of calls from its hourly limit. Break: ask GitHub whether the
/// program holds each.
#[test]
fn a_start_asks_github_nothing_for_each_merge() {
    struct Newest;
    impl Program for Newest {
        fn holds(&self, _: &Sha) -> Result<bool, GitHubError> {
            Ok(true)
        }

        fn brought(&self, _: &str) -> Result<Vec<Brought>, GitHubError> {
            Ok(Vec::new())
        }
    }
    let epic = Epic::open();
    let mut github = github();
    for n in 1..=40 {
        let program = format!("https://github.com/{PROGRAM_REPOSITORY}/pull/{n}");
        epic.links(&program);
        epic.merges(&program);
        github.merges(&program, true);
    }
    let reads = StageReads {
        program: Some(Arc::new(Newest)),
        ..epic.unread(github)
    };
    let moves = || [Part::Served, Part::Looks].map(|part| reads.room.moves(part));
    let [served, looks] = moves();
    reads.learn().expect("the merges");
    assert_eq!(
        moves(),
        [served + 1, looks],
        "whoever shows a stage looks again, and no look at GitHub ended"
    );
    assert_eq!(reads.held.lock().expect("what was told").len(), 40);
    assert!(reads.github.asked.lock().expect("the asks").is_empty());
}

/// Breaks: read the steps again where nothing changed; or read a task's log for the steps of its rows, which the store
/// holds already.
#[test]
fn an_ask_reads_the_steps_that_changed_and_no_log() {
    let epic = Epic::open();
    let reads = epic.reads(github());
    let first = reads.serve(Ask::default()).expect("the store reads");
    let files = || {
        let (again, cost) = Cost::of(&github(), || {
            reads.serve(Ask::default()).expect("the store reads")
        });
        assert_eq!(again.stage_of("Oven"), first.stage_of("Oven"));
        cost.used.files
    };
    assert_eq!(files(), 0);
    epic.does("Print it");
    assert_eq!(files(), 1, "its steps.jsonl");
}

/// Nothing here tells whether the merge of another repository serves, so its row is not live. Break: take it for one that
/// serves.
#[test]
fn a_merge_of_another_repository_is_not_called_live() {
    let epic = Epic::open();
    epic.merges(URL);
    epic.does("Print it");
    let stages = epic
        .reads(github())
        .serve(Ask::default())
        .expect("the store reads");
    assert_eq!(stages.stage_of("Oven"), Some(Stage::Merged), "{stages:#?}");
}

/// Breaks: call a row its builder's while somebody looks at it, or because a step is open; leave out who has the look, or
/// what it waits for; keep what a failed one saw from whoever reads the order; or call the row live while it is mended.
#[test]
fn a_merged_row_says_who_looks_and_what_a_failed_look_saw() {
    let epic = Epic::open();
    epic.merges(URL);
    let reads = epic.reads(github());
    let oven = |stage: Stage, short: &str, next: &str| {
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let shown = |(key, _): (&Subtask, &_)| stages.shown(key);
        let mut rows = stages.rows.iter().filter(|(key, _)| key.row == "Oven");
        let row = rows.next().and_then(shown).expect("the row");
        assert_eq!(
            (row.standing.stage, row.stage().as_str()),
            (stage, short),
            "{stages:#?}"
        );
        let text = row.at(Timestamp::now()).to_string();
        assert!(text.contains(next), "{text}");
    };
    let says = |body: Body| {
        epic.folder
            .append(&epic.task, &session(AUTHOR), body, None)
            .expect("a line");
    };
    let row = || "Oven".to_owned();
    says(Body::from(LookOpened {
        row: row(),
        requests: BTreeSet::from([pull(URL).into()]).into(),
    }));
    let free = "its last look is free since 2026-12-17T10:00:00";
    oven(Stage::Merged, "merged, last look", free);
    says(Body::from(LookTaken {
        row: row(),
        name: "rel-1".to_owned(),
    }));
    says(Body::from(LookWaits {
        row: row(),
        on: "a guest".to_owned(),
        seen: Some(SeenOnce::Event("the door opens".to_owned())),
        shown: Vec::new(),
    }));
    let waits = "waits for: a guest, to be seen once this happened: the door opens";
    oven(Stage::Merged, "merged, last look", waits);
    says(Body::from(LookEnded {
        row: row(),
        found: Found::Fails("it stays cold".to_owned()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    }));
    let cold = "that it does not work: it stays cold; is being written";
    oven(Stage::Working, "working", cold);
    epic.takes("Oven");
    oven(Stage::Working, "working", cold);
}

/// What merged so far serves, and a step before the last one is open: its member builds on. Breaks: pass over the steps;
/// count the last step, which is the look, among them.
#[test]
fn a_row_with_a_step_to_build_is_worked_on() {
    let told = |did: &[&str]| {
        let epic = Epic::open();
        epic.merges(URL);
        for step in did {
            epic.does(step);
        }
        let stages = epic
            .reads(github())
            .serve(Ask::default())
            .expect("the store reads");
        let oven = stages.rows.into_iter().find(|(key, _)| key.row == "Oven");
        oven.map(|(_, row)| (row.stage, row.next)).expect("the row")
    };
    let next = "its next step is being written: Print it".to_owned();
    assert_eq!(told(&[]), (Stage::Working, next));
    assert_eq!(told(&["Print it"]).0, Stage::Merged);
}

/// A merge that GitHub did not tell of is asked for again five minutes later, whatever changes in the store until then.
/// Breaks: keep no failure; never ask again.
#[test]
fn a_failed_read_waits_whatever_changes() {
    let program = format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7");
    let epic = Epic::open();
    epic.links(&program);
    epic.merges(&program);
    let mut github = github();
    let of = github.merges(&program, true);
    github.holds.clear();
    let hands = Hands::at(AT.parse().expect("a moment"));
    let reads = StageReads {
        clock: Arc::new(hands.clone()),
        ..epic.unread(github)
    };
    reads.learn().expect_err("GitHub does not tell");
    epic.links("https://github.com/ada/company/pull/8");
    reads.learn().expect("nothing is due");
    assert_eq!(reads.github.count(&of), 1);

    hands.pass(Duration::from_secs(5 * 60));
    reads.learn().expect_err("GitHub still does not tell");
    assert_eq!(reads.github.count(&of), 2);
}

/// A merge that was told of shows at once, also where the next one's read fails. Break: tell of what was learned at the end
/// alone.
#[test]
fn what_was_learned_before_a_failure_is_told() {
    let epic = Epic::open();
    let mut github = github();
    let [first, second] =
        [7, 8].map(|n| format!("https://github.com/{PROGRAM_REPOSITORY}/pull/{n}"));
    for program in [&first, &second] {
        epic.links(program);
        epic.merges(program);
        github.merges(program, true);
    }
    // GitHub tells nothing of this commit.
    github.settled.get_mut(&second).expect("the merge").commit = Some(commit_id(HEAD));
    let reads = epic.unread(github);
    let before = reads.room.moves(Part::Served);
    reads
        .learn()
        .expect_err("GitHub does not tell of the second");
    let held = reads
        .held
        .lock()
        .expect("what was told")
        .get(&pull(&first))
        .copied();
    assert_eq!(held, Some(Learned::Holds(true)));
    assert_eq!(reads.room.moves(Part::Served), before + 1);
}

/// Before the first look at GitHub the answer says so. A request that no look told of leaves its row out, and the answer
/// says why; the others stand. Breaks: say nothing before a look; leave such a row out without a word.
#[test]
fn a_row_nobody_told_of_is_left_out() {
    let early = Epic::open().unread(github()).serve(Ask::default());
    let early = early.expect("the store reads");
    assert_eq!((early.stage_of("Oven"), early.at), (None, None));
    assert_eq!(early.before, [].into());
    assert_eq!(early.failed.as_deref(), Some("GitHub is still being read"));

    let stages = Epic::open()
        .reads(FakeGitHub::default())
        .serve(Ask::default());
    let stages = stages.expect("the store reads");
    assert_eq!(stages.stage_of("Oven"), None);
    assert_eq!(stages.stage_of("Door"), Some(Stage::NotStarted));
    let why = stages.failed.expect("why Oven is left out");
    assert_eq!(why, format!("GitHub tells nothing of the checks of {URL}"));
}

/// A new daemon over the same folder, before its first look and after it. Breaks: forget at a start how far the rows were;
/// give what was last known as told; give it still once the row is told of anew.
#[test]
fn a_start_knows_how_far_each_row_was() {
    let epic = Epic::open();
    let oven = Subtask {
        task: epic.task.parse().expect("a task"),
        row: "Oven".to_owned(),
    };
    let told = epic
        .reads(github())
        .serve(Ask::default())
        .expect("the store reads");
    let stood = &told.rows[&oven];
    assert_eq!(told.before, [].into());

    let started = epic.unread(github());
    let early = started.serve(Ask::default()).expect("the store reads");
    assert!(!early.rows.contains_key(&oven), "{early:#?}");
    assert_eq!(early.before.keys().collect::<Vec<_>>(), [&oven]);
    let shown = early.shown(&oven).expect("how far it was");
    assert_eq!(
        (shown.standing.stage, shown.last_known),
        (stood.stage, true)
    );
    assert_eq!(shown.stage(), format!("as last known: {}", stood.stage));

    epic.look(&started);
    let after = started.serve(Ask::default()).expect("the store reads");
    assert_eq!((&after.rows[&oven], &after.before), (stood, &[].into()));
}

/// Breaks: forget the rows of the other tasks at an ask about one; keep a row that is not open any more.
#[test]
fn what_was_last_known_goes_with_its_row_alone() {
    let epic = Epic::open();
    epic.reads(github())
        .serve(Ask::default())
        .expect("the store reads");
    let started = epic.unread(github());
    let other = Ask {
        task: Some("T-0002".parse().expect("a task")),
    };
    assert_eq!(
        started.serve(other).expect("the store reads").before,
        [].into()
    );
    assert_eq!(
        started
            .serve(Ask::default())
            .expect("the store reads")
            .before
            .len(),
        1
    );

    let plan = epic
        .folder
        .root()
        .join(&epic.task)
        .join(TaskFile::Plan.to_string());
    let open = fs::read_to_string(&plan).expect("a plan");
    fs::write(&plan, open.replacen("| | open |", "| | done |", 1)).expect("a plan");
    epic.unread(github())
        .serve(Ask::default())
        .expect("the store reads");
    fs::write(&plan, open).expect("a plan");
    let reopened = epic
        .unread(github())
        .serve(Ask::default())
        .expect("the store reads");
    assert_eq!(reopened.before, [].into());
}

/// Break: refuse to start, or to answer, over a file that somebody damaged.
#[test]
fn a_damaged_file_of_the_last_stages_is_written_anew() {
    let epic = Epic::open();
    fs::write(epic._kept.path().join(LastTold::FILE), "{half").expect("a file");
    epic.reads(github())
        .serve(Ask::default())
        .expect("the store reads");
    let early = epic
        .unread(github())
        .serve(Ask::default())
        .expect("the store reads");
    assert_eq!(early.before.len(), 1);
}

/// An ask reads nothing of GitHub: the stage follows a verdict once a look read it, and the counts of what GitHub was
/// asked stand still over the asks. Break: learn the merges in the ask.
#[test]
fn an_ask_reads_nothing_of_github() {
    let epic = Epic::open();
    let program = format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7");
    epic.links(&program);
    epic.merges(&program);
    let mut github = github();
    github.merges(&program, true);
    let reads = epic.unread(github);
    let changes = verdict_of("team-lead", Decision::Changes);
    epic.folder
        .append(
            &epic.task,
            &session("local_team-lead"),
            changes.into(),
            Some("Mend it."),
        )
        .expect("a verdict");
    epic.look(&reads);

    let asked = || (reads.github.reads(), reads.github.pulls());
    let before = asked();
    for _ in 0..2 {
        let stages = reads.serve(Ask::default()).expect("the store reads");
        assert!(
            stages.failed.is_some(),
            "nobody told of the merge: {stages:#?}"
        );
    }
    assert_eq!(asked(), before);
}

/// An answer says how old it is from six minutes on, one more than the daemon lets pass without a look. Break: say it at once, or never.
#[test]
fn an_answer_says_how_old_it_is() {
    let stages = Epic::open().reads(github()).serve(Ask::default());
    let stages = stages.expect("the store reads");
    let read: Timestamp = stages.at.expect("a look").into();
    assert_eq!(stages.old(read + Duration::from_secs(359)), None);
    let old = stages
        .old(read + Duration::from_secs(360))
        .expect("its age");
    assert_eq!(old, "as GitHub stood 6 min ago");
}

/// Breaks: tell of a row of 13 points that anybody may begin it; tell it where no repository holds designs; or of one that
/// waits for another.
#[test]
fn a_large_row_says_how_far_its_design_is() {
    let epic = Epic::open();
    epic.timed(
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n\
         | Door: it opens | free (developer) | | 13 | open |\n\
         | Hall: behind it | free (developer) | Door | 13 | open |\n",
    );
    for (designs_first, says) in [
        (
            true,
            "`co pr design T-0001/Door --role <role>` opens its design",
        ),
        (false, "any free developer may begin it"),
    ] {
        let limits = StaffLimits {
            designs_first,
            ..StaffLimits::default()
        };
        let reads = StageReads {
            yes: Arc::new(Asks::of(true)),
            settings: settings(limits),
            ..epic.reads(github())
        };
        let stages = reads.serve(Ask::default()).expect("the store reads");
        assert_eq!(stages.stage_of("Door"), Some(Stage::NotStarted));
        let next: Vec<&str> = stages.rows.values().map(|row| row.next.as_str()).collect();
        assert_eq!(next, [says, "waits for `Door`"]);
    }
}
