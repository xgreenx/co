//! The rehearsal of the watcher's duties: what counts as a fault, what its sandbox lets a program do, and one of this
//! build over a small company's store.

use std::{
    fs,
    io::ErrorKind,
    time::{
        Duration,
        SystemTime,
    },
};

use co_cli::cmd::{
    daemon::untaken::NOBODY_TOOK,
    offer::FREE,
    update::duties::{
        CopyInto as _,
        Fault,
        OldRehearsals,
        Said,
        Worked,
    },
};
use co_core::{
    At,
    Home,
    WATCHER,
};
use co_messages::messages::record::{
    MessageId,
    Record,
    Sent,
};
use co_watch::{
    diskspace::ABOUT_THE_DISK,
    duty::Duty as _,
    lastmerge::{
        ASKS_OF_A_ROW,
        LOOK_IS_YOURS,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

/// The ask that nobody began.
const ASKED: &str = "M-0001";

/// A message of `sender`.
fn sent(sender: &str, text: String) -> Record {
    let at: At = "2026-01-05T10:00:00+00:00".parse().expect("a time");
    Record::Sent(Sent {
        id: "M-0002".parse().expect("an id"),
        at,
        sender: sender.to_owned(),
        name: sender.to_owned(),
        to: vec!["local_lead".to_owned()],
        address: "team-lead".to_owned(),
        text,
        files: Vec::new(),
        meeting: None,
        notice: true,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
    })
}

/// The faults of a rehearsal whose watcher told once of the ask, and then sent `more`.
fn faults(more: impl IntoIterator<Item = Record>) -> Vec<Fault> {
    let told = sent(WATCHER, format!("Nobody has begun {ASKED}."));
    let asked: MessageId = ASKED.parse().expect("an id");
    Said::of([told].into_iter().chain(more)).faults(asked)
}

/// Break: count what a member sent, or the question to a row's owner, with the others.
#[test]
fn eleven_messages_of_the_watcher_are_a_flood() {
    let others = |count: usize| (0..count).map(|n| sent(WATCHER, format!("News {n}.")));
    let rows = (0..30).map(|n| {
        sent(
            WATCHER,
            format!("{ASKS_OF_A_ROW}`Row{n}` of T-0001 is merged:"),
        )
    });
    let member = (0..30).map(|n| sent("local_a", format!("Words {n}.")));

    assert_eq!(faults(others(10).chain(rows).chain(member)), []);
    assert_eq!(faults(others(11)), [Fault::Flood(11)]);
    let said = Said::of(others(2)).to_string();
    assert_eq!(said.lines().count(), 2);
    assert!(said.contains(" to team-lead: News 1."), "{said}");
}

/// Break: take an id that only begins with the ask's for it.
#[test]
fn an_ask_that_nobody_began_is_told_of_once_or_twice() {
    let again = || sent(WATCHER, format!("Nobody has begun {ASKED} yet."));
    let asked: MessageId = ASKED.parse().expect("an id");
    let another = Said::of([sent(WATCHER, format!("Nobody has begun {ASKED}7."))]);

    assert_eq!(faults([again()]), []);
    assert_eq!(faults([again(), again()]), [Fault::ToldAgain(3)]);
    assert_eq!(another.faults(asked), [Fault::Untold]);
}

/// Break: count the questions of all rows together.
#[test]
fn a_row_is_asked_at_most_twice_whether_it_is_done() {
    let ask = |row: &str| {
        sent(
            WATCHER,
            format!("{ASKS_OF_A_ROW}`{row}` of T-0001 is merged:"),
        )
    };

    assert_eq!(faults([ask("A"), ask("A"), ask("B"), ask("B")]), []);
    assert_eq!(
        faults([ask("A"), ask("A"), ask("A"), ask("B")]),
        [Fault::AskedAgain(1)]
    );
}

/// Breaks: count offers with the others; count one row's offers to several members together.
#[test]
fn a_free_row_is_offered_to_a_member_at_most_twice() {
    let offer = |member: &str| {
        // A free row, and the look at a merged one.
        let text = match member {
            "b" => format!("{LOOK_IS_YOURS}`Menu` of T-0001.** What serves holds it."),
            _ => format!("T-0001 row Menu{FREE}developer: run it."),
        };
        let mut offer = sent(WATCHER, text);
        if let Record::Sent(sent) = &mut offer {
            sent.address = member.to_owned();
        }
        offer
    };
    let members: Vec<String> = (0..11).map(|n| format!("local_{n}")).collect();

    assert_eq!(faults(members.iter().map(|member| offer(member))), []);
    assert_eq!(faults([offer("a"), offer("a"), offer("b")]), []);
    for one in ["a", "b"] {
        assert_eq!(
            faults([offer(one), offer(one), offer(one)]),
            [Fault::OfferedAgain(1)]
        );
    }
}

/// Breaks: count either kind with the others; count what several members were told together.
#[test]
fn the_disk_and_rows_that_nobody_took_are_told_to_a_member_at_most_twice() {
    let told = |kind: &str, member: &str| {
        let mut told = sent(WATCHER, format!("{kind}more."));
        if let Record::Sent(sent) = &mut told {
            sent.address = member.to_owned();
        }
        told
    };
    let twice = || {
        let to = |member| [ABOUT_THE_DISK, NOBODY_TOOK].map(|kind| told(kind, member));
        ["a", "a", "b", "b"].into_iter().flat_map(to)
    };
    let others = (0..10).map(|n| sent(WATCHER, format!("News {n}.")));

    assert_eq!(faults(others.chain(twice())), []);
    for kind in [ABOUT_THE_DISK, NOBODY_TOOK] {
        assert_eq!(
            faults(twice().chain([told(kind, "a")])),
            [Fault::Repeated(1)],
            "{kind}"
        );
    }
}

/// Breaks: end the copy at a file that is gone; take a missing folder for an empty one.
#[test]
fn a_copy_passes_over_a_file_that_was_renamed_meanwhile() {
    let folder = TempDir::new().expect("a folder");
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    fs::create_dir_all(from.join("deep")).expect("a folder");
    fs::create_dir(&to).expect("a folder");
    fs::write(from.join("deep/b"), "two").expect("a file");
    let names = ["a.new", "deep"].map(|name| Ok(name.into()));

    from.copy_each(names, &to).expect("the copy");

    assert_eq!(
        fs::read_to_string(to.join("deep/b")).expect("the file"),
        "two"
    );
    let missing = folder.path().join("missing").copy_into(&to.join("missing"));
    assert_eq!(missing.expect_err("no folder").kind(), ErrorKind::NotFound);
}

/// Break: count what the daemon took before it rested.
#[test]
fn a_daemon_at_rest_takes_at_most_a_twentieth_of_a_core() {
    let rest = Duration::from_secs(100);
    let took = |seconds: u64| {
        Worked(Duration::from_secs(30 + seconds)).since(Worked(Duration::from_secs(30)))
    };

    assert_eq!(took(5).restless(rest), None);
    assert_eq!(took(6).restless(rest), Some(Fault::Restless(6)));
}

/// Break: keep it for a day, or for ever.
#[test]
fn the_folder_of_a_failed_rehearsal_goes_after_a_week() {
    let home = TempDir::new().expect("a home");
    let folder = home.path().join(".cache/duties/1");
    fs::create_dir_all(folder.join("h")).expect("a folder");
    let mut old = OldRehearsals::of(&Home::at(home.path()));
    let day = Duration::from_secs(24 * 60 * 60);
    let mut stands_after = |days: u32| {
        let then = Timestamp::try_from(SystemTime::now() + day * days).expect("a time");
        old.pass(&mut (), then).expect("a pass");
        folder.exists()
    };

    assert_eq!([6, 8].map(&mut stands_after), [true, false]);
}

/// macOS alone has the sandbox, and names a daemon's callers.
#[cfg(target_os = "macos")]
mod sandboxed {
    use std::{
        fs,
        net::TcpListener,
        path::{
            Path,
            PathBuf,
        },
        process::{
            Command,
            Stdio,
        },
        time::Duration,
    };

    use co_cli::cmd::update::duties::{
        Company,
        Fault,
        Handover,
        PROFILE,
        Pace,
        Rehearsed,
    };
    use co_core::{
        Home,
        Refusal,
    };
    use co_fixtures::{
        Program as _,
        github::Repo as _,
        renamed::Renamed,
    };
    use tempfile::TempDir;

    use crate::ran::short_home;

    /// Whether `program` with `args` passes in the sandbox of a rehearsal whose home is `home`.
    fn passes(home: &Path, program: &str, args: &[&str]) -> bool {
        let owner = home.parent().expect("whose home it lies in");
        let set = [
            format!("HOME={}", home.display()),
            format!("OWNER={}", owner.display()),
            format!("CHECKOUT={}", home.display()),
            format!("PROGRAM={program}"),
            format!("MEMBER={program}"),
            "GIT=/usr/bin/git".to_owned(),
            "CORE=/usr/libexec/git-core".to_owned(),
        ];
        let mut call = Command::new("/usr/bin/sandbox-exec");
        call.args(["-p", PROFILE]);
        for one in set {
            call.args(["-D", &one]);
        }
        call.arg(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        call.status().expect("a sandbox").success()
    }

    /// Breaks: leave out one of the profile's five `deny` lines.
    #[test]
    fn a_program_in_the_sandbox_reaches_nothing_outside_its_home() {
        let owner = TempDir::new().expect("a home");
        let below = || TempDir::new_in(owner.path()).expect("a folder");
        let (home, outside) = (below(), below());
        let real = |folder: &TempDir| folder.path().canonicalize().expect("its path");
        let (home, outside) = (real(&home), real(&outside));
        let file = |folder: &Path| folder.join("file").display().to_string();
        let server = TcpListener::bind("127.0.0.1:0").expect("a server");
        let port = server.local_addr().expect("its address").port().to_string();
        let mut other = Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .expect("a process");
        let pid = other.id().to_string();

        let wrote = [home.as_path(), &outside]
            .map(|folder| passes(&home, "/usr/bin/touch", &[&file(folder)]));
        for folder in [home.as_path(), &outside] {
            fs::write(file(folder), "x").expect("a file");
        }
        let read = [home.as_path(), &outside]
            .map(|folder| passes(&home, "/bin/cat", &[&file(folder)]));
        let listed = passes(&home, "/bin/ls", &[&outside.display().to_string()]);
        let connected = passes(&home, "/usr/bin/nc", &["-z", "127.0.0.1", &port]);
        let signalled = passes(&home, "/bin/kill", &["-0", &pid]);
        let started = passes(&home, "/usr/bin/env", &["/bin/echo"]);
        other.kill().expect("its end");
        other.wait().expect("its end");

        assert_eq!((wrote, read, listed), ([true, false], [true, false], false));
        assert_eq!((connected, signalled, started), (false, false, false));
    }

    /// A store with a team lead and a developer, and what no copy may hold.
    fn store() -> TempDir {
        let store = TempDir::new().expect("a store");
        for folder in ["staff", "private", "tokens"] {
            fs::create_dir(store.path().join(folder)).expect("a folder");
            fs::write(store.path().join(folder).join("file"), "x").expect("a file");
        }
        let staff = include_str!("duties/staff.jsonl");
        fs::write(store.path().join("staff/events.jsonl"), staff).expect("the staff");
        std::os::unix::fs::symlink("/etc", store.path().join("staff/link"))
            .expect("a link");
        store
    }

    /// A rehearsal under `home` by `program` over a copy of `store`.
    fn rehearsed(
        home: &Path,
        store: &Path,
        program: &Path,
    ) -> Result<Rehearsed, Refusal> {
        let second = Duration::from_secs(1);
        let company = Company {
            home: &Home::at(home),
            store,
            pace: Pace {
                begins: second,
                rests: second * 5,
                tells: second,
                again: second,
            },
        };
        company.rehearse(program)
    }

    /// Breaks: take what the rehearsal lacks for the daemon's end; take the daemon's end for that.
    #[test]
    fn a_rehearsal_that_does_not_run_through_blames_the_daemon_alone_where_it_ended() {
        let company = Renamed::open().expect("a company");
        let program = company.at("bin/co");
        program
            .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
            .expect("the program");
        let (home, store) = (short_home(), store());
        let staff = store.path().join("staff/events.jsonl");
        let whole = fs::read_to_string(&staff).expect("the staff");
        let alone: Vec<&str> = whole
            .lines()
            .filter(|line| !line.contains("\"developer\""))
            .collect();

        fs::write(&staff, alone.join("\n") + "\n").expect("the staff");
        let nobody = rehearsed(home.path(), store.path(), &program);
        fs::write(&staff, whole).expect("the staff");
        fs::write(&program, "no program").expect("a file");
        let ended = rehearsed(home.path(), store.path(), &program).expect("it ran");

        nobody.expect_err("no developer to ask");
        assert_eq!(ended.faults, [Fault::Stopped]);
    }

    /// The daemon of this build serves the copy in the sandbox and takes the ask. Ten minutes are not over, so nobody was
    /// told of it, which it says; the owner's hold stands in the store, and ends in the copy. Breaks: copy the
    /// whole folder; copy links; leave the hold;
    /// name the store's author for the copy's first commit alone.
    #[test]
    fn a_rehearsal_serves_a_copy_and_says_what_it_found() {
        let company = Renamed::open().expect("a company");
        let program = company.at("bin/co");
        program
            .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
            .expect("the program");
        let (home, store) = (short_home(), store());

        let found = rehearsed(home.path(), store.path(), &program).expect("it ran");
        assert_eq!(found.faults, [Fault::Untold]);
        assert!(found.to_string().contains("nobody was told"), "{found}");
        let left: Vec<PathBuf> = fs::read_dir(home.path().join(".cache/duties"))
            .expect("the rehearsals")
            .map(|entry| entry.expect("one").path().join("h/store"))
            .collect();
        let [copy] = left.as_slice() else {
            panic!("one folder stays: {left:?}");
        };
        let there = ["staff/file", "staff/link", "private", "tokens"]
            .map(|name| copy.join(name).exists());
        assert_eq!(there, [true, false, false, false]);
        let staff = fs::read_to_string(copy.join("staff/events.jsonl"))
            .expect("the copy's staff");
        assert!(staff.contains("\"lifted\""), "{staff}");
        assert_eq!(copy.run(&["config", "--local", "user.name"]), "rehearsal");
    }

    /// A record that this build's daemon left, as an older one may have written it, stops the next one's trial by its
    /// duty's name; those left as they were read all. Breaks: take a duty whose turn failed for
    /// one that read; or count nothing.
    #[test]
    fn a_version_reads_the_records_that_the_one_before_left_or_says_whose_it_can_not() {
        let company = Renamed::open().expect("a company");
        let program = company.at("bin/co");
        program
            .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
            .expect("the program");
        let (home, store) = (short_home(), store());
        let folder = home.path().join("r");
        let handover = Handover {
            home: &Home::at(home.path()),
            store: store.path(),
            turns: Duration::from_secs(5),
        };

        let left = handover
            .left_by(&program, &program, &folder)
            .expect("its records");
        assert!(left.read().expect("they read") > 3);
        assert!(!folder.exists());

        let left = handover
            .left_by(&program, &program, &folder)
            .expect("its records");
        let record = left.records().join("reminders.json");
        assert!(record.exists());
        fs::write(record, r#"{"told":7,"posted":[]}"#)
            .expect("a record of another shape");
        let why = left.read().expect_err("it does not read").to_string();
        assert!(
            why.contains("the turn of reminders failed") && why.contains("invalid type"),
            "{why}"
        );
        assert!(folder.exists());
    }

    /// The version before runs by its own settings: a key that only the next one's settings hold stops no trial there.
    /// Here both are this build, so the second daemon refuses the key. Break: give both the next one's settings.
    #[test]
    fn the_version_before_reads_no_setting_of_the_next_one() {
        let (serves, next) = (
            Renamed::open().expect("a company"),
            Renamed::open().expect("a company"),
        );
        let [before, program] = [&serves, &next].map(|company| company.at("bin/co"));
        for program in [&before, &program] {
            program
                .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
                .expect("the program");
        }
        let routing = next.at("build/routing.toml");
        let known = fs::read_to_string(&routing).expect("the settings");
        fs::write(routing, format!("unheard = true\n{known}")).expect("a key more");
        let (home, store) = (short_home(), store());
        let handover = Handover {
            home: &Home::at(home.path()),
            store: store.path(),
            turns: Duration::from_secs(5),
        };

        let left = handover
            .left_by(&before, &program, &home.path().join("r"))
            .expect("its records");
        let why = left
            .read()
            .expect_err("a key that it does not know")
            .to_string();
        assert!(why.contains("unheard"), "{why}");
    }
}
