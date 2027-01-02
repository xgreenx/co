//! The look-ups as the reader's session asks for them: a line in, a line out.

use co_fixtures::tasks::commit_id;
use std::{
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Approvals,
    At,
    Build,
    Config,
    DecisionId,
    Env,
    PrState,
    System,
    company::{
        self,
        OWNER,
    },
};
use co_fixtures::{
    Program as _,
    Suite,
    github::{
        FakeGitHub,
        Repo as _,
        app,
    },
};
use co_github::{
    Association,
    Head,
    Login,
    SearchHit,
    SearchKind,
    github::pull_request::Account,
};
use co_ledger::decisions::{
    Draft,
    Ledger,
};
use co_reader::{
    Looks as _,
    Programs,
    ReaderToml,
    Server,
    World,
};
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        Store,
    },
};
use serde::Deserialize;

const PR: &str = "https://github.com/o/tool/pull/7";

/// An open pull request by one of the repository's own people, or by somebody else.
fn opened(member: bool) -> Head {
    Head {
        sha: commit_id(&"c".repeat(40)),
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        additions: 1,
        deletions: 0,
        files: 1,
        state: PrState::Open,
        draft: false,
        fork: false,
        author: Login::from("someone"),
        member,
        base: "main".to_owned(),
        branch: "feature".to_owned(),
        deleted_base: None,
        asked: Vec::new(),
    }
}

/// A company with one repository, `o/tool`, whose origin/trunk holds `src/run.rs`, and a store with two decisions.
struct Desk {
    suite: Suite,
    store: Store,
    github: FakeGitHub,
    approvals: Approvals,
    programs: Programs,
    env: Env,
}

/// The server's answer to a tool call.
#[derive(Deserialize)]
pub(crate) struct Response {
    result: Outcome,
}

impl Response {
    /// Its text, and whether it is an error.
    pub(crate) fn said(mut self) -> (String, bool) {
        (self.result.content.remove(0).text, self.result.is_error)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    content: Vec<Part>,
    is_error: bool,
}

#[derive(Deserialize)]
struct Part {
    text: String,
}

/// A tool server that a test asks.
pub(crate) trait Asked {
    /// What `call`, a tool call's parameters, is answered, and whether it is an error.
    fn asks(&self, call: &str) -> (String, bool);

    fn answer(&self, call: &str) -> String {
        let (text, is_error) = self.asks(call);
        assert!(!is_error, "{call} was refused: {text}");
        text
    }
}

impl Asked for Desk {
    fn asks(&self, call: &str) -> (String, bool) {
        let out = self.serve(&format!(
            r#"{{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {call}}}"#
        ));
        serde_json::from_slice::<Response>(&out)
            .expect("one line")
            .said()
    }
}

impl Desk {
    fn open() -> Desk {
        let suite = Suite::open().expect("a folder");
        let clone = suite.root().join("tool");
        fs::create_dir_all(clone.join("src")).expect("a clone");
        clone.run(&["init", "-q", "-b", "trunk"]);
        fs::write(clone.join("src/run.rs"), "fn run() {\n    wait(30);\n}\n")
            .expect("a file");
        let long: String = (1..=300)
            .map(|at| format!("line {at} {} end-{at}\n", "x".repeat(400)))
            .collect();
        fs::write(clone.join("long.txt"), long).expect("a long file");
        fs::write(clone.join("the clé.txt"), "turn it\n").expect("a file");
        clone.commit_paths(&["."], "run waits half a minute");
        clone.holds_origins("trunk", "HEAD");
        // The working tree is not what a member reads as the default branch.
        fs::write(clone.join("src/run.rs"), "fn run() { wait(99) }\n").expect("an edit");
        clone.run(&["commit", "-q", "-am", "not on main"]);
        let config = Config::load(&Build::compiled()).expect("the build files");
        let mut github = FakeGitHub::new();
        github.head_states.insert(PR.to_owned(), opened(true));
        github
            .files
            .insert(PR.to_owned(), vec!["src/run.rs".to_owned()]);
        let desk = Desk {
            store: Store::folder(suite.root().join("tasks")),
            suite,
            github,
            approvals: config.approvals,
            programs: Programs::default(),
            env: Env::current(),
        };
        desk.decide();
        desk
    }

