//! `msg.held` through its served route: the watcher's word of the owner's hold, and of its lift, told once each to the
//! members that run, and asked by a manager alone.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::{
        Arc,
        Condvar,
        LazyLock,
        Mutex,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Refusal,
    Whole as _,
    company::OWNER,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    clock::StoppedAt,
    member_name,
    staff::{
        held,
        hired,
        lifted,
    },
};
use co_messages::{
    answer::{
        Asking,
        Identify,
        Served,
    },
    envelope::{
        HeldRoute,
        MessageId,
        Told,
    },
    members::{
        Reach,
        Staff,
    },
    messages::{
        HELD,
        HoldWords as _,
        LIFTED,
        WATCHER,
        mailroom::{
            History,
            Mailroom,
        },
        record::Wake,
        room::Room,
    },
    msg::held::{
        HaveRows,
        HoldNotices,
        Present,
    },
};
use co_store::{
    called::called,
    roster::{
        Directory,
        Except,
        InHand,
    },
    store::ReadStore,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::mailroom::sent;

const MANAGER: &str = "local_mgr";
const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
/// A developer whose session is down.
const AWAY: &str = "local_away";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
static HIRED: LazyLock<String> = LazyLock::new(|| {
    hired(
        "2026-12-17T10:00:00+00:00",
        "local_dev",
        "dev-1",
        "developer",
    )
});
static HOLD: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T10:40:01.482113+00:00", "u-1", "stop all"));
static LIFT: LazyLock<String> =
    LazyLock::new(|| lifted("2026-12-17T11:10:00.000001+00:00", "u-2", "go on"));
static HOLD_AGAIN: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T12:00:00.500000+00:00", "u-3", "stop again"));

/// The daemon's now, past the hold and the lift.
fn now() -> At {
    "2026-12-17T12:30:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// A manager, a team lead and two developers.
fn directory() -> Directory {
    let names = [
        (MANAGER, "manager"),
        (LEAD, "lead-1"),
        (DEV, "dev-1"),
        (AWAY, "dev-2"),
    ];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [
            ("manager", vec![MANAGER]),
            ("team-lead", vec![LEAD]),
            ("developer", vec![DEV, AWAY]),
        ]
        .into_iter()
        .map(|(role, members)| {
            (
                role.to_owned(),
                members.into_iter().map(str::to_owned).collect(),
            )
        })
        .collect(),
        aliases: Default::default(),
        former: Default::default(),
        staff: Default::default(),
        ..Directory::default()
    }
}

struct Fixed;

impl Staff for Fixed {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(Reach {
            directory: Arc::new(directory()),
        })
    }
}

/// Who runs: the live sessions and the watcher's wakes.
struct Running {
    live: &'static [&'static str],
    waking: &'static [&'static str],
}

impl Present for Running {
    fn live(&self, members: &BTreeSet<String>) -> Result<BTreeSet<String>, Refusal> {
        Ok(members
            .iter()
            .filter(|m| self.live.contains(&m.as_str()))
            .cloned()
            .collect())
    }

    fn wakes(&self) -> Result<BTreeSet<String>, Refusal> {
        Ok(self.waking.iter().map(|m| (*m).to_owned()).collect())
    }
}

/// Every member runs, and an ask that reaches [`Present::live`] waits there, for at most [`Together::WAIT`], until
/// `asks` asks have: those that met there each read the log before any of them posted.
struct Together {
    asks: usize,
    reached: Mutex<usize>,
    met: Condvar,
}

impl Together {
    const WAIT: Duration = Duration::from_secs(1);

    fn of(asks: usize) -> Together {
        Together {
            asks,
            reached: Mutex::new(0),
            met: Condvar::new(),
        }
    }
}

impl Present for Together {
    fn live(&self, members: &BTreeSet<String>) -> Result<BTreeSet<String>, Refusal> {
        let mut reached = self.reached.lock().whole();
        *reached += 1;
        self.met.notify_all();
        let (met, _) = self
            .met
            .wait_timeout_while(reached, Together::WAIT, |reached| *reached < self.asks)
            .whole();
        drop(met);
        Ok(members.clone())
    }

