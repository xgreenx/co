//! What the daemon does with a write that a command hands over.

use std::{
    sync::{
        Arc,
        Mutex,
        mpsc::{
            Sender,
            channel,
        },
    },
    thread,
    time::Duration,
};

use co_cli::{
    Lands,
    cmd::daemon::{
        together::Together,
        writes::Writes,
    },
};
use co_core::{
    At,
    Env,
    Refusal,
    StaffLimits,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route as _,
    },
};
use co_fixtures::{
    staff::hired,
    tasks::{
        AT,
        TaskFolder,
        session,
    },
};
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    members::KeptStaff,
};
use co_review::hands::{
    Applied,
    WriteRoute,
};
use co_store::{
    log::LogRow,
    roster::{
        Change,
        RestEnd,
        Roster,
    },
    store::{
        Hand,
        Handed,
        REPAIR,
        Store,
        StoreError,
        Way,
    },
};
use serde::Serialize;
use serde_json::value::to_raw_value;

pub(crate) const CALLER: Caller = Caller {
    pid: 1,
    pid_version: 1,
};

/// The member that each caller is; none for a caller of no session.
pub(crate) struct Seat(pub(crate) Option<&'static str>);

impl Identify for Seat {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        let id = self.0.ok_or_else(|| Refusal::new("no session"))?;
        Ok(Asking {
            name: "dev-1".parse().expect("a name"),
            member: id.parse().expect("a session"),
            session: id.parse().expect("a session"),
        })
    }
}

/// The daemon's handler as the one who applies a store's writes, and what it answered last.
pub(crate) struct Applier {
    writes: Writes,
    answered: Arc<Mutex<Option<Applied>>>,
}

impl Way for Applier {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        let ask = to_raw_value(handed).expect("an ask");
        let answer = match self.writes.handle(&CALLER, WriteRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                serde_json::from_str::<Applied>(answer.get()).expect("an answer")
            }
            Reply::Refused(why) => panic!("{why}"),
        };
        *self.answered.lock().expect("the answer") = Some(answer.clone());
        match answer {
            Applied::Took(hand) => Ok(hand),
            Applied::Refused(why) => Err(StoreError::NotTaken(why)),
        }
    }
}

/// A gripe named once more, and who names it.
#[derive(Serialize)]
struct Gripe {
    v: u8,
    kind: &'static str,
    id: &'static str,
    opens: bool,
    at: &'static str,
    by: &'static str,
    text: &'static str,
}

impl Gripe {
    fn by(by: &'static str) -> Gripe {
        Gripe {
            v: 1,
            kind: "again",
            id: "G-0001",
            opens: false,
            at: AT,
            by,
            text: "The queue is long.",
        }
    }
}

impl LogRow for Gripe {
    const FOLDER: &'static str = "gripes";
}

impl Seat {
    /// The daemon of `folder`, to which this caller hands its writes.
    pub(crate) fn applier(self, folder: &TaskFolder) -> Applier {
        let store = Arc::clone(folder.shared());
        Applier {
            writes: Writes::of(
                Arc::clone(&store),
                Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
                Arc::new(self),
            ),
            answered: Arc::default(),
        }
    }

    /// What the daemon answers this caller for `rows`.
    fn hands<R: LogRow>(self, folder: &TaskFolder, rows: &[R]) -> Applied {
        let applier = self.applier(folder);
        let answered = Arc::clone(&applier.answered);
        // A refusal is an answer too.
        Store::folder(folder.root())
            .handing(applier)
            .write(|write| write.add_rows(rows, "rows"))
            .ok();
        let answered = answered.lock().expect("the answer").take();
        answered.expect("a write that was handed over")
    }

    /// What the daemon answers this caller for a gripe of `by`.
    fn gripes(self, folder: &TaskFolder, by: &'static str) -> Applied {
        self.hands(folder, &[Gripe::by(by)])
    }
}