    /// P-0001, then P-0002 in its place.
    fn decide(&self) {
        let task = self.suite.root().join("tasks/T-0001");
        fs::create_dir_all(&task).expect("a task");
        fs::write(task.join(CURRENT), "").expect("its log");
        fs::write(
            task.join("intake.md"),
            "wait half a minute\nwait a whole minute\n",
        )
        .expect("its intake");
        let now: At = "2026-12-17T10:00:00+00:00".parse().expect("a time");
        let log = self.suite.root().join("tasks/decisions/events.jsonl");
        fs::create_dir_all(log.parent().expect("a folder")).expect("the ledger's folder");
        let mut lines = String::new();
        let rows = [
            ("wait half a minute", 1, None),
            ("wait a whole minute", 2, Some("P-0001")),
        ];
        for (words, line, before) in rows {
            let draft = Draft {
                said: "2026-12-17".parse().expect("a day"),
                words: words.to_owned(),
                settles: format!("run: {words}"),
                task: Some("T-0001".to_owned()),
                source: format!("T-0001/intake.md:{line}")
                    .parse()
                    .expect("a source"),
                supersedes: before.map(|id| id.parse::<DecisionId>().expect("an id")),
                owes_word: false,
                reach: None,
                word: None,
                message: None,
                question: None,
                keeps: None,
                wanted: None,
            };
            let checked = draft
                .checked(&self.approvals, &self.store)
                .expect("a sound draft");
            let ledger = lines.parse::<Ledger>().expect("a ledger");
            let (_, line) = ledger.add(checked, now).expect("a decision");
            lines.push_str(&line.line().expect("a line"));
            lines.push('\n');
            fs::write(&log, &lines).expect("the ledger");
        }
    }

    /// A `co` that prints its arguments.
    fn co(&self) -> PathBuf {
        let co = self.suite.root().join("co");
        if !co.exists() {
            co.script("#!/bin/sh\necho \"help of $*\"\n").expect("a co");
        }
        co
    }

    fn at(&self, path: impl AsRef<Path>) -> PathBuf {
        self.suite.root().join(path)
    }

