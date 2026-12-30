//! `lanes.toml`: what the queue starts, which reasons go ahead, and the lane of a command.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    Home,
    Repo,
    TestCommand,
};
use co_fixtures::github::Repo as _;
use co_run::{
    Files,
    Front,
    Lane,
    Lanes,
    NamedTests,
    OfPush,
    Places,
    What,
    WholeRun,
};
use jiff::SignedDuration;
use tempfile::TempDir;

use crate::Machine;

const SETTINGS: &str = r#"
programs = ["cargo test", "cargo check", "all-tests"]

[front.pin]

[front.measurement]
alone = true
part = "20m"

[repo."ada/engine"]
run = "build/run.sh"
away = "build/away.sh"
ci = { check = "ci", covers = ["cargo test", "cargo clippy --locked -- -D warnings"] }
push = [["cargo check", "all-tests --quick"], ["cargo test --workspace"]]
"#;

fn lanes() -> Lanes {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("lanes.toml"), SETTINGS).expect("the settings");
    Lanes::of(&Build::at(folder.path())).expect("they read")
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn only_a_listed_program_with_its_first_word_starts() {
    let lanes = lanes();
    for line in ["cargo test -p engine", "cargo check", "all-tests"] {
        assert!(lanes.admits(&words(line)).is_ok(), "{line}");
    }
    for line in [
        "cargo publish",
        "cargo +nightly test",
        "cargo",
        "forge script Deploy",
        "/usr/bin/cargo test",
        "sh -c all-tests",
    ] {
        assert!(lanes.admits(&words(line)).is_err(), "{line}");
    }
}

/// Breaks: have a company name the programs that run tests; let one be started by hand where the queue starts it; or name one
/// twice in a refusal.
#[test]
fn a_queue_whose_settings_name_no_program_starts_tests() {
    let folder = TempDir::new().expect("a folder");
    let read = |settings: &str| {
        fs::write(folder.path().join("lanes.toml"), settings).expect("the settings");
        Lanes::of(&Build::at(folder.path())).expect("they read")
    };
    let bare = read("by_hand = []\n");
    for one in TestCommand::ALL {
        let run = words(&format!("{} --quiet", one.words()));
        assert!(bare.admits(&run).is_ok(), "{one:?}");
        assert!(bare.queues(&run), "{one:?}");
    }
    assert!(bare.admits(&words("cargo check")).is_err());

    let refused = lanes()
        .admits(&words("cargo publish"))
        .expect_err("a refusal");
    let refused = refused.to_string();
    assert_eq!(refused.matches("cargo test").count(), 1, "{refused}");
    assert!(
        refused.contains("bun run test, cargo check, all-tests."),
        "{refused}"
    );
}

/// Breaks: end a proof for its silence too; or end any run where the settings say nothing.
#[test]
fn a_run_may_be_silent_as_long_as_the_settings_say() {
    let folder = TempDir::new().expect("a folder");
    let silent = "programs = [\"cargo test\", \"tamarin-prover\"]\n[silent]\nafter = \"10m\"\nbut = [\"tamarin-prover\"]\n";
    fs::write(folder.path().join("lanes.toml"), silent).expect("the settings");
    let limited = Lanes::of(&Build::at(folder.path())).expect("they read");
    for (settings, line, silence) in [
        (
            &limited,
            "cargo test -p engine",
            Some(SignedDuration::from_mins(10)),
        ),
        (&limited, "tamarin-prover --prove", None),
        (&lanes(), "cargo test -p engine", None),
    ] {
        assert_eq!(settings.silence(&words(line)), silence, "{line}");
    }
}

#[test]
fn a_run_goes_ahead_for_a_listed_reason_alone() {
    let lanes = lanes();
    assert_eq!(lanes.front("pin").ok(), Some(Front::default()));
    assert_eq!(
        lanes.front("measurement").ok(),
        Some(Front {
            alone: true,
            part: Some(SignedDuration::from_mins(20))
        })
    );
    assert!(lanes.front("hurry").is_err());
}

