//! A company that calls all its roles otherwise and has three of them on its staff.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use co_core::company::APP_LOGIN;
use co_core::daemon::{Request, Route as _};
use co_fixtures::github::Repo as _;
use co_fixtures::{Program as _, account, name};
use co_github::MergeMethod;
use co_messages::envelope::{Outgoing, SendRoute, SentTo, StandsRoute};
use co_messages::question::RaisedRoute;
use co_messages::queue::Item;
use co_store::raised::TaskQuestions;
use serde::Deserialize;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::small::{Office, github};
use crate::stand_in::{Answer, StandIn};

/// The repository its tasks work on.
const REPO: &str = concat!(account!(), "/", name!());
/// The pull request of its first task.
const PR: &str = concat!("https://github.com/", account!(), "/", name!(), "/pull/9");
/// Its branch, and that of the clone it is written in.
const BRANCH: &str = "a-dish";
/// Each role's key, and what this company calls it.
const CALLED: [(&str, &str); 9] = [
    ("manager", "chef"),
    ("team-lead", "captain"),
    ("developer", "cook"),
    ("reviewer", "taster"),
    ("architect", "menu-maker"),
    ("security-auditor", "doorkeeper"),
    ("performance-engineer", "timekeeper"),
    ("code-owner", "cellarer"),
    ("release-operator", "waiter"),
];

/// What a command asks the daemon.
#[derive(Deserialize)]
#[serde(untagged)]
enum Asked {
    /// To send a message.
    Message(Outgoing),
    /// Anything else.
    Other(IgnoredAny),
}

/// The company: its program beside its settings and tables, its store, and the messages its members got.
struct Company {
    folder: TempDir,
    /// Short enough for the daemon's socket.
    home: TempDir,
    sent: Arc<Mutex<Vec<Outgoing>>>,
    /// What went wrong on the way: a command that failed, or a role's key in what one said.
    faults: Vec<String>,
}

