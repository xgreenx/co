//! A small program, with the index an indexer would write of it.

use std::{
    cell::RefCell,
    path::Path,
};

use co_callers::{
    Asked,
    BuildError,
    Changed,
    Index,
    Reaches,
    Traces,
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
name = "NAME"

[[entry]]
kind = "file-form"
calls = "toml::from_str"
"#;

/// What the names on one line mean: a word of the line, the symbol, and the text on which its item begins where it is
/// defined there.
pub(crate) type Name<'n> = (&'n str, &'n str, Option<&'n str>);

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

/// A number as a protocol buffer writes it.
fn number(mut number: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while number > 0x7f {
        bytes.push((number & 0x7f) as u8 | 0x80);
        number >>= 7;
    }
    bytes.push(number as u8);
    bytes
}

/// A field of a protocol buffer that holds bytes.
fn field(of: u8, bytes: &[u8]) -> Vec<u8> {
    [&[of << 3 | 2], number(bytes.len()).as_slice(), bytes].concat()
}

/// A field that holds `numbers`.
fn numbers(of: u8, numbers: &[usize]) -> Vec<u8> {
    let numbers: Vec<u8> = numbers.iter().flat_map(|one| number(*one)).collect();
    field(of, &numbers)
}

/// The number, from 0, of the line that holds the byte `at` of `text`.
fn line(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count()
}

/// The last line of the item that begins on `first`: the next one that closes it at its own indent.
fn last(text: &str, first: usize) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut head = first;
    while lines[head].trim_start().starts_with(['#', '/']) {
        // An attribute of several lines ends at its own indent too.
        let own = indent(lines[head]);
        if lines[head].ends_with('(') {
            head += 1;
            while indent(lines[head]) > own {
                head += 1;
            }
        }
        head += 1;
    }
    if lines[head].ends_with(['}', ';', ',', ')']) {
        return head;
    }
    let closing = format!("{}}}", " ".repeat(indent(lines[head])));
    let more = lines[head + 1..].iter().position(|line| *line == closing);
    head + 1 + more.expect("a closed item")
}

/// A [`Name`] by its place in a text.
#[derive(Clone)]
struct Placed {
    /// The byte of the line on which it stands.
    at: usize,
    symbol: String,
    item: Option<Begins>,
}

/// Where an item begins.
#[derive(Clone, Copy)]
enum Begins {
    /// It is the whole file.
    File,
    At(usize),
}

impl Placed {
    fn of(text: &str, (needle, symbol, item): &Name) -> Placed {
        let find =
            |needle: &str| text.find(needle).unwrap_or_else(|| panic!("no {needle:?}"));
        Placed {
            at: find(needle),
            symbol: (*symbol).to_owned(),
            item: item.map(|item| match item.is_empty() {
                true => Begins::File,
                false => Begins::At(find(item)),
            }),
        }
    }

    /// Itself once `new` stands in the place of `old`, which begins at `begin`; none where its line went.
    fn after(self, begin: usize, old: &str, new: &str) -> Option<Placed> {
        let moved = |at: usize| {
            let within = match at.checked_sub(begin) {
                None => return Some(at),
                Some(within) if within >= old.len() => {
                    return Some(at - old.len() + new.len());
                }
                Some(within) => within,
            };
            let rest = old[within..]
                .lines()
                .next()
                .filter(|rest| !rest.is_empty())?;
            Some(begin + new.find(rest)?)
        };
        Some(Placed {
            at: moved(self.at)?,
            item: self.item.map(|item| match item {
                Begins::File => Begins::File,
                Begins::At(at) => Begins::At(moved(at).unwrap_or(begin)),
            }),
            ..self
        })
    }