/// Breaks: go by the line's own word on who writes; or apply the write of a caller that is no member.
#[test]
fn a_write_is_applied_for_the_member_that_the_kernel_names() {
    let folder = TaskFolder::open();
    folder.create("a task", &session("local_a"));
    let kept = Seat(Some("local_a")).gripes(&folder, "local_a");
    assert_eq!(kept, Applied::Took(Hand::Kept));
    let posing = Seat(Some("local_a")).gripes(&folder, "local_b");
    assert!(
        matches!(&posing, Applied::Refused(why) if why.contains("local_b")),
        "{posing:?}"
    );
    let nobody = Seat(None).gripes(&folder, "local_a");
    assert!(matches!(nobody, Applied::Refused(_)), "{nobody:?}");
    let lines = folder.store().read_log("gripes").expect("the log");
    assert_eq!(lines.lines().count(), 1);
}

/// The lines are those that `co staff rest` writes. Breaks: take a rest or its end from a manager alone; or from every
/// member.
#[test]
fn a_rest_and_its_end_are_taken_from_a_team_lead_and_a_manager() {
    let folder = TaskFolder::open();
    folder.create("a task", &session("local_a"));
    let hire = |session: &str, name: &str, role: &str| {
        serde_json::from_str::<Change>(&hired(AT, session, name, role)).expect("a hire")
    };
    let staff = [
        hire("local_manager", "boss", "manager"),
        hire("local_lead", "lead-1", "team-lead"),
        hire("local_dev", "dev-9", "developer"),
    ];
    let store = folder.store();
    store
        .write(|write| write.add_rows(&staff, "staff"))
        .expect("the staff");
    let now = AT.parse().expect("a moment");
    for (by, may) in [
        ("local_manager", true),
        ("local_lead", true),
        ("local_dev", false),
    ] {
        let roster = Roster::of(store.reading().as_ref()).expect("a roster");
        let rest = roster.put_to_rest(
            "dev-9",
            by,
            "its plan is used up",
            (now, &StaffLimits::default()),
        );
        let taken = Seat(Some(by)).hands(&folder, &[rest.expect("a rest")]);
        assert_eq!(taken == Applied::Took(Hand::Kept), may, "{by}: {taken:?}");
        let end = Change::RestEnd(RestEnd {
            at: At::exact(now),
            name: "dev-9".to_owned(),
            by: by.to_owned(),
        });
        let taken = Seat(Some(by)).hands(&folder, &[end]);
        assert_eq!(taken == Applied::Took(Hand::Kept), may, "{by}: {taken:?}");
    }
}

/// Breaks: let a command write by itself in a store that holds something; ask the daemon for a new store's first write;
/// take an empty reason for a repair; or let any member repair.
#[test]
fn the_daemon_lands_all_but_a_new_stores_first_write_and_a_repair() {
    let env = |why: &str| Env([(REPAIR.into(), why.into())].into());
    let unasked = || panic!("nobody asks who repairs");
    let lands = |new, env: &Env| Lands::of(new, env, unasked).expect("no repair");
    assert_eq!(lands(false, &Env::default()), Lands::ByDaemon);
    assert_eq!(lands(false, &env("")), Lands::ByDaemon);
    assert_eq!(lands(true, &Env::default()), Lands::Here);

    let repair = |lead| Lands::of(false, &env("a cut line"), || Ok(lead));
    assert_eq!(repair(true).expect("a lead's repair"), Lands::Here);
    let refused = repair(false).expect_err("a member's repair").to_string();
    assert!(refused.contains(REPAIR), "{refused}");
}

/// A daemon that is away.
struct Away;

impl Way for Away {
    fn hand(&self, _: &Handed) -> Result<Hand, StoreError> {
        Err(StoreError::NotTaken("no daemon runs".to_owned()))
    }
}