impl Company {
    fn open() -> Company {
        let folder = TempDir::new().expect("a folder");
        let company = Company {
            home: tempfile::Builder::new()
                .prefix("co")
                .tempdir_in("/tmp")
                .expect("a short home"),
            sent: Arc::default(),
            faults: Vec::new(),
            folder,
        };
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../co-fixtures");
        for tables in ["build", "docs"] {
            company.copy(&sample.join(tables), &company.at(tables));
        }
        for folder in ["bin", "tasks"] {
            fs::create_dir(company.at(folder)).expect("a folder");
        }
        company
            .at("bin/co")
            .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))
            .expect("the program");
        let settings = fs::read_to_string(company.at("build/company.toml")).expect("the settings");
        fs::write(company.at("bin/co.toml"), settings.replacen("sample = true\n", "", 1)).expect("its settings");
        let roles = fs::read_to_string(company.at("build/roles.toml")).expect("the roles");
        let roles = CALLED.iter().fold(roles, |roles, (key, called)| {
            let row = format!("[role.{key}]\n");
            assert!(roles.contains(&row), "no {row}");
            roles.replacen(&row, &format!("{row}called = {called:?}\n"), 1)
        });
        fs::write(company.at("build/roles.toml"), roles).expect("its roles");
        let checkout = company.folder.path();
        checkout.init("main");
        checkout.run(&["add", "--all"]);
        checkout.run(&["commit", "-q", "-m", "The company"]);
        checkout.run(&["remote", "add", "origin", &checkout.display().to_string()]);
        company.daemon();
        company
    }

    /// `name` in the company's folder.
    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Puts a `gh` on the members' PATH that shows [`PR`] at `head`, and fails on what it does not know.
    fn gh(&self, head: &str) {
        let base = "b".repeat(40);
        let viewed = format!(
            r#"{{"url":"{PR}","headRefOid":"{head}","baseRefName":"main","baseRefOid":"{base}","author":{{"login":"{}"}},"changedFiles":1,"state":"OPEN","headRefName":"{BRANCH}","isCrossRepository":false,"isDraft":false,"maintainerCanModify":false}}"#,
            &*APP_LOGIN
        );
        let compared = format!(
            r#"{{"status":"ahead","files":[{{"filename":"docs/flow.md","status":"modified","patch":"@@ -1 +1 @@","changes":2}}],"merge_base_commit":{{"sha":"{base}"}}}}"#
        );
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n\"pr view {PR} \"*) echo '{viewed}' ;;\n\"api repos/{REPO}/compare/\"*) echo '{compared}' ;;\n\
             \"api repos/{REPO}\") echo '{{\"default_branch\":\"main\"}}' ;;\n*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;\nesac\n"
        );
        let tools = self.at("tools");
        fs::create_dir(&tools).expect("a folder");
        tools.join("gh").script(&script).expect("the stand-in gh");
    }

    fn copy(&self, from: &Path, to: &Path) {
        fs::create_dir_all(to).expect("a folder");
        for entry in fs::read_dir(from).expect("the sample reads") {
            let entry = entry.expect("an entry").path();
            let to = to.join(entry.file_name().expect("a name"));
            match entry.is_dir() {
                true => self.copy(&entry, &to),
                false => drop(fs::copy(&entry, &to).expect("it copies")),
            }
        }
    }

    /// Takes each message, and names an empty queue to every other ask.
    fn daemon(&self) {
        let (home, tasks) = (self.home.path(), self.at("tasks"));
        let sent = Arc::clone(&self.sent);
        StandIn { home, tasks: &tasks }.serve(move |Request { route, ask }: Request<Option<Asked>>| {
            match (route.as_str(), ask) {
                (SendRoute::NAME, Some(Asked::Message(outgoing))) => {
                    sent.lock().expect("the messages").push(outgoing);
                    Answer::of(&SentTo {
                        id: "M-0001".parse().expect("an id"),
                        to: Vec::new(),
                        unopened: Vec::new(),
                        passed_over: Vec::new(),
                        question: None,
                        line: None,
                    })
                }
                (StandsRoute::NAME, _) => Answer::of(&None::<String>),
                (RaisedRoute::NAME, _) => Answer::of(&TaskQuestions::default()),
                _ => Answer::of(&Vec::<Item>::new()),
            }
        });
    }

    /// `co <args>` run by the member `local_<who>` from `cwd`, its faults kept: what it printed.
    fn co(&mut self, who: &str, args: &[&str], cwd: &Path) -> String {
        let mut paths = vec![self.at("tools")];
        paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let done = Command::new(self.at("bin/co"))
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", env::join_paths(paths).expect("a PATH"))
            .env("HOME", self.home.path())
            .env("CO_STORE", self.at("tasks"))
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{who}"))
            .env("CLAUDE_CODE_SESSION_ID", format!("claude-{who}"))
            .output()
            .expect("co runs");
        let [out, err] = [done.stdout, done.stderr].map(|text| String::from_utf8(text).expect("text"));
        let command = format!("co {}", args.join(" "));
        if !done.status.success() {
            self.faults.push(format!("{command}: refused: {err}"));
        }
        // `co plan` quotes the lines it wrote, and the file holds the key.
        let quoted = |line: &&str| args.first() == Some(&"plan") && line.starts_with(['+', '-', ' ']);
        let said: Vec<&str> = out.lines().filter(|line| !quoted(line)).collect();
        self.read(&command, &said.join("\n"));
        self.read(&command, &err);
        out
    }

    /// Keeps each role's key that stands as a word in `text`, which `place` said. A card's file is named by the key, so
    /// the path of a Markdown file is no such word.
    fn read(&mut self, place: &str, text: &str) {
        let words = text.split_whitespace().filter(|word| !word.ends_with(".md"));
        let words: Vec<&str> = words
            .flat_map(|word| word.split(|c: char| !c.is_ascii_alphanumeric() && c != '-'))
            .collect();
        for (key, _) in CALLED.iter().filter(|(key, _)| words.contains(key)) {
            let line = text.lines().find(|line| line.contains(key)).unwrap_or_default();
            self.faults.push(format!("{place}: {key:?} in {line:?}"));
        }
    }
}