    fn wakes(&self) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

/// Those with a row to work on; none where nobody can tell.
struct Rows(Option<&'static [&'static str]>);

impl HaveRows for Rows {
    fn with_rows(&self) -> Result<BTreeSet<String>, Refusal> {
        let rows = self
            .0
            .ok_or_else(|| Refusal::new("the plan does not read"))?;
        Ok(rows.iter().map(|member| (*member).to_owned()).collect())
    }

    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal> {
        panic!("a lift asks who has a row to go on with")
    }
}

/// The member a peer asks as.
struct As(&'static str);

impl Identify for As {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        let member = self.0.parse().unwrap_or_else(|e| panic!("{e}"));
        Ok(Asking {
            name: member_name(directory().label(self.0)),
            session: self.0.parse().unwrap_or_else(|e| panic!("{e}")),
            member,
        })
    }
}

/// A store whose roster the test writes, and a mailroom beside it.
struct Desk {
    folder: TempDir,
    room: Arc<Room>,
    rows: Arc<Rows>,
}

impl Desk {
    fn new() -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let start = now() - Duration::from_secs(6 * 3600);
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, start)
            .unwrap_or_else(|e| panic!("{e}"));
        Desk {
            folder,
            room: Arc::new(Room::of(mailroom)),
            rows: Arc::new(Rows(Some(&[MANAGER, LEAD, DEV, AWAY]))),
        }
    }

    /// The roster's log, holding `lines`.
    fn roster(&self, lines: &[&str]) {
        let staff = self.folder.path().join("store/staff");
        fs::create_dir_all(&staff).unwrap_or_else(|e| panic!("{e}"));
        let log: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(staff.join("events.jsonl"), log).unwrap_or_else(|e| panic!("{e}"));
    }

    /// `msg.held` asked by `member` at [`now`] while `running` runs.
    fn ask(
        &self,
        member: &'static str,
        running: Running,
    ) -> Result<Option<Told>, String> {
        self.ask_at(member, running, now())
    }

    /// `msg.held` asked by `member` at `at` while `running` runs.
    fn ask_at(
        &self,
        member: &'static str,
        running: Running,
        at: At,
    ) -> Result<Option<Told>, String> {
        Desk::answer(&self.route(member, Arc::new(running), at))
    }

    /// The daemon's `msg.held` over this desk, asked by `member` at `at` while `present` runs.
    fn route(
        &self,
        member: &'static str,
        present: Arc<dyn Present>,
        at: At,
    ) -> Served<HeldRoute, HoldNotices> {
        Served::<HeldRoute, _>::of(self.told_by(present, at), Arc::new(As(member)))
    }

    /// What tells the members at `at` while `present` runs.
    fn told_by(&self, present: Arc<dyn Present>, at: At) -> HoldNotices {
        HoldNotices {
            room: Arc::clone(&self.room),
            staff: Arc::new(Fixed),
            store: Arc::new(ReadStore::folder(self.folder.path().join("store"))),
            present,
            rows: self.rows.clone(),
            clock: Arc::new(StoppedAt(at.into())),
            turn: Mutex::new(()),
        }
    }

    /// One ask of `route`.
    fn answer(route: &Served<HeldRoute, HoldNotices>) -> Result<Option<Told>, String> {
        match route.handle(&CALLER, HeldRoute::NAME, RawValue::NULL) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}")))
            }
            Reply::Refused(reason) => Err(reason),
        }
    }

    /// The task `id` with a plan of open `rows`, each its name and its owner.
    fn plans(&self, id: &str, rows: &[(&str, &str)]) {
        let folder = self.folder.path().join("store").join(id);
        fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let opened = r#"{"v": 1, "at": "2026-12-17T09:00:00+00:00", "kind": "created", "session": "local_mgr", "title": "A task", "repos": ["ada/company"]}"#;
        fs::write(folder.join("events.jsonl"), format!("{opened}\n"))
            .unwrap_or_else(|e| panic!("{e}"));
        let rows = rows.iter().map(|(name, owner)| {
            format!("| {name}: its part | {owner} |  | 1 | open |\n")
        });
        let plan = format!(
            "| task | owner | after | points | state |\n|---|---|---|---|---|\n{}",
            rows.collect::<String>()
        );
        fs::write(folder.join("plan.md"), plan).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Each member's notices with how each came, oldest first.
    fn wakes(&self, member: &str) -> Vec<Option<Wake>> {
        let written = self.room.read(Mailroom::written);
        let sent = written.messages(member).unwrap_or_else(|e| panic!("{e}"));
        sent.into_iter().map(|sent| sent.wake).collect()
    }

    /// Every watcher's notice in the log, oldest first, as (text, recipients).
    fn notices(&self) -> Vec<(String, Vec<String>)> {
        let written = self.room.read(Mailroom::written);
        let mut seen: Vec<(MessageId, String, Vec<String>)> = [MANAGER, LEAD, DEV, AWAY]
            .iter()
            .flat_map(|member| written.messages(member).unwrap_or_else(|e| panic!("{e}")))
            .filter(|sent| sent.sender == WATCHER)
            .map(|sent| (sent.id, sent.text, sent.to))
            .collect();
        seen.sort();
        seen.dedup();
        seen.into_iter().map(|(_, text, to)| (text, to)).collect()
    }
}