#[test]
fn one_run_of_the_main_lane_goes_at_once_unless_the_settings_name_more() {
    assert_eq!(lanes().places(), Places::default());
    let folder = TempDir::new().expect("a folder");
    let file = folder.path().join("lanes.toml");
    fs::write(&file, format!("main = 2\n{SETTINGS}")).expect("the settings");
    assert_eq!(
        Lanes::of(&Build::at(folder.path()))
            .expect("they read")
            .places()
            .main
            .get(),
        2
    );
    fs::write(&file, format!("main = 0\n{SETTINGS}")).expect("the settings");
    assert!(Lanes::of(&Build::at(folder.path())).is_err());
}

#[test]
fn a_repository_s_runs_start_through_its_script() {
    let lanes = lanes();
    let script = |repo: &str, lane: Lane| {
        lanes
            .script(&repo.parse().expect("a repository"), lane)
            .cloned()
    };
    assert_eq!(
        script("ada/engine", Lane::Short),
        Some(PathBuf::from("build/run.sh"))
    );
    assert_eq!(
        script("ada/engine", Lane::Main),
        Some(PathBuf::from("build/run.sh"))
    );
    assert_eq!(
        script("ada/engine", Lane::Away),
        Some(PathBuf::from("build/away.sh"))
    );
    assert_eq!(script("ada/other", Lane::Away), None);
}

#[test]
fn a_company_without_the_settings_has_no_queue() {
    let folder = TempDir::new().expect("a folder");
    assert!(Lanes::of(&Build::at(folder.path())).is_err());
}

#[test]
fn tests_by_name_and_the_check_of_one_crate_are_short() {
    for line in [
        "cargo test -p engine a_name",
        "cargo test --package=engine --test suite a_name -- --exact",
        "cargo test --workspace --test suite a_name",
        "cargo test --locked --workspace --test suite a_name -- --exact",
        "cargo test --workspace --test=suite a_name",
        "cargo test -p=engine a_name",
        "cargo check -p engine",
    ] {
        assert_eq!(Lane::of(&words(line)), Lane::Short, "{line}");
    }
    for line in [
        "cargo test -p engine",
        "cargo test -p engine --test suite",
        "cargo test -p engine --target-dir t",
        "cargo test -p engine --manifest-path engine/Cargo.toml",
        "cargo test a_name",
        "cargo test -p engine -p wheel a_name",
        "cargo test --workspace -p engine a_name",
        "cargo test --workspace a_name",
        "cargo test --workspace --test suite",
        "cargo test --workspace --test s* a_name",
        "cargo test --workspace --test suite --test other a_name",
        "cargo test --workspace --test suite --bins a_name",
        "cargo test --workspace --test=suite",
        "cargo test --workspace --test=s* a_name",
        "cargo test --workspace --test=suite --test other a_name",
        "cargo test --workspace --test=suite --bin=engine a_name",
        "cargo test --workspace -p engine --test suite a_name",
        "cargo check --workspace -p engine",
        "cargo check",
        "cargo build -p engine",
        "all-tests -p engine a_name",
    ] {
        assert_eq!(Lane::of(&words(line)), Lane::Main, "{line}");
    }
}

/// Breaks: start the steps of the settings as one; ask nothing of a repository without the setting; name what the queue does
/// not start; or put the manifests' own checks before what the settings say.
#[test]
fn a_push_is_checked_as_the_settings_say_or_else_as_its_manifest_asks() {
    let lanes = lanes();
    let clone = TempDir::new().expect("a folder");
    let push = |repo: Option<&str>| {
        let repo: Option<Repo> = repo.map(|repo| repo.parse().expect("a repository"));
        lanes.push(clone.path(), repo.as_ref())
    };
    let steps = [
        vec![words("cargo check"), words("all-tests --quick")],
        vec![words("cargo test --workspace")],
    ];
    assert_eq!(push(Some("ada/engine")), steps);
    assert_eq!(push(Some("ada/other")).len(), 0);
    fs::write(clone.path().join("Cargo.toml"), "").expect("a manifest");
    // The queue starts no Clippy here.
    let tests = [vec![words("cargo test --workspace --no-fail-fast")]];
    assert_eq!(push(Some("ada/other")), tests);
    assert_eq!(push(None), tests);
}

