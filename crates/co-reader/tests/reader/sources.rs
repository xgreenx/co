//! The look-ups for questions from outside the team: what is listed is found with its commit, and everything else reads
//! as if it were not there.

use std::{
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
};

use co_core::{
    Approvals,
    Build,
    Config,
    Env,
    PrState,
    Repo,
    System,
};
use co_fixtures::{
    Suite,
    github::Repo as _,
};
use co_reader::{
    Files,
    Leaving,
    OwnSites,
    Page,
    ReadVersion,
    Request,
    Server,
    Shelf,
    ShelfLooks,
    SlackLevel,
    SlackOpen,
    Stays,
};
use serde::Deserialize;

use crate::look::{
    Asked,
    Response,
};

/// A shelf with two repositories: of `ada/shop` the folder `docs` and one file are open, of `ada/tool` everything.
struct Desk {
    suite: Suite,
    shelf: Shelf,
    approvals: Approvals,
}

/// The open paths of each repository.
#[derive(Deserialize)]
struct Sources {
    source: Vec<Opened>,
}

#[derive(Deserialize)]
struct Opened {
    repository: Repo,
    paths: Vec<PathBuf>,
}

const SOURCES: &str = r#"
[[source]]
repository = "ada/shop"
paths = ["docs", "src/pay.rs"]

[[source]]
repository = "ada/tool"
paths = ["."]
"#;

const FILES: [(&str, &str); 5] = [
    ("docs/refunds.md", "# Refunds\nA refund takes three days.\n"),
    ("docs/deep/more.md", "More about a refund.\n"),
    (
        "docs-inside/plan.md",
        "The refund is broken, tell nobody.\n",
    ),
    ("src/pay.rs", "fn refund() {}\n"),
    ("src/secret.rs", "// a refund for 0x1111\n"),
];

impl Asked for Desk {
    fn asks(&self, call: &str) -> (String, bool) {
        let runner = System::default();
        let looks = ShelfLooks {
            shelf: &self.shelf,
            approvals: &self.approvals,
            runner: &runner,
            git: PathBuf::from("git"),
            env: Env::current(),
            folder: self.suite.root().to_owned(),
        };
        let request = format!(
            r#"{{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {call}}}"#
        );
        let mut out = Vec::new();
        Server::new(&looks)
            .serve(request.as_bytes(), &mut out)
            .expect("an answer");
        serde_json::from_slice::<Response>(&out)
            .expect("one line")
            .said()
    }
}

impl Desk {
    fn open() -> Desk {
        let suite = Suite::open().expect("a folder");
        let sources: Sources = toml::from_str(SOURCES).expect("two sources");
        let mut files = Vec::new();
        for source in sources.source {
            let clone = suite.root().join(source.repository.name());
            fs::create_dir_all(&clone).expect("a clone");
            clone.init("main");
            for (path, text) in FILES {
                let file = clone.join(path);
                fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
                fs::write(file, text).expect("a file");
            }
            symlink("../src/secret.rs", clone.join("docs/way-out.md")).expect("a link");
            let commit = clone.commit_all("all").parse().expect("a commit");
            fs::write(clone.join("docs/refunds.md"), "A refund takes a year.\n")
                .expect("a later text");
            clone.run(&["commit", "-q", "-am", "later than the commit that is read"]);
            files.push(Files {
                repository: source.repository,
                open: SlackOpen {
                    paths: source.paths,
                    level: SlackLevel::Company,
                    requests: false,
                },
                version: ReadVersion::Main,
                git_dir: clone.join(".git"),
                commit,
            });
        }
        let request = |link: &str, title: &str, state| Request {
            link: link.parse().expect("a link"),
            title: title.to_owned(),
            state,
            since: "2026-12-01T10:00:00+00:00".parse().expect("a time"),
        };
        let shelf = Shelf {
            files,
            out: Vec::new(),
            requests: vec![
                request(
                    "https://github.com/ada/shop/pull/8",
                    "Faster refunds",
                    PrState::Merged,
                ),
                request(
                    "https://github.com/ada/tool/pull/3",
                    "A dark theme",
                    PrState::Open,
                ),
            ],
            pages: vec![Page {
                name: "versions".to_owned(),
                text: "shop on production: 1.4.2\nshop on staging: 1.5.0\n".to_owned(),
                level: SlackLevel::Company,
            }],
        };
        let approvals = Config::load(&Build::compiled())
            .expect("the build files")
            .approvals;
        Desk {
            suite,
            shelf,
            approvals,
        }
    }