/// A hold posts HELD once to each live member and each member a wake runs for, never to the manager
/// who asks, as one notice to every live member.
#[test]
fn a_hold_posts_held_once_to_each_live_member_and_each_woken_one() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let running = Running {
        live: &[MANAGER, DEV],
        waking: &[LEAD],
    };
    let told = desk.ask(MANAGER, running).unwrap_or_else(|e| panic!("{e}"));
    let told = told.unwrap_or_else(|| panic!("no notice posted"));
    assert_eq!(told.address, "every live member");
    let to: Vec<&str> = told.sent.to.iter().map(|r| r.session.as_str()).collect();
    assert_eq!(to, [DEV, LEAD]);
    let names: Vec<&str> = told.sent.to.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["dev-1", "lead-1"]);
    let sent = desk.room.logged(told.sent.id);
    assert_eq!(
        (sent.text.as_str(), sent.notice, sent.at),
        (HELD.as_str(), true, now())
    );
    assert_eq!(sent.address, "every live member");
}

/// A repeat ask under the same hold posts nothing, whoever runs by then.
#[test]
fn a_repeat_ask_posts_nothing() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let first = desk.ask(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[],
        },
    );
    assert!(first.is_ok_and(|told| told.is_some()));
    let again = desk.ask(
        MANAGER,
        Running {
            live: &[DEV, LEAD],
            waking: &[AWAY],
        },
    );
    assert_eq!(again, Ok(None));
    assert_eq!(desk.notices(), [(HELD.to_owned(), vec![DEV.to_owned()])]);
}

/// Asks that come at once, as the manager's retries may, post one notice between them: the second reads the log only
/// once the first has posted.
#[test]
fn asks_at_once_post_one_notice() {
    const ASKS: usize = 2;
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let route = desk.route(MANAGER, Arc::new(Together::of(ASKS)), now());
    let posted = thread::scope(|scope| {
        let asks: Vec<_> = (0..ASKS)
            .map(|_| scope.spawn(|| Desk::answer(&route)))
            .collect();
        asks.into_iter()
            .map(|ask| ask.join().unwrap_or_else(|_| panic!("an ask panicked")))
            .filter(|told| matches!(told, Ok(Some(_))))
            .count()
    });
    assert_eq!(posted, 1);
    assert_eq!(
        desk.notices(),
        [(
            HELD.to_owned(),
            vec![AWAY.to_owned(), DEV.to_owned(), LEAD.to_owned()]
        )]
    );
}