/// Breaks: name a check that the queue starts; or name one where the settings say what checks a push.
#[test]
fn a_check_that_the_manifest_asks_for_and_the_queue_does_not_start_is_named() {
    let lanes = lanes();
    let clone = TempDir::new().expect("a folder");
    let leaves = |repo: &str| {
        let repo = repo.parse().expect("a repository");
        lanes.push_leaves(clone.path(), Some(&repo))
    };
    assert_eq!(leaves("ada/other"), [""; 0]);
    fs::write(clone.path().join("Cargo.toml"), "").expect("a manifest");
    let clippy = ["cargo clippy --workspace --all-targets"];
    assert_eq!(leaves("ada/other"), clippy);
    assert_eq!(lanes.push_leaves(clone.path(), None), clippy);
    assert_eq!(leaves("ada/engine"), [""; 0]);
}

/// Break: say here what Clippy finds in a run that is no check of a push, in a repository that the settings do not name, or
/// for another command.
#[test]
fn clippy_of_a_push_is_said_here_where_the_settings_say_so() {
    let folder = TempDir::new().expect("a folder");
    let here = format!("{SETTINGS}clippy = \"here\"\n");
    fs::write(folder.path().join("lanes.toml"), here).expect("the settings");
    let lanes = Lanes::of(&Build::at(folder.path())).expect("they read");
    let machine = Machine::new();
    let check = |repo: &str, line: &str, push: Option<OfPush>| What {
        repo: Some(repo.parse().expect("a repository")),
        lane: Lane::Away,
        push,
        ..machine.what(&line.split(' ').collect::<Vec<_>>())
    };
    let of_push = Some(OfPush::Checks(1));
    let clippy = "cargo clippy --workspace";
    assert!(lanes.says_here(&check("ada/engine", clippy, of_push.clone())));
    for other in [
        check("ada/engine", clippy, None),
        check("ada/engine", "cargo test", of_push.clone()),
        check("ada/other", clippy, of_push.clone()),
        What {
            lane: Lane::Main,
            ..check("ada/engine", clippy, of_push)
        },
    ] {
        assert!(!lanes.says_here(&other), "{other:?}");
    }
}

/// Breaks: ask the other machine for a repository that the settings keep here, or without a machine; leave a push of one
/// that it reads to the queue; or answer by the index a command that asks for other code, or for more, than that was built of.
#[test]
fn clippy_of_a_push_comes_from_the_machine_that_reads_its_repository() {
    let folder = TempDir::new().expect("a folder");
    let lanes = |leaves: &str| {
        let text = format!(
            "programs = [\"cargo\"]\n[leaves]\nunseen = []\nthreads = 4\n{leaves}"
        );
        fs::write(folder.path().join("lanes.toml"), text).expect("the settings");
        Lanes::of(&Build::at(folder.path())).expect("they read")
    };
    let [engine, other] = ["ada/engine", "ada/other"]
        .map(|repo| repo.parse::<Repo>().expect("a repository"));
    let away = lanes("machine = \"server\"\nhere = [\"ada/other\"]\n");
    let (_, machine) = away.reads(&engine).expect("it is read there");
    assert_eq!(machine, Path::new("server"));
    assert!(away.has_clippy_here(&engine));
    assert!(away.reads(&other).is_none() && !away.has_clippy_here(&other));
    let machine = Machine::new();
    let says = |line: &str| {
        away.says_here(&What {
            repo: Some(engine.clone()),
            lane: Lane::Away,
            push: Some(OfPush::Checks(1)),
            ..machine.what(&line.split(' ').collect::<Vec<_>>())
        })
    };
    assert!(says(
        "cargo clippy --workspace --all-targets --locked -- -D warnings"
    ));
    for more in [
        "cargo clippy --all-targets --all-features -- -D warnings",
        "cargo clippy --workspace --exclude tool -- -D warnings",
        "cargo clippy --manifest-path rust/Cargo.toml -- -D warnings",
        "cargo clippy --workspace -- -D warnings -D clippy::pedantic",
        "cargo clippy --workspace",
    ] {
        assert!(!says(more), "{more}");
    }
    let nowhere = lanes("");
    assert!(nowhere.reads(&engine).is_none() && !nowhere.has_clippy_here(&engine));
}