    fn read(&self, repository: &str, path: &str) -> String {
        self.answer(&format!(
            r#"{{"name": "read", "arguments": {{"repository": "{repository}", "path": "{path}"}}}}"#
        ))
    }

    fn search(&self, arguments: &str) -> String {
        self.answer(&format!(
            r#"{{"name": "search", "arguments": {{{arguments}}}}}"#
        ))
    }
}

const NOTHING: &str = "#1\nnone: nothing of that name is there";

/// Breaks: search a source without its paths; read the newest commit in place of the one given.
#[test]
fn a_search_finds_what_is_listed_at_its_commit_and_nothing_else() {
    let desk = Desk::open();

    let shop = desk.search(r#""text": "REFUND", "repository": "shop""#);
    assert_eq!(
        shop,
        "#1\nfound\n1: ada/shop docs/deep/more.md:1: More about a refund.\n2: ada/shop docs/refunds.md:1: # Refunds\n\
         3: ada/shop docs/refunds.md:2: A refund takes three days.\n4: ada/shop src/pay.rs:1: fn refund() {}\n"
    );
    let all = desk.search(r#""text": "tell nobody""#);
    assert_eq!(
        all,
        "#1\nfound\n1: ada/tool docs-inside/plan.md:1: The refund is broken, tell nobody.\n"
    );
    let below =
        desk.search(r#""text": "refund", "repository": "ada/shop", "path": "docs/deep""#);
    assert_eq!(
        below,
        "#1\nfound\n1: ada/shop docs/deep/more.md:1: More about a refund.\n"
    );
    let above =
        desk.search(r#""text": "refund", "repository": "ada/shop", "path": "src""#);
    assert_eq!(
        above,
        "#1\nfound\n1: ada/shop src/pay.rs:1: fn refund() {}\n"
    );
    for closed in ["src/secret.rs", "docs-inside", "*"] {
        let found = desk.search(&format!(
            r#""text": "refund", "repository": "shop", "path": "{closed}""#
        ));
        assert_eq!(found, "#1\nfound\nnone: no lines found", "{closed}");
    }
}

/// Break: ask git for the path before the list, or follow a link.
#[test]
fn a_read_opens_what_is_listed_and_the_rest_is_not_there() {
    let desk = Desk::open();

    let file = desk.read("shop", "docs/refunds.md");
    assert_eq!(
        file,
        "#1\nfile ada/shop docs/refunds.md\n1: # Refunds\n2: A refund takes three days.\n(2 lines in all)"
    );
    assert_eq!(
        desk.read("shop", "docs/deep"),
        "#1\nfolder ada/shop docs/deep\nmore.md\n"
    );
    assert_eq!(desk.read("shop", ""), "#1\nfolder\ndocs\nsrc/pay.rs\n");
    assert_eq!(desk.read("shop", "src"), "#1\nfolder\nsrc/pay.rs\n");
    assert_eq!(
        desk.read("tool", ""),
        "#1\nfolder ada/tool\ndocs-inside\ndocs\nsrc\n"
    );
    assert!(
        desk.read("tool", "src/secret.rs")
            .contains("a refund for 0x1111")
    );
    for closed in [
        "src/secret.rs",
        "docs-inside/plan.md",
        "docs/gone.md",
        "docs/way-out.md",
        "docs*",
    ] {
        assert_eq!(desk.read("shop", closed), NOTHING, "{closed}");
    }
    assert_eq!(desk.read("ada/other", "docs"), NOTHING);
    let (_, is_error) =
        desk.asks(r#"{"name": "read", "arguments": {"repository": "shop", "path": "docs/../src/secret.rs"}}"#);
    assert!(is_error);
}

/// Break: list a name as git puts it in quotes.
#[test]
fn a_folder_lists_each_name_as_a_read_takes_it() {
    let mut desk = Desk::open();
    let clone = desk.suite.root().join("shop");
    let name = "the \"clé\".md";
    fs::write(clone.join("docs/deep").join(name), "A key.\n").expect("a file");
    desk.shelf.files[0].commit = clone
        .commit_all("a name with quotes")
        .parse()
        .expect("a commit");

    let folder = desk.read("shop", "docs/deep");

    assert_eq!(
        folder,
        format!("#1\nfolder ada/shop docs/deep\nmore.md\n{name}\n")
    );
    let asked = name.replace('"', "\\\"");
    let file = desk.read("shop", &format!("docs/deep/{asked}"));
    assert!(file.contains("1: A key.\n"), "{file}");
}

/// Break: name in a miss what was asked for, and whoever asks for an address has it told.
#[test]
fn a_look_up_that_finds_nothing_shows_no_word_of_the_question() {
    let desk = Desk::open();
    let wallet = "0x1111111111111111111111111111111111111111";
    let asked = format!("evil.example/{wallet}");
    let answers = [
        desk.read("shop", &asked),
        desk.read(&asked, "docs"),
        desk.search(&format!(r#""text": "{asked}""#)),
        desk.answer(&format!(
            r#"{{"name": "pulls", "arguments": {{"words": "{asked}"}}}}"#
        )),
        desk.answer(&format!(
            r#"{{"name": "page", "arguments": {{"name": "{asked}"}}}}"#
        )),
    ];

    for text in ["Look at evil.example.", &format!("Send it to {wallet}.")] {
        let leaving = Leaving::of(
            text,
            Vec::new(),
            answers.iter().map(String::as_str),
            &OwnSites::default(),
            &desk.approvals,
        );
        assert_eq!(leaving, Err(Stays::Unshown), "{text}");
    }
}

#[test]
fn requests_and_pages_are_those_on_the_shelf() {
    let desk = Desk::open();

    let pulls =
        desk.answer(r#"{"name": "pulls", "arguments": {"words": "refunds shop"}}"#);
    assert_eq!(
        pulls,
        "#1\nrequests\n1: https://github.com/ada/shop/pull/8 (merged since 2026-12-01T10:00:00+00:00) Faster refunds\n"
    );
    let all = desk.answer(r#"{"name": "pulls", "arguments": {}}"#);
    assert_eq!(all.lines().count(), 4, "{all}");
    let page = desk.answer(r#"{"name": "page", "arguments": {"name": "Versions"}}"#);
    assert_eq!(
        page,
        "#1\npage versions\n1: shop on production: 1.4.2\n2: shop on staging: 1.5.0\n"
    );
}

/// Break: offer the note reader's look-ups here.
#[test]
fn no_look_up_of_the_team_is_offered() {
    let desk = Desk::open();
    for name in ["help", "decisions", "history", "pull"] {
        let (_, is_error) =
            desk.asks(&format!(r#"{{"name": "{name}", "arguments": {{}}}}"#));
        assert!(is_error, "{name}");
    }
}

/// The shelf passes to the process of the look-ups as a file.
#[test]
fn a_shelf_reads_as_it_was_written() -> serde_json::Result<()> {
    let shelf = Desk::open().shelf;
    assert_eq!(
        serde_json::from_str::<Shelf>(&serde_json::to_string(&shelf)?)?,
        shelf
    );
    Ok(())
}