    /// What an indexer writes of it, with its column where `columns` says so.
    fn written(&self, text: &str, columns: bool) -> Vec<u8> {
        let at = line(text, self.at);
        let (package, path) = self
            .symbol
            .split_once(' ')
            .unwrap_or(("post", &self.symbol));
        let own = path.trim_end_matches(['(', ')', '.', '#', '/']);
        let own = own.rsplit([']', '/', '#', '(']).next().unwrap_or(own);
        let named = text.lines().nth(at).and_then(|line| line.rfind(own));
        let column = named.filter(|_| columns).unwrap_or_default();
        let mut name = numbers(1, &[at, column, column + 1]);
        name.extend(field(
            2,
            format!("scip cargo {package} 1.0.0 {path}").as_bytes(),
        ));
        if let Some(item) = self.item {
            let (first, last) = match item {
                Begins::File => (0, text.lines().count() - 1),
                Begins::At(item) => {
                    let first = line(text, item);
                    (first, last(text, first))
                }
            };
            name.extend([3 << 3, 1]);
            name.extend(numbers(7, &[first, 0, last, 1]));
        }
        name
    }
}

/// What an indexer knows of a file.
struct Known {
    file: String,
    names: Vec<Placed>,
    /// Whether it tells the column of each name.
    columns: bool,
}

impl Known {
    fn of(file: &str, text: &str, names: &[Name]) -> Known {
        Known {
            file: file.to_owned(),
            names: names.iter().map(|name| Placed::of(text, name)).collect(),
            columns: true,
        }
    }

    fn written(&self, text: &str) -> Vec<u8> {
        let mut document = field(1, self.file.as_bytes());
        for name in &self.names {
            document.extend(field(2, &name.written(text, self.columns)));
        }
        document
    }
}

/// What an indexer writes of the program.
pub(crate) fn scip() -> Vec<u8> {
    let of = [
        Known::of(LIB, CODE, NAMES).written(CODE),
        Known::of(TESTS, TEST_CODE, TEST_NAMES).written(TEST_CODE),
    ];
    let of = of.iter().flat_map(|document| field(2, document));
    field(1, b"").into_iter().chain(of).collect()
}

/// The program in a repository, with the index of its first commit.
pub(crate) struct Post {
    folder: TempDir,
    /// The file that a change of it changes.
    file: &'static str,
    /// What an indexer knows of the files as they are now.
    known: RefCell<Vec<Known>>,
    pub(crate) base: Sha,
    pub(crate) index: Index,
}

impl Post {
    pub(crate) fn new() -> Post {
        Post::of(
            &[(LIB, CODE), (TESTS, TEST_CODE), ("callers.toml", RULES)],
            vec![
                Known::of(LIB, CODE, NAMES),
                Known::of(TESTS, TEST_CODE, TEST_NAMES),
            ],
        )
    }