/// A developer's ask is refused and posts nothing.
#[test]
fn a_developer_s_ask_is_refused() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let refused = desk.ask(
        DEV,
        Running {
            live: &[DEV, LEAD],
            waking: &[],
        },
    );
    assert_eq!(
        refused,
        Err(format!(
            "the word of {OWNER}'s hold belongs to the {} or a {}",
            called("manager"),
            called("team-lead")
        ))
    );
    assert_eq!(desk.notices(), []);
}

/// A team lead's ask tells the members of the hold it wrote, but for the lead. Break: leave the word to the manager
/// alone, and the lead's hold reaches nobody.
#[test]
fn a_team_lead_s_ask_tells_the_members() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let told = desk.ask(
        LEAD,
        Running {
            live: &[MANAGER, LEAD, DEV],
            waking: &[],
        },
    );
    let told = told
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("no notice posted"));
    let to: Vec<&str> = told.sent.to.iter().map(|r| r.session.as_str()).collect();
    assert_eq!(to, [DEV, MANAGER]);
}

/// A lift posts LIFTED to the live members and to each one told of the hold, whose session may have ended since: one
/// member alone is the address.
#[test]
fn a_lift_posts_lifted_to_those_told() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let held = desk.ask(
        MANAGER,
        Running {
            live: &[AWAY],
            waking: &[],
        },
    );
    assert!(held.is_ok_and(|told| told.is_some_and(|told| told.address == AWAY)));
    desk.roster(&[&HIRED, &HOLD, &LIFT]);
    let lifted = desk.ask(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[LEAD],
        },
    );
    let lifted = lifted
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("no lift posted"));
    let to: Vec<&str> = lifted.sent.to.iter().map(|r| r.session.as_str()).collect();
    assert_eq!(
        to,
        [AWAY, DEV],
        "the told one and the live one; a wake hears a lift only if told"
    );
    assert_eq!(
        desk.ask(
            MANAGER,
            Running {
                live: &[DEV],
                waking: &[]
            }
        ),
        Ok(None)
    );
    assert_eq!(
        desk.notices(),
        [
            (HELD.to_owned(), vec![AWAY.to_owned()]),
            (LIFTED.to_owned(), vec![AWAY.to_owned(), DEV.to_owned()])
        ]
    );
}

/// The next hold is told again, though the last one's word went out: each hold is told once.
#[test]
fn the_next_hold_is_told_again() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let during = "2026-12-17T10:45:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"));
    let first = desk.ask_at(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[],
        },
        during,
    );
    assert!(first.is_ok_and(|told| told.is_some()));
    desk.roster(&[&HIRED, &HOLD, &LIFT, &HOLD_AGAIN]);
    let again = desk.ask(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[],
        },
    );
    assert!(again.is_ok_and(|told| told.is_some_and(|told| told.address == DEV)));
    assert_eq!(
        desk.notices(),
        [
            (HELD.to_owned(), vec![DEV.to_owned()]),
            (HELD.to_owned(), vec![DEV.to_owned()])
        ]
    );
}

/// The ask right after `co staff hold` wrote the hold falls in the hold's own second, which the notice's `at` keeps
/// to the second: a repeat ask still finds it told.
#[test]
fn a_word_told_in_the_hold_s_own_second_counts_as_told() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let same = "2026-12-17T10:40:01+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"));
    let first = desk.ask_at(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[],
        },
        same,
    );
    assert!(first.is_ok_and(|told| told.is_some()));
    assert_eq!(
        desk.ask_at(
            MANAGER,
            Running {
                live: &[DEV],
                waking: &[]
            },
            same
        ),
        Ok(None)
    );
    desk.roster(&[&HIRED, &HOLD, &LIFT]);
    let lifted = desk.ask(
        MANAGER,
        Running {
            live: &[],
            waking: &[],
        },
    );
    let to = lifted.map(|told| {
        told.map(|told| {
            told.sent
                .to
                .into_iter()
                .map(|r| r.session.to_string())
                .collect()
        })
    });
    assert_eq!(
        to,
        Ok(Some(vec![DEV.to_owned()])),
        "the lift reaches the one told in that second"
    );
}