    /// What `asks` gets of the clone of `o/tool`, and of a repository of this computer where the desk has it.
    fn world<T>(&self, asks: impl FnOnce(&World<'_>) -> T) -> T {
        let runner = System::default();
        let clones = [("o/tool", "tool"), ("this.computer/shop", "shop")]
            .map(|(name, folder)| (name.to_owned(), self.at(folder)));
        let places = [company::Place {
            repo: "this.computer/shop".parse().expect("a repository"),
            checkout: "shop".to_owned(),
            main: "first".to_owned(),
        }];
        asks(&World {
            clones: clones.into_iter().filter(|(_, at)| at.exists()).collect(),
            store: &self.store,
            github: &self.github,
            approvals: &self.approvals,
            closed: Build::compiled().closed_tasks().expect("notes.toml reads"),
            places: &places,
            runner: &runner,
            co: self.co(),
            programs: self.programs.clone(),
            env: self.env.clone(),
        })
    }

    /// What the server prints for `request`.
    fn serve(&self, request: &str) -> Vec<u8> {
        self.world(|world| {
            let mut out = Vec::new();
            Server::new(world)
                .serve(request.as_bytes(), &mut out)
                .expect("an answer");
            out
        })
    }

    fn refusal(&self, call: &str) -> String {
        let (text, is_error) = self.asks(call);
        assert!(is_error, "{call} was answered: {text}");
        assert!(text.contains("proves nothing"), "{text}");
        text
    }
}

#[test]
fn the_list_of_look_ups_is_one_line() {
    let out =
        Desk::open().serve(r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}"#);
    let out = String::from_utf8(out).expect("text");
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.contains(r#""name": "decisions""#), "{out}");
    assert!(
        out.contains(&format!("The owner {OWNER}'s decisions")),
        "{out}"
    );
}

#[test]
fn a_search_and_a_read_show_main_and_not_the_clone_s_working_tree() {
    let desk = Desk::open();

    let found = desk.answer(r#"{"name": "search", "arguments": {"text": "wait("}}"#);
    assert_eq!(found, "#1\no/tool:src/run.rs:2:    wait(30);\n");
    let found = desk.answer(r#"{"name": "search", "arguments": {"text": "turn it"}}"#);
    assert_eq!(found, "#1\no/tool:the clé.txt:1:turn it\n");
    let read =
        desk.answer(r#"{"name": "read", "arguments": {"repository": "tool", "path": "src/run.rs", "start": 2}}"#);
    assert!(
        read.contains("3 lines in all\n2:     wait(30);\n3: }\n"),
        "{read}"
    );
    let folder = desk
        .answer(r#"{"name": "read", "arguments": {"repository": "o/tool", "path": ""}}"#);
    assert_eq!(folder, "#1\nlong.txt\nsrc\nthe clé.txt\n");
    let history = desk.answer(r#"{"name": "history", "arguments": {"repository": "tool", "changed": "wait(30)"}}"#);
    assert!(history.contains("run waits half a minute"), "{history}");
    assert!(!history.contains("not on main"), "{history}");
}

/// The settings name the default branch of a repository of this computer, which has no origin to ask. Break: read any branch
/// `main`, or the one that the clone stands on.
#[test]
fn a_repository_of_this_computer_is_read_on_the_branch_that_the_settings_name() {
    let desk = Desk::open();
    let shop = desk.at("shop");
    shop.init("first");
    fs::write(shop.join("till.rs"), "fn opens() {}\n").expect("a file");
    shop.commit_paths(&["."], "the till");
    shop.run(&["checkout", "-q", "-b", "main"]);
    fs::write(shop.join("till.rs"), "fn closes() {}\n").expect("a file");
    shop.commit_paths(&["."], "aside");
    let read = desk.answer(
        r#"{"name": "read", "arguments": {"repository": "shop", "path": "till.rs"}}"#,
    );
    assert!(read.contains("fn opens() {}"), "{read}");
    // The clone of `o/tool` has no origin to fetch from.
    assert_eq!(desk.world(|world| world.fetch()), ["o/tool"]);
}

/// Break: fetch `main`.
#[test]
fn a_fetch_brings_the_default_branch_whatever_its_name() {
    let desk = Desk::open();
    let (clone, origin) = (desk.at("tool"), desk.at("origin"));
    clone.copy_to(&origin);
    fs::write(origin.join("src/run.rs"), "fn run() { wait(7) }\n").expect("a file");
    origin.commit_paths(&["."], "sooner");
    clone.run(&["remote", "add", "origin", &origin.display().to_string()]);
    assert_eq!(desk.world(|world| world.fetch()), Vec::<String>::new());
    let found = desk.answer(r#"{"name": "search", "arguments": {"text": "wait(7"}}"#);
    assert_eq!(found, "#1\no/tool:src/run.rs:1:fn run() { wait(7) }\n");
}

#[test]
fn what_is_not_there_is_said_and_is_an_answer() {
    let desk = Desk::open();

    let found = desk.answer(r#"{"name": "search", "arguments": {"text": "sleep("}}"#);
    assert_eq!(found, "#1\nnone: no lines found");
    let read = desk.answer(
        r#"{"name": "read", "arguments": {"repository": "tool", "path": "src/gone.rs"}}"#,
    );
    assert_eq!(
        read,
        "#1\nnone: o/tool has no src/gone.rs on its default branch"
    );
}

#[test]
fn a_decision_replaced_since_is_answered_with_the_one_that_holds() {
    let desk = Desk::open();

    let old = desk.answer(r#"{"name": "decisions", "arguments": {"id": "P-0001"}}"#);
    assert!(old.contains("P-0002 (holds, in place of P-0001)"), "{old}");
    let words =
        desk.answer(r#"{"name": "decisions", "arguments": {"words": "Minute WAIT"}}"#);
    assert!(
        words.contains("wait a whole minute") && !words.contains("half"),
        "{words}"
    );
    desk.refusal(r#"{"name": "decisions", "arguments": {}}"#);
}

/// A decision that stays with a closed task's members is named and no more, and no search by its words finds it. Break:
/// leave the closed tasks out of `said`, or of the search.
#[test]
fn a_closed_tasks_decision_is_named_without_its_words() {
    let desk = Desk::open();
    let log = desk.at("tasks/decisions/events.jsonl");
    let ledger = fs::read_to_string(&log).expect("the ledger");
    fs::write(&log, ledger.replace(r#""T-0001""#, r#""T-0008""#)).expect("the ledger");

    let named = desk.answer(r#"{"name": "decisions", "arguments": {"id": "P-0002"}}"#);
    assert_eq!(
        named.lines().last(),
        Some("P-0002 (holds; left out: it stays with the members of T-0008)")
    );
    let found = desk.answer(r#"{"name": "decisions", "arguments": {"words": "minute"}}"#);
    assert!(found.ends_with("none: no decisions found"), "{found}");
}

#[test]
fn a_pull_request_shows_its_state_and_a_file_s_change() {
    let desk = Desk::open();

    let pull = desk.answer(&format!(
        r#"{{"name": "pull", "arguments": {{"link": "{PR}"}}}}"#
    ));
    assert_eq!(pull, format!("#1\n{PR} is open\nchanges src/run.rs\n"));
    desk.refusal(r#"{"name": "pull", "arguments": {"link": "https://github.com/else/where/pull/7"}}"#);
}

/// Break: a renamed file's old path shown as its change.
#[test]
fn a_file_of_a_pull_request_shows_its_patch() {
    let mut desk = Desk::open();
    let patch = "@@ -2 +2 @@\n-    wait(10);\n+    wait(30);";
    let run = "src/run.rs".to_owned();
    desk.github.patches.insert(run.clone(), patch.to_owned());
    desk.github.renamed.insert(run, "src/old.rs".to_owned());

    let file = desk.answer(&format!(
        r#"{{"name": "pull", "arguments": {{"link": "{PR}", "path": "src/run.rs"}}}}"#
    ));
    assert_eq!(file, format!("#1\n{PR} is open\nsrc/run.rs\n{patch}\n"));
}

#[test]
fn a_command_s_help_is_read_and_no_other_word_reaches_a_program() {
    let desk = Desk::open();

    let help = desk.answer(r#"{"name": "help", "arguments": {"command": "co pr link"}}"#);
    assert_eq!(help, "#1\nhelp of help pr link\n");
    for command in [
        "co pr --sha",
        "co pr;id",
        "python3 x",
        "sh",
        "",
        // git and docker would hand these words on to a program of their own.
        "git bisect run reboot",
        "docker run alpine reboot",
    ] {
        desk.refusal(&format!(
            r#"{{"name": "help", "arguments": {{"command": "{command}"}}}}"#
        ));
    }
}

/// Breaks: read no program of the company's; take the shipped row beside its own; leave the company's out of what a reader
/// is told; or take a path for a name.
#[test]
fn a_company_names_the_programs_whose_help_is_read() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let written = |rows: &str| {
        let text = format!("model = \"m\"\ndollars = 1.0\n[repositories]\n{rows}");
        fs::write(folder.path().join("reader.toml"), text)?;
        Ok::<_, Box<dyn Error>>(ReaderToml::of(&Build::at(folder.path()))?.programs())
    };
    assert_eq!(written("")?, Programs::default());
    assert_eq!(
        Programs::default().to_string(),
        "co, gh, git, cargo, kubectl, docker, forge, cast or anvil"
    );

    let mut desk = Desk::open();
    desk.programs = written(
        "[program.rustup]\nasks = \"short\"\nwords = 1\n[program.co]\nasks = \"short\"\nwords = 2\n",
    )?;
    let listed = desk.world(|world| world.list());
    assert!(
        listed.contains("cast, anvil or rustup, each with its"),
        "{listed}"
    );
    let help = |command: &str| {
        format!(r#"{{"name": "help", "arguments": {{"command": "{command}"}}}}"#)
    };
    assert_eq!(desk.answer(&help("co pr link")), "#1\nhelp of pr link -h\n");
    desk.refusal(&help("co pr link again"));

    for name in ["\"../rustup\"", "\"-rustup\"", "\"bin/rustup\"", "\"\""] {
        let row = format!("[program.{name}]\nasks = \"help\"\nwords = 1\n");
        let refused = written(&row).expect_err(name).to_string();
        assert!(refused.contains("names no program"), "{refused}");
    }
    Ok(())
}

#[test]
fn a_place_outside_and_an_answer_with_a_credential_are_refused() {
    let desk = Desk::open();

    for path in ["../tasks", ":(top)src", "--output=x"] {
        desk.refusal(&format!(
            r#"{{"name": "read", "arguments": {{"repository": "tool", "path": "{path}"}}}}"#
        ));
    }
    desk.refusal(
        r#"{"name": "read", "arguments": {"repository": "o/other", "path": ""}}"#,
    );
    desk.refusal(r#"{"name": "write", "arguments": {"path": "x"}}"#);

    let token = format!("ghp_{}", "a".repeat(36));
    let clone = desk.at("tool");
    fs::write(clone.join("key"), format!("{token}\n")).expect("a file");
    clone.commit_paths(&["."], "a key");
    clone.holds_origins("trunk", "HEAD");
    let said = desk.refusal(
        r#"{"name": "read", "arguments": {"repository": "tool", "path": "key"}}"#,
    );
    assert!(!said.contains(&token), "{said}");
}

#[test]
fn a_long_answer_is_cut_and_says_how_much_is_left() {
    let read = Desk::open().answer(
        r#"{"name": "read", "arguments": {"repository": "tool", "path": "long.txt"}}"#,
    );
    let shown = read
        .lines()
        .skip(2)
        .filter(|line| line.contains("line "))
        .count();
    assert!(
        read.len() < 6_000 && shown > 5,
        "{} bytes, {shown} lines",
        read.len()
    );
    assert!(
        read.ends_with(&format!("… {} more lines: ask more narrowly", 300 - shown)),
        "{read}"
    );
}

#[test]
fn a_wide_search_shows_its_first_hits_only() {
    let found =
        Desk::open().answer(r#"{"name": "search", "arguments": {"text": "line "}}"#);
    let shown = found
        .lines()
        .filter(|line| line.contains("long.txt:"))
        .count();
    assert!(
        found.len() < 2_100 && shown > 2,
        "{} bytes, {shown} lines",
        found.len()
    );
    assert!(found.contains("more lines: ask more narrowly"), "{found}");
}

#[test]
fn a_hit_far_into_a_long_line_shows_the_words_around_it() {
    let desk = Desk::open();

    let found = desk.answer(
        r#"{"name": "search", "arguments": {"text": "End-77", "any_case": true}}"#,
    );
    assert!(
        found.contains("long.txt:77:… xxx") && found.contains("xxx end-77"),
        "{found}"
    );
    let start = desk.answer(r#"{"name": "search", "arguments": {"text": "line 77 "}}"#);
    assert!(start.contains("long.txt:77:line 77 xxx"), "{start}");
}

/// Break: ask nobody who opened it, and a stranger's title and diff reach the reader.
#[test]
fn a_pull_request_from_outside_is_not_shown() {
    let mut desk = Desk::open();
    let theirs = PR.replace("/7", "/8");
    let ours = PR.replace("/7", "/9");
    desk.github
        .head_states
        .insert(theirs.clone(), opened(false));
    let app = Head {
        author: app(),
        ..opened(false)
    };
    desk.github.head_states.insert(ours.clone(), app);
    let at: At = "2026-12-22T15:00:00+00:00".parse().expect("a moment");
    let hit = |url: &str| SearchHit {
        url: url.to_owned(),
        title: format!("title of {url}"),
        author: Account {
            login: Login::from("someone"),
        },
        author_association: Association::Outside,
        created_at: at,
        updated_at: at,
        labels: Vec::new(),
        assignees: Vec::new(),
        is_draft: false,
    };
    let found = [PR, &theirs, &ours].map(hit).to_vec();
    let asked = (SearchKind::Prs, "--repo=o/tool waits".to_owned());
    desk.github.found.insert(asked, found);

    let listed = desk.answer(
        r#"{"name": "pulls", "arguments": {"repository": "o/tool", "words": "waits"}}"#,
    );
    assert!(
        listed.contains(PR) && listed.contains(&ours) && !listed.contains(&theirs),
        "{listed}"
    );
    assert!(listed.contains("left out: 1,"), "{listed}");
    desk.refusal(&format!(
        r#"{{"name": "pull", "arguments": {{"link": "{theirs}"}}}}"#
    ));
}

/// Break: start gh without the empty settings: it ends at the login that it may not read.
#[test]
fn gh_s_help_is_read_while_its_login_is_closed() {
    let mut desk = Desk::open();
    let home = desk.at("home");
    fs::create_dir(&home).expect("a home");
    let gh = home.join("gh");
    gh.stand_in("#!/bin/sh\necho \"help of $*\"\n")
        .expect("a gh");
    gh.login_closes(&home).expect("it closes");
    for (name, value) in [
        ("HOME", home.display().to_string()),
        ("PATH", format!("{}:/usr/bin:/bin", home.display())),
    ] {
        desk.env.0.insert(name.into(), value.into());
    }
    let help = desk.answer(r#"{"name": "help", "arguments": {"command": "gh pr view"}}"#);
    assert!(help.contains("pr view"), "{help}");
}