/// From an opened task to its pull request's merge, each member and command uses the company's own names for its
/// roles, and nothing a member reads holds a role's key. The merge goes through the library, as `co pr merge` takes no
/// copy of a store. Break: print a role's key in one of the sentences, such as `co take`'s.
#[test]
fn a_company_that_calls_its_roles_otherwise_never_reads_their_keys() {
    let mut company = Company::open();
    let checkout = company.at("clone");
    fs::create_dir(&checkout).expect("a clone");
    let clone = checkout.as_path();
    clone.init(BRANCH);
    fs::write(clone.join("dish.md"), "Soup\n").expect("a dish");
    clone.run(&["add", "dish.md"]);
    clone.run(&["commit", "-q", "-m", "Soup"]);
    let head = clone.run(&["rev-parse", "HEAD"]).trim().to_owned();
    company.gh(&head);
    let pin = company.folder.path().run(&["rev-parse", "HEAD"]).trim().to_owned();
    let opened = company.co(
        "chef",
        &["task", "new", "A new dish", "--repo", REPO, "--pin", &pin],
        &checkout,
    );
    let task = opened
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .find(|word| word.starts_with("T-"))
        .unwrap_or_else(|| panic!("no task: {opened}{:#?}", company.faults))
        .to_owned();
    for (who, role) in [("captain-1", "captain"), ("cook-1", "cook"), ("cook-2", "cook")] {
        let session = format!("local_{who}");
        company.co("chef", &["staff", "hire", &session, role, "--name", who], &checkout);
        company.co("chef", &["assign", &task, role, &session, "--name", who], &checkout);
    }
    company.co("chef", &["step", &task, "triage"], &checkout);
    company.co("chef", &["route", &task], &checkout);
    company.co("chef", &["step", &task, "execution"], &checkout);

    let plan = company.at("tasks").join(&task).join("plan.md");
    let base = company.at("base.md");
    fs::write(&base, fs::read(&plan).unwrap_or_default()).expect("the plan it had");
    let body = company.at("plan.md");
    let rows =
        format!("| row | owner | files | state |\n|---|---|---|---|\n| A. the dish | free (cook) | {REPO} | open |\n");
    fs::write(&body, rows).expect("a plan");
    let [base, body] = [base, body].map(|file| file.display().to_string());
    let args = ["plan", &task, "plan.md", "--body-file", &body, "--base-file", &base];
    company.co("captain-1", &args, &checkout);
    company.co("cook-1", &["take", &task, "A."], &checkout);
    company.co("cook-1", &["pr", "link", &task, PR], &checkout);
    let review = company.at("review.json");
    let read = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "the soup", "held": true, "why": "tasted"}]}"#;
    fs::write(&review, read).expect("a review");
    let review = review.display().to_string();
    for who in ["cook-2", "captain-1"] {
        company.co(
            who,
            &["verdict", &task, PR, "--sha", &head, "--findings", &review],
            &checkout,
        );
    }
    company.co("chef", &["task", "show", &task], &checkout);
    for who in ["captain-1", "cook-1"] {
        company.co(who, &["staff", "card"], &checkout);
    }

    let sent: Vec<Outgoing> = company.sent.lock().expect("the messages").clone();
    for Outgoing { address, text, .. } in &sent {
        company.read(&format!("a message to {address}"), &format!("{address}\n{text}"));
    }
    let office = Office::of(&company.at("build"), &company.at("tasks")).expect("its tables read");
    let github = github((PR, &head), BRANCH, "docs/flow.md").expect("the request on GitHub");
    let merged = office.merge(&github, "chef", (PR, &head)).expect("an attempt");
    assert_eq!(merged, Ok(MergeMethod::Squash));

    let faults = &company.faults;
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}