#[test]
fn a_check_answers_the_programs_it_covers_in_its_repository_alone() {
    let lanes = lanes();
    let check = |repo: &str, line: &str| {
        let repo = repo.parse().expect("a repository");
        lanes.ci(&repo, &words(line)).map(|ci| ci.check.clone())
    };
    assert_eq!(
        check("ada/engine", "cargo test -p engine"),
        Some("ci".to_owned())
    );
    assert_eq!(
        check("ada/engine", "cargo test --locked --test suite"),
        Some("ci".to_owned())
    );
    for changed in [
        "-- --ignored",
        "--release",
        "--features slow",
        "--manifest-path other/Cargo.toml",
    ] {
        assert_eq!(
            check("ada/engine", &format!("cargo test {changed}")),
            None,
            "{changed}"
        );
    }
    // Breaks: take no option of the command that the settings name for known; or take a lint for a word of no account.
    let lints = "cargo clippy --locked -- -D warnings";
    assert_eq!(check("ada/engine", lints), Some("ci".to_owned()));
    for other in [
        "cargo clippy --locked".to_owned(),
        format!("{lints} -D clippy::pedantic"),
        format!("{lints} -W clippy::pedantic"),
    ] {
        assert_eq!(check("ada/engine", &other), None, "{other}");
    }
    assert_eq!(check("ada/engine", "cargo check"), None);
    assert_eq!(check("ada/other", "cargo test -p engine"), None);
}

/// Breaks: let a measurement leave; or keep files that no commit holds.
#[test]
fn a_run_leaves_where_its_repository_has_a_script_for_it() {
    let machine = Machine::new();
    let clone = machine.clone();
    clone.commit_all("tested");
    let lanes = lanes();
    let engine = What {
        repo: Some("ada/engine".parse().expect("a repository")),
        ..machine.what(&["cargo", "test"])
    };
    assert!(lanes.leaves(&engine));
    let program = What {
        command: words("cargo build -p engine"),
        ..engine.clone()
    };
    let foreign = What {
        server: Some("a stranger's code".to_owned()),
        ..program.clone()
    };
    assert!(lanes.leaves(&foreign));
    for bound in [
        program,
        What {
            repo: Some("ada/other".parse().expect("a repository")),
            ..engine.clone()
        },
        What {
            alone: true,
            ..engine.clone()
        },
        What {
            mac: Some("its own files".to_owned()),
            ..engine.clone()
        },
    ] {
        assert!(!lanes.leaves(&bound), "{bound:?}");
    }
    fs::write(clone.join("tested"), "edited since\n").expect("an edit");
    let files = Files::of(&clone, &Home::at("/nowhere")).expect("the files");
    let edited = What {
        tree: Some(files.tree),
        ..engine
    };
    assert!(lanes.leaves(&edited));
}

/// Breaks: ask for a script of a repository that no line names; or send one that the settings keep here.
#[test]
fn each_repository_goes_to_the_machine_but_those_that_the_settings_keep() {
    let folder = TempDir::new().expect("a folder");
    let leaves = "[leaves]\nmachine = \"work/other\"\nhere = [\"ada/kept\"]\nunseen = []\nthreads = 4\n";
    fs::write(
        folder.path().join("lanes.toml"),
        format!("{SETTINGS}\n{leaves}"),
    )
    .expect("the settings");
    let lanes = Lanes::of(&Build::at(folder.path())).expect("they read");
    let of = |repo: &str| repo.parse().expect("a repository");
    let machine = Machine::new();
    let other = What {
        repo: Some(of("ada/other")),
        ..machine.what(&["cargo", "test"])
    };
    assert!(lanes.leaves(&other));
    let folder = |repo: &str| {
        lanes
            .sends(&of(repo))
            .and_then(|(_, folder)| folder.map(Path::to_owned))
    };
    assert_eq!(folder("ada/other"), Some(PathBuf::from("work/other")));
    assert_eq!(folder("ada/engine"), None);
    assert_eq!(folder("ada/kept"), None);
}