    /// Another program, of `files`, of which an indexer knows `known`. A change of it changes the first of these.
    fn of(files: &[(&'static str, &str)], known: Vec<Known>) -> Post {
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
        let known = RefCell::new(known);
        let index = known
            .borrow()
            .index(folder.path(), &base)
            .expect("an index");
        Post {
            folder,
            file: files[0].0,
            known,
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
        Post::of(
            &[(file, code), (TESTS, test)],
            vec![Known::of(file, code, names), Known::of(TESTS, test, &[])],
        )
    }

    /// The program of the text `code`, of which the index tells the line of each name and no column.
    pub(crate) fn by_lines(code: &str, names: &[Name]) -> Post {
        let known = Known {
            columns: false,
            ..Known::of(LIB, code, names)
        };
        Post::of(&[(LIB, code), (TESTS, "")], vec![known])
    }

    /// A page of the `scripts`, each a file with its text and the names in it, beside a browser's test of the text `test`
    /// and `more` files. A change of it changes the first.
    pub(crate) fn page(
        scripts: &[(&'static str, &str, &[Name])],
        test: &str,
        more: &[(&'static str, &str)],
    ) -> Post {
        const SPEC: &str = "e2e/page.spec.ts";
        let texts = scripts.iter().map(|(file, text, _)| (*file, *text));
        let files: Vec<_> = texts
            .chain([(SPEC, test)])
            .chain(more.iter().copied())
            .collect();
        let known = scripts
            .iter()
            .map(|(file, text, names)| Known::of(file, text, names));
        let known = known.chain([Known::of(SPEC, test, &[])]).collect();
        Post::of(&files, known)
    }

    /// A commit that no longer tells the entry points.
    pub(crate) fn without_rules(&self) -> Sha {
        std::fs::remove_file(self.folder.path().join("callers.toml")).expect("removed");
        self.commit()
    }

    /// The index of a commit whose `callers.toml` is `rules`.
    pub(crate) fn with_rules(&self, rules: &str) -> Result<Index, BuildError> {
        write(self.folder.path(), "callers.toml", rules);
        let commit = self.commit();
        self.known.borrow().index(self.folder.path(), &commit)
    }

    /// What the index of `commit` is, if the indexer wrote `scip` of it.
    pub(crate) fn indexed(&self, commit: &Sha, scip: &[u8]) -> Result<Index, BuildError> {
        Index::of(self.folder.path(), commit.clone(), scip, &System::default())
    }

    /// The index of `commit`, the last one.
    pub(crate) fn index_now(&self, commit: &Sha) -> Index {
        self.known
            .borrow()
            .index(self.folder.path(), commit)
            .expect("an index")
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

    /// The same, where an indexer finds `names`.
    pub(crate) fn add(&self, file: &str, text: &str, names: &[Name]) {
        self.write(file, text);
        self.known.borrow_mut().push(Known::of(file, text, names));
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
        self.change_with(changes, &[])
    }

    /// The same, where `names` stand in the new text beside those whose lines stay.
    pub(crate) fn change_with(&self, changes: &[(&str, &str)], names: &[Name]) -> Sha {
        let mut text = self.text();
        let mut all = self.known.borrow_mut();
        let known = all.iter_mut().find(|known| known.file == self.file);
        let known = &mut known.expect("an indexer reads it").names;
        for (old, new) in changes {
            assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
            let begin = text.find(old).expect("it stands there");
            *known = known
                .iter()
                .filter_map(|name| name.clone().after(begin, old, new))
                .collect();
            text = text.replace(old, new);
        }
        known.extend(names.iter().map(|name| Placed::of(&text, name)));
        drop(all);
        self.write(self.file, &text);
        self.commit()
    }

    /// What the change from `base` to `head`, the last commit, reaches.
    pub(crate) fn reaches(&self, base: &Sha, head: Sha) -> Reaches {
        let before = (*base == self.base).then_some(&self.index);
        self.index_now(&head)
            .reaches(&self.asked(base, &head), before, &System::default())
            .expect("git answers")
    }

    /// Every way to what the change to `head`, the last commit, changes.
    pub(crate) fn traces(&self, head: &Sha) -> Traces {
        self.index_now(head)
            .traces(
                &self.asked(&self.base, head),
                Some(&self.index),
                &System::default(),
            )
            .expect("git answers")
    }

    /// The names that a change of `changes` changes.
    pub(crate) fn changed(&self, changes: &[(&str, &str)]) -> Vec<Changed> {
        self.changed_with(changes, &[])
    }

    /// The same, where `names` stand in the new text beside those whose lines stay.
    pub(crate) fn changed_with(
        &self,
        changes: &[(&str, &str)],
        names: &[Name],
    ) -> Vec<Changed> {
        let head = self.change_with(changes, names);
        self.reaches(&self.base, head).changed
    }
}

/// What an indexer knows of a repository.
trait Indexer {
    /// The index that comes of it at `commit`, whose files stand in `folder`.
    fn index(&self, folder: &Path, commit: &Sha) -> Result<Index, BuildError>;
}

impl Indexer for Vec<Known> {
    fn index(&self, folder: &Path, commit: &Sha) -> Result<Index, BuildError> {
        let mut scip = field(1, b"");
        for known in self {
            let text = std::fs::read_to_string(folder.join(&known.file)).expect("a file");
            scip.extend(field(2, &known.written(&text)));
        }
        Index::of(folder, commit.clone(), &scip, &System::default())
    }
}

pub(crate) fn write(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    std::fs::write(path, text).expect("written");
}