/// A roster that never held refuses, and a hold no one but the manager runs under posts nothing.
#[test]
fn nothing_to_tell_posts_nothing() {
    let desk = Desk::new();
    desk.roster(&[&HIRED]);
    let never = desk.ask(
        MANAGER,
        Running {
            live: &[DEV],
            waking: &[],
        },
    );
    assert_eq!(never, Err(format!("{OWNER} has held no work to tell of")));
    desk.roster(&[&HIRED, &HOLD]);
    assert_eq!(
        desk.ask(
            MANAGER,
            Running {
                live: &[MANAGER],
                waking: &[]
            }
        ),
        Ok(None)
    );
    assert_eq!(desk.notices(), []);
}

/// Break: leave out the manager as for its own command, and it goes on working under a hold it never typed.
#[test]
fn a_hold_the_manager_did_not_write_reaches_the_manager_too() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &HOLD]);
    let running = Running {
        live: &[MANAGER, DEV],
        waking: &[],
    };
    let notices = desk.told_by(Arc::new(running), now());
    assert!(notices.tell(None).expect("the notice").is_some());
    let heard = vec![DEV.to_owned(), MANAGER.to_owned()];
    let told = desk.notices().into_iter().map(|(text, mut to)| {
        to.sort();
        (text, to)
    });
    assert_eq!(told.collect::<Vec<_>>(), [(HELD.clone(), heard)]);
    assert_eq!(notices.tell(None).expect("once"), None);
}

/// A hold line that lets the row `T-0001/Row` go on.
fn held_but(when: &str, entry: &str) -> String {
    held_but_for(when, entry, "T-0001/Row")
}