/// Breaks: send a project that no line names nowhere; send it where no machine is; or ask of it a reason that the list has.
#[test]
fn a_project_that_the_settings_name_nowhere_goes_to_the_machine_by_itself() {
    let of = |repo: &str| repo.parse::<Repo>().expect("a repository");
    let read = |machine: &str| {
        let folder = TempDir::new().expect("a folder");
        let leaves = format!(
            "[leaves]\n{machine}here = [\"ada/other\"]\nprograms = []\nunseen = []\nthreads = 4\n"
        );
        let mac = "[mac]\nreasons = [\"store\"]\n";
        fs::write(
            folder.path().join("lanes.toml"),
            format!("{SETTINGS}\n{leaves}\n{mac}"),
        )
        .expect("the settings");
        Lanes::of(&Build::at(folder.path())).expect("they read")
    };
    let (with, without) = (read("machine = \"work/other\"\n"), read(""));
    let machine = Machine::new();
    let strange = What {
        repo: Some(of("grace/loom")),
        ..machine.what(&["cargo", "test"])
    };
    let alone = What {
        server: Some("a stranger's code".to_owned()),
        ..strange.clone()
    };
    for what in [&strange, &alone] {
        assert!(with.leaves(what), "{what:?}");
        assert!(!without.leaves(what), "{what:?}");
    }
    let here = What {
        mac: Some("its tests ask this screen".to_owned()),
        ..strange
    };
    assert!(!with.leaves(&here));

    let words = "its tests ask this screen";
    with.stays(words, Some(&of("grace/loom")))
        .expect("any words do");
    for named in [Some(of("ada/engine")), Some(of("ada/other")), None] {
        let refused = with.stays(words, named.as_ref());
        assert!(refused.is_err(), "{named:?}");
        with.stays("store", named.as_ref()).expect("it is listed");
    }
}

/// Breaks: read one crate or one suite alone; let a crate alone count as a run that picks nothing.
#[test]
fn a_command_that_picks_tests_says_which() {
    for (line, packages, suites, names) in [
        (
            "cargo test --locked -p engine turns -- --nocapture stops",
            "engine",
            "",
            "turns stops",
        ),
        ("cargo test turns", "", "", "turns"),
        ("cargo test --workspace turns", "", "", "turns"),
        (
            "cargo test -p engine -p wheel turns",
            "engine wheel",
            "",
            "turns",
        ),
        (
            "cargo test --test suite --test other turns",
            "",
            "suite other",
            "turns",
        ),
        ("cargo test -p engine --test suite", "engine", "suite", ""),
        (
            "cargo test -p=engine --package=wheel --test=suite turns",
            "engine wheel",
            "suite",
            "turns",
        ),
        ("cargo test --locked -p engine", "engine", "", ""),
        ("cargo nextest run -p engine turns", "engine", "", "turns"),
    ] {
        let named = NamedTests {
            packages: words(packages),
            suites: words(suites),
            names: words(names),
        };
        assert_eq!(NamedTests::of(&words(line)), Some(named), "{line}");
    }
    for line in [
        "cargo test --workspace -p engine",
        "cargo test --locked",
        "cargo nextest run",
        "cargo check -p engine",
    ] {
        assert_eq!(NamedTests::of(&words(line)), None, "{line}");
    }
}

