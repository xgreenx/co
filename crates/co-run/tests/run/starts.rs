//! The programs that `co` starts with their own words, as the shipped rows and `[start]` of `lanes.toml` give them.

use std::fs;

use co_core::Build;
use co_run::{
    Lanes,
    Source,
};
use tempfile::TempDir;

/// The settings of a company whose queue starts `just`, with `more` behind them.
fn lanes(more: &str) -> Result<Lanes, String> {
    let folder = TempDir::new().expect("a folder");
    let text =
        format!("programs = [\"cargo test\", \"npx playwright test\", \"just\"]\n{more}");
    fs::write(folder.path().join("lanes.toml"), text).expect("the settings");
    Lanes::of(&Build::at(folder.path())).map_err(|error| error.to_string())
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

const JUST: &str = "[start.just]\nstart = [\"just\"]\nlight = [\"--summary\", \"fmt\"]\n";

/// Breaks: leave a light command out of a shipped row, start Playwright without npx, or let npx install one at once.
#[test]
fn the_shipped_programs_start_as_their_rows_say() {
    let lanes = lanes("").expect("they read");
    let light = |name: &str| {
        let program = lanes.started(name).expect("a program");
        program.row().light().join(" ")
    };
    assert_eq!(
        light("cargo"),
        "add remove update generate-lockfile fetch clean info search metadata tree pkgid locate-project read-manifest \
         version help"
    );
    assert_eq!(light("forge"), "config remappings tree fmt help");
    assert_eq!(light("playwright"), "show-report show-trace help");
    let playwright = lanes.started("playwright").expect("a program");
    assert_eq!(
        playwright.asked(&words("test a.spec.ts")).command,
        words("npx playwright test a.spec.ts")
    );
    assert_eq!(
        playwright.here(),
        ("npx", words("--yes=false playwright").as_slice())
    );
    assert!(lanes.started("just").is_none());
}

/// Of pnpm and npx the queue starts what the settings name, words in their order; a script's own name that only begins
/// alike is none of it, and a question for the help starts nothing in the queue. Breaks: move `-C ts` behind the command,
/// take the value of an option for the command, queue a help, or miss a command behind options.
#[test]
fn a_package_manager_queues_what_the_settings_name() {
    let folder = TempDir::new().expect("a folder");
    let text = "programs = [\"npx playwright test\", \"pnpm -C ts test\", \"pnpm exec playwright test\"]";
    fs::write(folder.path().join("lanes.toml"), text).expect("the settings");
    let lanes = Lanes::of(&Build::at(folder.path())).expect("they read");
    for (line, queued) in [
        ("pnpm test", true),
        ("pnpm t --run", true),
        ("pnpm -C ts test", true),
        ("pnpm --filter web test", true),
        ("pnpm --dir=web -s exec playwright test", true),
        ("npx --yes playwright test", true),
        ("pnpm --filter test install", false),
        ("pnpm --filter web test --help", false),
        ("pnpm exec playwright test a.spec.ts", true),
        ("npx playwright test", true),
        ("pnpm test:link", false),
        ("pnpm test --help", false),
        ("pnpm --filter t install", false),
        ("pnpm install", false),
        ("npx playwright show-report", false),
        ("npx tsc", false),
        ("pnpm", false),
    ] {
        let words = words(line);
        let (name, own) = words.split_first().expect("a program");
        let program = lanes.started(name).expect("a program");
        assert!(program.row().runs_rest_as_typed(), "{name}");
        let asked = program.asked(own);
        assert_eq!(lanes.queues(&asked.judged()), queued, "{line}");
        if !line.starts_with("pnpm t ") {
            assert_eq!(asked.command, words, "{line}");
        }
    }
}

/// Cargo reads its options on either side of its command, so the queue's list finds the command first. Break: leave the
/// options where they are typed, or the short name as it is.
#[test]
fn a_program_that_reads_options_anywhere_has_its_command_first() {
    let lanes = lanes("").expect("they read");
    let cargo = lanes.started("cargo").expect("a program");
    let asked = cargo.asked(&words("+nightly -q --color never t -p engine"));
    assert_eq!(asked.toolchain.as_deref(), Some("+nightly"));
    assert_eq!(
        asked.command,
        words("cargo +nightly test -q --color never -p engine")
    );
    assert_eq!(
        asked.judged(),
        words("cargo test -q --color never -p engine")
    );
}

/// A row without `options_after` hands a command's words on as they are typed: behind it they are the command's own.
/// Breaks: move its options, or start `just build --help` at once.
#[test]
fn a_program_of_the_company_keeps_the_order_of_its_words() {
    let lanes = lanes(JUST).expect("they read");
    let just = lanes.started("just").expect("a program");
    let asked = just.asked(&words("--quiet build --help"));
    assert_eq!(asked.command, words("just --quiet build --help"));
    assert!(lanes.queues(&asked.judged()) && !just.is_light(&asked));
    let help = just.asked(&words("--help build"));
    assert!(!lanes.queues(&help.judged()) && just.is_light(&help));
}

/// Words that are options alone start at once where they ask for a help, a version or a list, or `light` names one.
/// Break: take every such line for light, and `just --yes` builds past the queue.
#[test]
fn options_without_a_command_are_light_only_by_name() {
    let lanes = lanes(JUST).expect("they read");
    let just = lanes.started("just").expect("a program");
    for (line, light) in [
        ("--list", true),
        ("--summary", true),
        ("-h", true),
        ("--yes", false),
        ("fmt", true),
        ("build", false),
    ] {
        let asked = just.asked(&words(line));
        assert_eq!(just.is_light(&asked), light, "{line}");
    }
    for (line, queued) in [("--list", false), ("--summary", false), ("--yes", true)] {
        let asked = just.asked(&words(line));
        assert_eq!(lanes.queues(&asked.judged()), queued, "{line}");
    }
}

/// A guard holds whatever a row is called and whatever its short names say. Breaks: look a guard up by the row's name
/// alone, or by `start` alone; ask it of the long name alone, or of the typed word alone; let a row of `cargo` or a
/// `[guard.cargo]` take the shipped one away.
#[test]
fn no_row_takes_a_guard_away() {
    for (more, name, line, owners) in [
        (
            "[start.crates]\nstart = [\"cargo\"]",
            "crates",
            "publish",
            "publish",
        ),
        (
            "[start.crates]\nstart = [\"Cargo\"]",
            "crates",
            "publish",
            "publish",
        ),
        (
            "[start.crates]\nstart = [\"env\", \"/opt/cargo\"]",
            "crates",
            "yank",
            "yank",
        ),
        (
            "[start.crates]\nstart = [\"crates\"]\nhere = [\"cargo\", \"-q\"]",
            "crates",
            "login",
            "login",
        ),
        (
            "[start.ship]\nstart = [\"cargo\", \"publish\"]",
            "ship",
            "--dry-run",
            "publish",
        ),
        (
            "[start.cargo]\nstart = [\"cargo\"]\nlight = [\"publish\"]",
            "cargo",
            "publish",
            "publish",
        ),
        (
            "[start.cargo]\nstart = [\"cargo\"]\naliases = { up = \"publish\" }",
            "cargo",
            "up",
            "publish",
        ),
        (
            "[start.cargo]\nstart = [\"cargo\"]\naliases = { publish = \"tree\" }",
            "cargo",
            "publish",
            "publish",
        ),
        (
            "[guard.cargo]\nowners = [\"tree\"]",
            "cargo",
            "publish",
            "publish",
        ),
        (
            "[guard.cargo]\nowners = [\"tree\"]",
            "cargo",
            "tree",
            "tree",
        ),
    ] {
        let lanes = lanes(more).expect("they read");
        let program = lanes.started(name).expect("a program");
        let asked = program.asked(&words(line));
        assert_eq!(program.owners(&asked), Some(owners), "{more}: {line}");
    }
}

/// Break: ask of the typed command alone, and a row that starts `forge fmt` writes in another clone.
#[test]
fn a_command_that_a_row_starts_stays_in_its_clone() {
    let lanes = lanes("[start.tidy]\nstart = [\"forge\", \"fmt\"]").expect("they read");
    let tidy = lanes.started("tidy").expect("a program");
    let asked = tidy.asked(&words("--root=../other"));
    assert_eq!(tidy.past_clone(&asked), Some(("fmt", "--root=../other")));
}

/// Break: take a program that only begins with cargo for cargo, and the copy starts without the row's words.
#[test]
fn only_the_bare_program_starts_from_the_daemon_s_copy() {
    let lanes = lanes(
        "[start.crates]\nstart = [\"cargo\"]\nhere = [\"cargo\"]\n[start.deny]\nstart = [\"cargo\", \"deny\"]\n\
         [start.sol]\nstart = [\"forge\"]",
    )
    .expect("they read");
    let source = |name: &str| lanes.started(name).expect("a program").row().source();
    assert_eq!(source("crates"), Source::Cargo);
    assert_eq!(source("deny"), Source::Path);
    assert_eq!(source("sol"), Source::Forge);
    let unread = lanes.own_programs().filter(|(_, row)| row.is_here_unread());
    let unread: Vec<String> = unread.map(|(name, _)| name.to_string()).collect();
    assert_eq!(unread, ["crates"]);
}

/// Breaks: take a name with a `/`, which no stand-in can bear, or one that begins with `-`; or a row that starts nothing.
#[test]
fn a_row_has_a_plain_name_and_starts_a_program() {
    for (more, why) in [
        ("[start.\"a/b\"]\nstart = [\"b\"]", "`a/b` names no program"),
        ("[start.\"-x\"]\nstart = [\"x\"]", "`-x` names no program"),
        ("[start.\"\"]\nstart = [\"x\"]", "`` names no program"),
        ("[start.just]\nstart = []", "it names no program to start"),
        (
            "[start.just]\nstart = [\"\"]",
            "it names no program to start",
        ),
    ] {
        let said = lanes(more).expect_err(more);
        assert!(said.contains(why), "{more}: {said}");
    }
}