/// A hold line that lets `named`, a row or a task, go on.
fn held_but_for(when: &str, entry: &str, named: &str) -> String {
    held(when, entry, "stop all but one").replacen(
        '}',
        &format!(r#", "except": ["{named}"]}}"#),
        1,
    )
}

/// Breaks: tell every member of a changed list; or read the owner of a row that starts alone, and the one whose row stops
/// goes on; or hold a list against the one before it, and what changed while nobody was told is lost.
#[test]
fn a_changed_list_is_told_to_those_whose_rows_it_changes() {
    let desk = Desk::new();
    desk.plans("T-0001", &[("Row", "dev-1"), ("Free", "free (developer)")]);
    desk.plans("T-0002", &[("Page", "dev-2")]);
    let everyone = || Running {
        live: &[MANAGER, DEV, LEAD, AWAY],
        waking: &[],
    };
    let first = held_but_for("2026-12-17T10:40:01.482113+00:00", "u-1", "T-0001/Free");
    desk.roster(&[&HIRED, &first]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    let all = [DEV, LEAD, AWAY].map(|member| desk.wakes(member));
    assert_eq!(
        all,
        [const { [Some(Wake::Now)] }; 3],
        "a hold's first word prompts everybody"
    );

    let whole = held_but_for("2026-12-17T11:00:00.500000+00:00", "u-2", "T-0001");
    desk.roster(&[&HIRED, &first, &whole]);
    let told = desk
        .ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    let told = told.unwrap_or_else(|| panic!("nobody was told"));
    assert_eq!(told.address, DEV);
    assert_eq!(desk.wakes(DEV), [Some(Wake::Now), Some(Wake::Now)]);
    assert_eq!([AWAY, LEAD].map(|member| desk.wakes(member).len()), [1, 1]);
    assert_eq!(
        desk.ask(MANAGER, everyone()),
        Ok(None),
        "each list is told once"
    );

    let unheard = held_but_for(
        "2026-12-17T11:30:00.500000+00:00",
        "u-n",
        r#"T-0001/Row", "T-0002"#,
    );
    desk.roster(&[&HIRED, &first, &whole, &unheard]);
    let without_away = Running {
        live: &[MANAGER, DEV, LEAD],
        waking: &[],
    };
    assert_eq!(
        desk.ask(MANAGER, without_away),
        Ok(None),
        "one row it changes is nobody's, and the owner of the other is away"
    );

    let other = held_but_for("2026-12-17T12:00:00.500000+00:00", "u-3", "T-0002");
    desk.roster(&[&HIRED, &first, &whole, &unheard, &other]);
    let told = desk
        .ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    let told = told.unwrap_or_else(|| panic!("nobody was told"));
    let prompted: Vec<&str> = told.sent.to.iter().map(|to| to.session.as_str()).collect();
    assert_eq!(
        prompted,
        [AWAY, DEV],
        "one row starts since the list told last, the other stops"
    );
}

/// Breaks: name every row that goes on, or one that nobody owns; tell the same rows twice; take what was told for the list before it, and a row let
/// go later is told with the one before; or tell a member whose rows it leaves as they are.
#[test]
fn a_row_let_go_is_told_by_its_name_alone() {
    let desk = Desk::new();
    desk.plans(
        "T-0001",
        &[
            ("Row", "dev-1"),
            ("Lamp", "dev-1"),
            ("Till", "dev-1"),
            ("Free", "free (developer)"),
        ],
    );
    let let_go = |when: &str, row: &str| {
        format!(
            r#"{{"kind": "letgo", "at": "{when}", "entry": "u-2", "words": "go on", "rows": ["T-0001/{row}"]}}"#
        )
    };
    let first = held_but_for("2026-12-17T10:40:01.482113+00:00", "u-1", "T-0001/Row");
    let lamp = let_go("2026-12-17T11:00:00.500000+00:00", "Lamp");
    let till = let_go("2026-12-17T11:10:00.500000+00:00", "Till");
    let word = |row: &str| {
        format!(
            "{OWNER} lets go on too: T-0001/{row}. What was stopped beside stays stopped until the lift."
        )
    };
    let told = || desk.notices().pop().map(|(text, _)| text);

    desk.roster(&[&HIRED, &first]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    desk.roster(&[&HIRED, &first, &lamp]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(told(), Some(word("Lamp")));
    assert_eq!(desk.wakes(DEV), [Some(Wake::Now), Some(Wake::Now)]);
    assert_eq!(desk.wakes(LEAD), [Some(Wake::Now)]);
    assert_eq!(desk.ask(MANAGER, everyone()), Ok(None));

    let free = let_go("2026-12-17T11:05:00.500000+00:00", "Free");
    desk.roster(&[&HIRED, &first, &lamp, &free]);
    assert_eq!(desk.ask(MANAGER, everyone()), Ok(None));
    desk.roster(&[&HIRED, &first, &lamp, &free, &till]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(told(), Some(word("Till")));
    assert_eq!(desk.ask(MANAGER, everyone()), Ok(None));
}

/// Every member running.
/// Breaks: prompt a member that has neither a row to work on nor an ask to answer; let one of those wait for its next
/// message; or tell the others nothing.
#[test]
fn a_lift_prompts_those_with_work_and_reaches_the_others_with_their_next_message() {
    let mut desk = Desk::new();
    desk.rows = Arc::new(Rows(Some(&[DEV])));
    desk.room
        .add(vec![sent(1, DEV, LEAD)])
        .unwrap_or_else(|e| panic!("{e}"));
    desk.roster(&[&HIRED, &HOLD, &LIFT]);
    let running = Running {
        live: &[LEAD, DEV, AWAY],
        waking: &[],
    };
    let told = desk.ask(MANAGER, running).unwrap_or_else(|e| panic!("{e}"));
    let address = told.map(|told| told.address);
    assert_eq!(
        address.as_deref(),
        Some(
            "each member with work to go on with; the others read it with their next message"
        )
    );
    let lifts = [LEAD, DEV, AWAY].map(|member| desk.wakes(member).pop().flatten());
    assert_eq!(lifts, [Some(Wake::Now), Some(Wake::Now), Some(Wake::Ride)]);
    let again = Running {
        live: &[LEAD, DEV, AWAY],
        waking: &[],
    };
    assert_eq!(desk.ask(MANAGER, again), Ok(None), "the lift is told once");
}

/// Break: take rows that do not read for none, and whoever had work rests on.
#[test]
fn a_lift_prompts_everybody_where_the_rows_do_not_read() {
    let mut desk = Desk::new();
    desk.rows = Arc::new(Rows(None));
    desk.roster(&[&HIRED, &HOLD, &LIFT]);
    let running = Running {
        live: &[DEV, AWAY],
        waking: &[],
    };
    let told = desk.ask(MANAGER, running).unwrap_or_else(|e| panic!("{e}"));
    assert!(told.is_some());
    let lifts = [DEV, AWAY].map(|member| desk.wakes(member).pop().flatten());
    assert_eq!(lifts, [Some(Wake::Now); 2]);
}

fn everyone() -> Running {
    Running {
        live: &[MANAGER, DEV, LEAD],
        waking: &[],
    }
}

/// Break: pick the word by whether a hold stops every turn, and a hold with exceptions is told as the lift.
#[test]
fn a_hold_with_exceptions_is_told_with_its_rows() {
    let desk = Desk::new();
    desk.roster(&[&HIRED, &held_but("2026-12-17T10:40:01.482113+00:00", "u-1")]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    let texts: Vec<String> = desk.notices().into_iter().map(|(text, _)| text).collect();
    assert_eq!(texts, [Except::from(["T-0001/Row".to_owned()]).held_but()]);
}

/// Breaks: count a word as told when it went out at any time since the first hold, and a full stop said again after
/// one with exceptions reaches nobody; or take a full stop for a changed list, and it prompts nobody.
#[test]
fn a_full_hold_after_one_with_exceptions_is_told() {
    let desk = Desk::new();
    let but = held_but("2026-12-17T11:00:00.500000+00:00", "u-2");
    desk.roster(&[&HIRED, &HOLD]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    desk.roster(&[&HIRED, &HOLD, &but]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    desk.roster(&[&HIRED, &HOLD, &but, &HOLD_AGAIN]);
    let told = desk
        .ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        told.is_some(),
        "the second full stop reached nobody: {:?}",
        desk.notices()
    );
    assert_eq!(
        desk.wakes(DEV).last(),
        Some(&Some(Wake::Now)),
        "it ends every turn"
    );
}

/// Break: take a list after a stop of every turn for a changed one, and those without a row never hear that turns run
/// again.
#[test]
fn a_list_after_a_stop_of_every_turn_prompts_everybody() {
    let desk = Desk::new();
    desk.plans("T-0001", &[("Row", "dev-1")]);
    desk.roster(&[&HIRED, &HOLD]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    let but = held_but("2026-12-17T11:00:00.500000+00:00", "u-2");
    desk.roster(&[&HIRED, &HOLD, &but]);
    desk.ask(MANAGER, everyone())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        [DEV, LEAD].map(|member| desk.wakes(member)),
        [const { [Some(Wake::Now), Some(Wake::Now)] }; 2]
    );
}

/// Break: let the lift reach only those told of a full hold, and a member told of a hold with exceptions, whose
/// session ended since, never hears the lift.
#[test]
fn the_lift_of_a_hold_with_exceptions_reaches_those_told_of_it() {
    let desk = Desk::new();
    let but = held_but("2026-12-17T10:40:01.482113+00:00", "u-1");
    desk.roster(&[&HIRED, &but]);
    let away = Running {
        live: &[AWAY],
        waking: &[],
    };
    desk.ask(MANAGER, away).unwrap_or_else(|e| panic!("{e}"));
    desk.roster(&[&HIRED, &but, &LIFT]);
    let none = Running {
        live: &[],
        waking: &[],
    };
    let lifted = desk.ask(MANAGER, none).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        lifted.is_some_and(|told| told.address == AWAY),
        "{:?}",
        desk.notices()
    );
}