/// Breaks: narrow a run that names its tests, or one with a word that chooses others; take a test of another file or crate for one
/// of those named; or find a name that no program has.
#[test]
fn a_run_of_whole_test_files_is_known_from_one_that_names_its_tests() {
    let picks = |line: &str| {
        let named = NamedTests::by_files(&words(line))?;
        let tests = ["engine", "engine::one", "engine::two", "wheel::one"];
        let picks = tests
            .into_iter()
            .filter(|program| named.picks(program, "a"));
        Some(picks.collect::<Vec<_>>().join(" "))
    };
    for (line, picked) in [
        (
            "cargo test --workspace",
            "engine engine::one engine::two wheel::one",
        ),
        (
            "cargo test --workspace --test one",
            "engine::one wheel::one",
        ),
        (
            "cargo test --workspace --no-fail-fast --test one --test two",
            "engine::one engine::two wheel::one",
        ),
        ("cargo test -p engine --test one", "engine::one"),
        ("cargo test -p engine", "engine engine::one engine::two"),
    ] {
        assert_eq!(picks(line).as_deref(), Some(picked), "{line}");
    }
    let lacks = |line: &str| {
        let named = NamedTests::by_files(&words(line))?;
        let lacking = named.lacking(["engine", "engine::one", "wheel::two"].into_iter());
        lacking.map(str::to_owned)
    };
    for (line, lacking) in [
        ("cargo test --workspace --test one --test two", None),
        ("cargo test --workspace --test one --test tow", Some("tow")),
        ("cargo test -p engine --test two", Some("two")),
        ("cargo test -p engine@0.1", Some("engine@0.1")),
        ("cargo test --workspace", None),
    ] {
        assert_eq!(lacks(line).as_deref(), lacking, "{line}");
    }
    for line in [
        "cargo test --workspace --test one it_stands",
        "cargo test --workspace --test=o*",
        "cargo test --workspace --test one --lib",
        "cargo test --workspace --features fast --test one",
        "cargo test",
        "cargo check -p engine",
    ] {
        assert_eq!(picks(line), None, "{line}");
    }
}

/// Breaks: leave out `--all`, and the member who does what the refusal of a merge says gets a run of some tests again; or
/// give it to a command that `co run add` refuses it for.
#[test]
fn the_whole_run_of_a_command_is_asked_for_by_the_words_that_co_takes() {
    for (words, asked) in [
        (
            "cargo test --workspace",
            "--all \"why\" -- cargo test --workspace",
        ),
        (
            "cargo test --workspace --test one",
            "--all \"why\" -- cargo test --workspace --test one",
        ),
        (
            "cargo test --workspace --test one it_stands",
            "-- cargo test --workspace --test one it_stands",
        ),
        ("make test", "-- make test"),
    ] {
        assert_eq!(NamedTests::whole_run(words, "why"), asked);
    }
}

