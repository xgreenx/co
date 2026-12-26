//! A small program, with the index an indexer would write of it.

use std::{
    path::Path,
    process::Command,
};

use co_callers::{
    Asked,
    BuildError,
    Changed,
    Index,
    Reaches,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

/// The program's file.
pub(crate) const LIB: &str = "crates/post/src/lib.rs";
/// Its tests' file.
pub(crate) const TESTS: &str = "crates/post/tests/post.rs";

const CODE: &str = r#"#[derive(Parser)]
pub struct Cli {
    area: Area,
}

#[derive(Subcommand)]
pub enum Area {
    Send(SendArgs),
    #[command(name = "look")]
    Watch(WatchArgs),
    #[command(subcommand)]
    Hook(HookArgs),
}

impl Area {
    fn run(self) {
        SendArgs::run();
        WatchArgs::run();
    }
}

#[derive(Subcommand)]
pub enum HookArgs {
    BeforeStop(StopArgs),
}

pub struct SendArgs {}

impl SendArgs {
    fn run() {
        deliver();
    }
}

pub struct WatchArgs {}

impl WatchArgs {
    fn run() {
        listed();
    }
}

pub struct StopArgs {}

impl StopArgs {
    fn run() {
        listed();
    }
}

pub trait Duty {
    fn pass();
}

pub struct Drill {}

impl Duty for Drill {
    const NAME: &'static str = "the drill";
    fn pass() {
        deliver();
    }
}

fn deliver() {
    // Says it once.
    checked();
    LIMIT;
}

const LIMIT: u32 = 3;

fn checked() {
    size();
}

fn size() {
    1;
}

fn listed() {
    Box::<dyn Carries>::carry();
}

pub trait Carries {
    fn carry();
}

pub struct Post {}

impl Carries for Post {
    fn carry() {
        2;
    }
}

pub struct Settings {}

impl FromStr for Settings {
    fn from_str() {
        3;
    }
}

fn read_settings() {
    toml::from_str::<Settings>();
}
"#;

const TEST_CODE: &str = r#"#[test]
fn a_text_is_sent() {
    co(&["send", "text"]);
}

#[test]
fn a_size_is_told() {
    size();
}
"#;

const RULES: &str = r#"
[[entry]]
kind = "command"
command = ""

[[entry]]
kind = "hook"
command = "hook"

[[entry]]
kind = "duty"
trait = "Duty"

[[entry]]
kind = "file-form"
calls = "toml::from_str"
"#;

/// What the names on one line mean: a word of the line, the symbol, and the text on which its item begins where it is
/// defined there.
pub(crate) type Name = (&'static str, &'static str, Option<&'static str>);

const NAMES: &[Name] = &[
    ("struct Cli", "Cli#", Some("#[derive(Parser)]")),
    ("derive(Parser)", "clap_derive Parser:", None),
    ("    area: Area", "Area#", None),
    (
        "enum Area",
        "Area#",
        Some("#[derive(Subcommand)]\npub enum Area"),
    ),
    (
        "derive(Subcommand)]\npub enum Area",
        "clap_derive Subcommand:",
        None,
    ),
    ("    Send(", "Area#Send#", Some("    Send(")),
    ("    Send(", "SendArgs#", None),
    ("    Watch(", "Area#Watch#", Some("    #[command(name")),
    ("    Watch(", "WatchArgs#", None),
    (
        "    Hook(",
        "Area#Hook#",
        Some("    #[command(subcommand)]"),
    ),
    ("    Hook(", "HookArgs#", None),
    (
        "fn run(self)",
        "impl#[Area]run().",
        Some("    fn run(self)"),
    ),
    ("SendArgs::run()", "impl#[SendArgs]run().", None),
    ("WatchArgs::run()", "impl#[WatchArgs]run().", None),
    (
        "enum HookArgs",
        "HookArgs#",
        Some("#[derive(Subcommand)]\npub enum HookArgs"),
    ),
    (
        "derive(Subcommand)]\npub enum HookArgs",
        "clap_derive Subcommand:",
        None,
    ),
    (
        "    BeforeStop(",
        "HookArgs#BeforeStop#",
        Some("    BeforeStop("),
    ),
    ("    BeforeStop(", "StopArgs#", None),
    ("struct SendArgs", "SendArgs#", Some("pub struct SendArgs")),
    (
        "fn run() {\n        deliver",
        "impl#[SendArgs]run().",
        Some("    fn run() {\n        deliver"),
    ),
    (
        "        deliver();\n    }\n}\n\npub struct WatchArgs",
        "deliver().",
        None,
    ),
    (
        "struct WatchArgs",
        "WatchArgs#",
        Some("pub struct WatchArgs"),
    ),
    (
        "fn run() {\n        listed();\n    }\n}\n\npub struct StopArgs",
        "impl#[WatchArgs]run().",
        Some("    fn run() {\n        listed();\n    }\n}\n\npub struct StopArgs"),
    ),
    (
        "        listed();\n    }\n}\n\npub struct StopArgs",
        "listed().",
        None,
    ),
    ("struct StopArgs", "StopArgs#", Some("pub struct StopArgs")),
    (
        "fn run() {\n        listed();\n    }\n}\n\npub trait Duty",
        "impl#[StopArgs]run().",
        Some("    fn run() {\n        listed();\n    }\n}\n\npub trait Duty"),
    ),
    (
        "        listed();\n    }\n}\n\npub trait Duty",
        "listed().",
        None,
    ),
    ("trait Duty", "Duty#", Some("pub trait Duty")),
    ("fn pass();", "Duty#pass().", Some("    fn pass();")),
    ("struct Drill", "Drill#", Some("pub struct Drill")),
    (
        "const NAME",
        "impl#[Drill][Duty]NAME.",
        Some("    const NAME"),
    ),
    (
        "fn pass() {",
        "impl#[Drill][Duty]pass().",
        Some("    fn pass() {"),
    ),
    (
        "        deliver();\n    }\n}\n\nfn deliver",
        "deliver().",
        None,
    ),
    ("fn deliver()", "deliver().", Some("fn deliver()")),
    ("    checked();", "checked().", None),
    ("    LIMIT;", "LIMIT.", None),
    ("const LIMIT", "LIMIT.", Some("const LIMIT")),
    ("fn checked()", "checked().", Some("fn checked()")),
    ("    size();\n}\n\nfn size", "size().", None),
    ("fn size()", "size().", Some("fn size()")),
    ("fn listed()", "listed().", Some("fn listed()")),
    ("Carries>::carry()", "Carries#carry().", None),
    ("trait Carries", "Carries#", Some("pub trait Carries")),
    ("fn carry();", "Carries#carry().", Some("    fn carry();")),
    ("struct Post", "Post#", Some("pub struct Post")),
    (
        "fn carry() {",
        "impl#[Post][Carries]carry().",
        Some("    fn carry() {"),
    ),
    ("struct Settings", "Settings#", Some("pub struct Settings")),
    (
        "fn from_str() {",
        "impl#[Settings][FromStr]from_str().",
        Some("    fn from_str() {"),
    ),
    (
        "fn read_settings()",
        "read_settings().",
        Some("fn read_settings()"),
    ),
    ("toml::from_str::<", "toml de/from_str().", None),
    ("toml::from_str::<", "Settings#", None),
];

const TEST_NAMES: &[Name] = &[
    (
        "fn a_text_is_sent()",
        "tests/a_text_is_sent().",
        Some("#[test]\nfn a_text"),
    ),
    (
        "fn a_size_is_told()",
        "tests/a_size_is_told().",
        Some("#[test]\nfn a_size"),
    ),
    ("    size();", "size().", None),
];

/// A field of a protocol buffer that holds bytes.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    let mut field = vec![number << 3 | 2];
    let mut length = bytes.len();
    while length > 0x7f {
        field.push((length & 0x7f) as u8 | 0x80);
        length >>= 7;
    }
    field.push(length as u8);
    field.extend(bytes);
    field
}

/// The number, from 0, of the line on which `needle` begins in `text`, past the line breaks that `needle` begins with.
fn line(text: &str, needle: &str) -> u8 {
    let at = text.find(needle).unwrap_or_else(|| panic!("no {needle:?}"));
    u8::try_from(text[..at].matches('\n').count()).expect("a small file")
}

/// The last line of the item that begins on `first`: the next one that closes it at its own indent.
fn last(text: &str, first: u8) -> u8 {
    let lines: Vec<&str> = text.lines().collect();
    let first = usize::from(first);
    let head = lines[first..]
        .iter()
        .position(|line| !line.trim_start().starts_with("#["))
        .expect("an item")
        + first;
    let indent = lines[head].len() - lines[head].trim_start().len();
    let closed = lines[head].ends_with(['}', ';', ',', ')']);
    let more = lines[head + 1..]
        .iter()
        .position(|line| *line == format!("{}}}", " ".repeat(indent)));
    let last = if closed {
        head
    } else {
        head + 1 + more.expect("a closed item")
    };
    u8::try_from(last).expect("a small file")
}

fn document(file: &str, text: &str, names: &[Name], columns: bool) -> Vec<u8> {
    let mut document = field(1, file.as_bytes());
    for (needle, symbol, item) in names {
        // A needle of several lines names its first, but for a comment's or an attribute's.
        let at = line(text, needle);
        let (package, path) = symbol.split_once(' ').unwrap_or(("post", symbol));
        let own = path.trim_end_matches(['(', ')', '.', '#', '/']);
        let own = own.rsplit([']', '/', '#', '(']).next().unwrap_or(own);
        let named = text
            .lines()
            .nth(usize::from(at))
            .and_then(|line| line.rfind(own));
        let column = u8::try_from(named.filter(|_| columns).unwrap_or_default())
            .expect("a short line");
        let mut name = field(1, &[at, column, column + 1]);
        name.extend(field(
            2,
            format!("scip cargo {package} 1.0.0 {path}").as_bytes(),
        ));
        if let Some(item) = item {
            // An empty one is the whole file.
            let first = line(text, item);
            let last = match item.is_empty() {
                true => u8::try_from(text.lines().count() - 1).expect("a small file"),
                false => last(text, first.max(at)),
            };
            name.extend([3 << 3, 1]);
            name.extend(field(7, &[first, 0, last, 1]));
        }
        document.extend(field(2, &name));
    }
    document
}

/// What an indexer writes of the program.
pub(crate) fn scip() -> Vec<u8> {
    scip_with(&[])
}

/// What it writes where `names` stand in the program too, on lines that `CODE` has.
pub(crate) fn scip_with(names: &[Name]) -> Vec<u8> {
    let mut scip = field(1, b"");
    scip.extend(field(
        2,
        &document(LIB, CODE, &[NAMES, names].concat(), true),
    ));
    scip.extend(field(2, &document(TESTS, TEST_CODE, TEST_NAMES, true)));
    scip
}

/// The program in a repository, with the index of its first commit.
pub(crate) struct Post {
    folder: TempDir,
    /// The file that a change of it changes.
    file: &'static str,
    pub(crate) base: Sha,
    pub(crate) index: Index,
}

impl Post {
    pub(crate) fn new() -> Post {
        Post::of(
            &[(LIB, CODE), (TESTS, TEST_CODE), ("callers.toml", RULES)],
            &scip(),
        )
    }

    /// Another program, of `files`, of which an indexer wrote `scip`.
    fn of(files: &[(&str, &str)], scip: &[u8]) -> Post {
        let folder = tempfile::tempdir().expect("a folder");
        folder.path().init("main");
        for (file, text) in files {
            write(folder.path(), file, text);
        }
        let base: Sha = folder
            .path()
            .commit_all("the program")
            .parse()
            .expect("a commit");
        let index = Index::of(folder.path(), base.clone(), scip, &System::default())
            .expect("an index");
        Post {
            folder,
            file: LIB,
            base,
            index,
        }
    }

    /// A program of the text `code` alone, in which the `names` stand, beside a test of the text `test`; it has no file
    /// that tells its entry points.
    pub(crate) fn plain(code: &str, names: &[Name], test: &str) -> Post {
        Post::placed(LIB, code, names, test)
    }

    /// The same, whose text is the file `file`.
    pub(crate) fn placed(
        file: &'static str,
        code: &str,
        names: &[Name],
        test: &str,
    ) -> Post {
        Post::told(file, code, names, test, true)
    }

    /// The program of the text `code`, of which the index tells the line of each name and no column.
    pub(crate) fn by_lines(code: &str, names: &[Name]) -> Post {
        Post::told(LIB, code, names, "", false)
    }

    fn told(
        file: &'static str,
        code: &str,
        names: &[Name],
        test: &str,
        columns: bool,
    ) -> Post {
        let mut scip = field(1, b"");
        scip.extend(field(2, &document(file, code, names, columns)));
        scip.extend(field(2, &document(TESTS, test, &[], columns)));
        Post {
            file,
            ..Post::of(&[(file, code), (TESTS, test)], &scip)
        }
    }

    /// A page of the `scripts`, each a file with its text and the names in it, beside a browser's test of the text `test`.
    /// A change of it changes the first.
    pub(crate) fn page(
        scripts: &[(&'static str, &str, &[Name])],
        test: &str,
        more: &[(&str, &str)],
    ) -> Post {
        const SPEC: &str = "e2e/page.spec.ts";
        let mut scip = field(1, b"");
        let mut files = vec![(SPEC, test)];
        files.extend(more);
        for (file, text, names) in scripts {
            scip.extend(field(2, &document(file, text, names, true)));
            files.push((file, text));
        }
        scip.extend(field(2, &document(SPEC, test, &[], true)));
        let page = Post::of(&files, &scip);
        Post {
            file: scripts[0].0,
            ..page
        }
    }

    /// A commit that no longer tells the entry points.
    pub(crate) fn without_rules(&self) -> Sha {
        std::fs::remove_file(self.folder.path().join("callers.toml")).expect("removed");
        self.folder
            .path()
            .commit_all("no rules")
            .parse()
            .expect("a commit")
    }

    /// What the index of `commit` is, if the indexer wrote `scip` of it.
    pub(crate) fn indexed(&self, commit: &Sha, scip: &[u8]) -> Result<Index, BuildError> {
        Index::of(self.folder.path(), commit.clone(), scip, &System::default())
    }

    /// What `co-callers scripts` writes of its first commit.
    pub(crate) fn scripts(&self) -> String {
        let settings = self.folder.path().join("scripts.json");
        let done = Command::new(env!("CARGO_BIN_EXE_co-callers"))
            .args(["scripts", self.base.as_str()])
            .arg(&settings)
            .current_dir(self.folder.path())
            .status();
        assert!(done.expect("it starts").success());
        std::fs::read_to_string(settings).expect("the settings")
    }

    /// The change from `base` to `head`.
    pub(crate) fn asked(&self, base: &Sha, head: &Sha) -> Asked<'_> {
        Asked {
            clone: self.folder.path(),
            base: base.clone(),
            head: head.clone(),
        }
    }

    /// The program's text now.
    pub(crate) fn text(&self) -> String {
        std::fs::read_to_string(self.folder.path().join(self.file)).expect("the program")
    }

    /// Puts `text` into the file `file`, for the next commit.
    pub(crate) fn write(&self, file: &str, text: &str) {
        write(self.folder.path(), file, text);
    }

    /// A commit of all that was written.
    pub(crate) fn commit(&self) -> Sha {
        self.folder
            .path()
            .commit_all("a change")
            .parse()
            .expect("a commit")
    }

    pub(crate) fn git(&self, args: &[&str]) {
        self.folder.path().run(args);
    }

    /// Whether the clone has the file `file`.
    pub(crate) fn has(&self, file: &str) -> bool {
        self.folder.path().join(file).exists()
    }

    /// A commit that puts `new` in the place of each `old` in the program.
    pub(crate) fn change(&self, changes: &[(&str, &str)]) -> Sha {
        let mut text = self.text();
        for (old, new) in changes {
            assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
            text = text.replace(old, new);
        }
        write(self.folder.path(), self.file, &text);
        self.folder
            .path()
            .commit_all("a change")
            .parse()
            .expect("a commit")
    }

    pub(crate) fn reaches(&self, base: &Sha, head: Sha) -> Reaches {
        let asked = self.asked(base, &head);
        self.index
            .reaches(&asked, &System::default())
            .expect("git answers")
    }

    /// The names that a change of `changes` changes.
    pub(crate) fn changed(&self, changes: &[(&str, &str)]) -> Vec<Changed> {
        let head = self.change(changes);
        self.reaches(&self.base, head).changed
    }
}

pub(crate) fn write(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    std::fs::write(path, text).expect("written");
}