/// Breaks: land here what the daemon is to land; or hand over what lands here.
#[test]
fn without_a_daemon_only_a_write_that_lands_here_is_in_the_store() {
    let folder = TaskFolder::open();
    let write = |lands: Lands| {
        lands
            .on(Store::folder(folder.root()), || Ok(Away))
            .expect("a store")
            .write(|write| write.add_rows(&[Gripe::by("local_a")], "gripe"))
    };
    let lines = || {
        let log = folder.store().read_log("gripes").expect("the log");
        log.lines().count()
    };

    let handed: Result<(), StoreError> = write(Lands::ByDaemon).map(drop);
    assert!(matches!(handed, Err(StoreError::NotTaken(_))), "{handed:?}");
    assert_eq!(lines(), 0);

    write(Lands::Here).map(drop).expect("a write");
    assert_eq!(lines(), 1);
}

/// Three jobs, the first of which holds its round until the others are on their way. Nothing tells when a job stands in the
/// line, so the case is tried until a round took both; what each is answered holds at every try. Breaks: do each job in a
/// round of its own; or answer a job with another's.
#[test]
fn jobs_that_arrive_during_a_round_are_done_together_in_the_next() {
    let gathered = (0..200).any(|_| {
        let (line, rounds) = (Together::<u8, u8>::default(), Mutex::new(Vec::new()));
        let work = |jobs: Vec<u8>| {
            rounds.lock().expect("the rounds").push(jobs.len());
            jobs.iter().map(|job| job + 10).collect()
        };
        let (began, begins) = channel();
        let (sent, comes) = channel();
        thread::scope(|scope| {
            let (line, work) = (&line, &work);
            scope.spawn(move || {
                let answer = line.done(0, |jobs| {
                    began.send(()).expect("a listener");
                    comes.iter().take(2).for_each(drop);
                    work(jobs)
                });
                assert_eq!(answer, Some(10));
            });
            begins.recv().expect("the first round");
            for job in [1, 2] {
                let sent = sent.clone();
                scope.spawn(move || {
                    sent.send(()).expect("a listener");
                    assert_eq!(line.done(job, work), Some(job + 10));
                });
            }
        });
        let rounds = rounds.lock().expect("the rounds");
        assert_eq!(rounds.iter().sum::<usize>(), 3);
        *rounds == [1, 2]
    });
    assert!(gathered);
}

/// Three jobs, all in rounds that began, and a fourth whose round goes on until each of the three has its answer. Mostly
/// two of them share a round, so one has its answer from the other. Break: let whoever has an answer wait for its turn at a
/// round.
#[test]
fn who_has_an_answer_waits_for_no_later_round() {
    let meet = || {
        let line = Together::<u8, u8>::default();
        let answers = |jobs: Vec<u8>| jobs.iter().map(|job| job + 10).collect::<Vec<_>>();
        let (began, begins) = channel();
        let (left, leaves) = channel();
        let (sent, comes) = channel();
        let one_leaves = || {
            let left = leaves.recv_timeout(Duration::from_secs(20));
            left.expect("whoever has an answer leaves");
        };
        let joins = |job: u8, began: Sender<usize>| {
            let answer = line.done(job, |jobs| {
                began.send(jobs.len()).expect("a listener");
                answers(jobs)
            });
            assert_eq!(answer, Some(job + 10));
        };
        thread::scope(|scope| {
            let (line, answers, joins) = (&line, &answers, &joins);
            let (first, gone) = (began.clone(), left.clone());
            scope.spawn(move || {
                let answer = line.done(1, |jobs| {
                    first.send(jobs.len()).expect("a listener");
                    comes.iter().take(2).for_each(drop);
                    answers(jobs)
                });
                assert_eq!(answer, Some(11));
                gone.send(()).expect("a listener");
            });
            let mut begun = begins.recv().expect("the first round");
            for job in [2, 3] {
                let (began, left, sent) = (began.clone(), left.clone(), sent.clone());
                scope.spawn(move || {
                    sent.send(()).expect("a listener");
                    joins(job, began);
                    left.send(()).expect("a listener");
                });
            }
            while begun < 3 {
                begun += begins.recv().expect("a round");
            }
            let last = line.done(4, |jobs| {
                (0..3).for_each(|_| one_leaves());
                answers(jobs)
            });
            assert_eq!(last, Some(14));
        });
    };
    (0..20).for_each(|_| meet());
}