/// Breaks: take the name of a file, a crate or an option for the name of a test; miss a name behind an option's value; or take a
/// run of ignored tests, a build or a list for one that a push makes.
#[test]
fn a_whole_run_is_known_from_the_tests_that_are_named() {
    for (line, whole) in [
        ("cargo clippy", Some(WholeRun::Clippy)),
        (
            "cargo clippy -p engine --all-targets --locked -- -D warnings",
            Some(WholeRun::Clippy),
        ),
        ("cargo test", Some(WholeRun::Cargo)),
        (
            "cargo test --workspace --no-fail-fast",
            Some(WholeRun::Cargo),
        ),
        ("cargo test --workspace --test one", Some(WholeRun::Cargo)),
        ("cargo test -p engine", Some(WholeRun::Cargo)),
        ("cargo test -p engine -- --nocapture", Some(WholeRun::Cargo)),
        (
            "cargo test --test one -- --skip slow",
            Some(WholeRun::Cargo),
        ),
        ("cargo nextest run --workspace", Some(WholeRun::Cargo)),
        ("cargo llvm-cov --workspace", Some(WholeRun::Cargo)),
        ("cargo llvm-cov nextest --lcov", Some(WholeRun::Cargo)),
        ("forge test --match-path a.t.sol", Some(WholeRun::Forge)),
        (
            "npx playwright test tests/a.spec.ts --project=laptop",
            Some(WholeRun::Playwright),
        ),
        (
            "pnpm -C ts/packages/popup exec playwright test",
            Some(WholeRun::Playwright),
        ),
        ("cargo test --workspace --test one it_stands", None),
        ("cargo test --test-threads 1 it_stands -- --exact", None),
        ("cargo nextest run -p engine it_stands", None),
        ("cargo nextest list", None),
        ("cargo llvm-cov test it_stands", None),
        ("cargo llvm-cov report --html", None),
        ("forge test --match-test test_pays", None),
        ("forge test --mt=test_pays", None),
        ("npx playwright test tests/a.spec.ts -g pays", None),
        ("npx playwright test --grep=pays", None),
        ("cargo test --test one -- --ignored", None),
        ("cargo test --workspace --no-run", None),
        ("cargo check --workspace", None),
        ("forge build", None),
        ("all-tests", None),
    ] {
        assert_eq!(WholeRun::of(&words(line)), whole, "{line}");
    }
    let empty = ["cargo", "test", ""].map(str::to_owned);
    assert_eq!(WholeRun::of(&empty), Some(WholeRun::Cargo), "an empty name");
}

/// Breaks: pass over a command that a push has word for word; or take one with other words for it.
#[test]
fn a_step_of_a_push_is_known_by_its_words() {
    let steps = [
        vec![words("pnpm test"), words("cargo clippy --locked")],
        vec![words("forge test")],
    ];
    for (line, whole) in [
        ("pnpm test", Some(WholeRun::Step)),
        ("pnpm test pays", None),
        ("cargo clippy -p engine", Some(WholeRun::Clippy)),
        ("forge test --match-path a.t.sol", Some(WholeRun::Forge)),
        ("cargo test --workspace", None),
    ] {
        assert_eq!(WholeRun::within(&words(line), &steps), whole, "{line}");
    }
}

/// Breaks: leave out the free programs or the words after `--`.
#[test]
fn what_the_queue_starts_is_not_started_by_hand_where_the_settings_say_so() {
    let read = |settings: &str| {
        let folder = TempDir::new().expect("a folder");
        fs::write(folder.path().join("lanes.toml"), settings).expect("the settings");
        Lanes::of(&Build::at(folder.path())).expect("they read")
    };
    let some = read(&format!("by_hand = [\"cargo check\"]\n{SETTINGS}"));
    for (line, queued) in [
        ("cargo test --workspace", true),
        ("all-tests", true),
        ("run.sh /work/engine", false),
        ("cargo test -- --help", true),
        ("cargo check", false),
        ("cargo tree", false),
        ("cargo test --help", false),
        ("cargo test --list", false),
        ("git status", false),
        ("cargo run -p engine", false),
    ] {
        assert_eq!(some.queues(&words(line)), queued, "{line}");
    }
    let builds =
        "by_hand = [\"cargo fmt\"]\nprograms = [\"cargo build\", \"cargo fmt\"]\n";
    for (line, queued) in [
        ("cargo run", true),
        ("cargo run -p engine -- serve --help", true),
        ("cargo run --help", false),
        ("cargo run -p engine --example turns -- 3", true),
    ] {
        assert_eq!(read(builds).queues(&words(line)), queued, "{line}");
    }
    for (line, build, start) in [
        (
            "cargo run --release --bin engine serve --port 1",
            "cargo build --release --bin engine",
            "<path> serve --port 1",
        ),
        (
            "cargo run --example turns -p engine -- a* 3",
            "cargo build --example turns -p engine",
            "<path> 'a*' 3",
        ),
    ] {
        let why = read(builds)
            .admits(&words(line))
            .expect_err("a refusal")
            .to_string();
        assert!(
            why.contains(&format!("-- {build}`")) && why.contains(&format!("`{start}`")),
            "{why}"
        );
    }
}
