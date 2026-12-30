//! The check of an MCP server on this machine: over a home whose sessions get it, it tells nothing. Each case takes one
//! part away and is told in a line of its own.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    Home,
    RunError,
};
use co_fixtures::github::FakeGitHub;
use co_store::store::ReadStore;
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        OwnChecks,
        OwnCosts,
        TestsOf,
    },
    duty::Duty as _,
};
use tempfile::TempDir;

use crate::duties::store_id;

const ROW: &str = r#"
[[check]]
name = "menu"
every = "1h"
to = "team-lead"

[check.mcp_server]
entry = "menu"
url = "http://127.0.0.1:7080/mcp"
helper = "build/menu/headers.sh"
answers = 401
beside = ["stock"]
mend = "The kitchen's handbook says how each is mended."
"#;
const MENU: &str = r#""menu": {"type": "http", "url": "http://127.0.0.1:7080/mcp", "headersHelper": "MAIN/build/menu/headers.sh"}"#;
/// It holds a key.
const STOCK: &str = r#""stock": {"type": "http", "url": "https://stock.example", "headers": {"X-Key": "k-secret"}}"#;
const NO_PROXY: &str = "localhost,127.0.0.1";

/// `curl`, which answers with a status and keeps what it was asked.
#[derive(Clone)]
struct Curl {
    status: &'static str,
    asked: Arc<Mutex<Vec<String>>>,
}

impl CommandRunner for Curl {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.asked
            .lock()
            .expect("the calls")
            .push(command.argv().join(" "));
        Ok(Done {
            program: "curl".to_owned(),
            signal: None,
            // curl ends with 7 where nothing answers.
            code: Some(if self.status == "000" { 7 } else { 0 }),
            stdout: self.status.into(),
            stderr: Vec::new(),
        })
    }
}

/// A home with Claude Code's files, and the checkout that the check stands in.
struct Kitchen {
    home: TempDir,
    main: TempDir,
}

impl Kitchen {
    /// One whose `~/.claude.json` has `servers`, and whose settings hold `no_proxy`.
    fn with(servers: &[&str], no_proxy: &str) -> Kitchen {
        let folder = || tempfile::tempdir().expect("a folder");
        let kitchen = Kitchen {
            home: folder(),
            main: folder(),
        };
        let servers = servers
            .join(", ")
            .replace("MAIN", &kitchen.main.path().display().to_string());
        kitchen.write(
            ".claude.json",
            &format!(r#"{{"mcpServers": {{{servers}}}}}"#),
        );
        fs::create_dir(kitchen.home.path().join(".claude")).expect("a folder");
        let settings =
            format!(r#"{{"env": {{"NO_PROXY": "{no_proxy}", "TOKEN": "k-secret"}}}}"#);
        kitchen.write(".claude/settings.json", &settings);
        fs::create_dir(kitchen.main.path().join("build")).expect("a folder");
        fs::write(kitchen.main.path().join("build/checks.toml"), ROW).expect("the row");
        kitchen
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.home.path().join(file), text).expect("the file");
    }

    /// What a look over a server that answers `status` tells, or why it failed.
    fn look(&self, status: &'static str) -> Result<Vec<String>, String> {
        let curl = Curl {
            status,
            asked: Arc::default(),
        };
        let own = OwnChecks {
            tests: TestsOf {
                home: Home::at(self.home.path()),
                store: Arc::new(ReadStore::folder("/nowhere")),
                labels: Box::new(|| Ok(None)),
            },
            costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
            github: Arc::new(FakeGitHub::default()),
        };
        let checks =
            Check::all(&Build::at(self.main.path().join("build"))).expect("the check");
        let mut duty = Checks::new(
            checks,
            self.main.path().to_owned(),
            curl.clone(),
            Env::current(),
            own,
        );
        let noon = "2026-12-08T12:00:00Z".parse().expect("a time");
        let told = duty.pass(&mut ChecksTold::default(), noon).expect("a pass");
        if let Some(failed) = duty.tried()[0].failed.clone() {
            return Err(failed);
        }
        let asked = curl.asked.lock().expect("the calls").join("\n");
        assert!(asked.ends_with(" http://127.0.0.1:7080/mcp"), "{asked}");
        assert!(!asked.contains("Authorization"), "{asked}");
        Ok(told.into_iter().map(|tell| tell.text).collect())
    }
}

/// Breaks: compare the address alone, and an entry without its helper, which every session is refused with, is not told;
/// or look for the host anywhere in `NO_PROXY`.
#[test]
fn each_part_a_session_needs_is_told_when_it_is_gone() {
    let bare = r#""menu": {"type": "http", "url": "http://127.0.0.1:7080/mcp"}"#;
    let cases: [(&[&str], &str, &str, &str); 8] = [
        (&[MENU, STOCK], NO_PROXY, "401", ""),
        (&[STOCK], NO_PROXY, "401", "The entry `menu` in"),
        (&[bare, STOCK], NO_PROXY, "401", "The entry `menu` in"),
        (&[MENU], NO_PROXY, "401", "The entry `stock` is missing"),
        (
            &[MENU, STOCK],
            "localhost",
            "401",
            "`NO_PROXY` in the `env`",
        ),
        (
            &[MENU, STOCK],
            "127.0.0.10",
            "401",
            "`NO_PROXY` in the `env`",
        ),
        (&[MENU, STOCK], NO_PROXY, "000", "`menu` answers 000"),
        (&[MENU, STOCK], NO_PROXY, "200", "`menu` answers 200"),
    ];
    for (servers, no_proxy, status, part) in cases {
        let told = Kitchen::with(servers, no_proxy)
            .look(status)
            .expect("a look");

        if part.is_empty() {
            assert!(told.is_empty(), "{told:?}");
            continue;
        }
        let lines: Vec<&str> = told.iter().flat_map(|text| text.lines()).collect();
        let [_, line, mend] = lines[..] else {
            panic!("{part}: {lines:?}");
        };
        assert!(line.starts_with(&format!("- {part}")), "{part}: {line}");
        assert_eq!(mend, "The kitchen's handbook says how each is mended.");
        assert!(!told[0].contains("k-secret"), "{told:?}");
    }
}

/// Break: tell the reader's own words, and a key in the file goes into a message and the log.
#[test]
fn a_file_of_another_shape_fails_the_look_and_shows_nothing_it_holds() {
    let kitchen = Kitchen::with(&[MENU, STOCK], NO_PROXY);
    kitchen.write(".claude/settings.json", r#"{"env": "k-secret"}"#);

    let failed = kitchen.look("401").expect_err("a shape nobody reads");

    assert_eq!(
        failed,
        "~/.claude/settings.json does not read at line 1, column 18"
    );
}
