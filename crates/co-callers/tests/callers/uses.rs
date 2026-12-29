//! Where a name is used that a change takes away or alters, in a small program and in a repository beside it.

use std::path::Path;

use co_callers::{
    Beside,
    Found,
    Index,
    Place,
    Read,
    TooManyNames,
    Use,
    Used,
    Uses,
};
use co_core::{
    Globs,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

use crate::{
    code::write,
    compiled::Program,
};

const PACKAGES: &str = "[workspace]\nmembers = [\"crates/shop\"]\nexclude = [\"clap\", \"derives\", \"serde\"]\nresolver \
                        = \"3\"\n";
const PACKAGE: &str = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nclap = { path = \
                       \"../../clap\" }\nderives = { path = \"../../derives\" }\nserde = { path = \"../../serde\" }\n";
/// The files of the program that a test may write, each a module.
const LIBRARY: &str = "#[macro_use]
extern crate derives;

macro_rules! listed {
    ($(pub enum $name:ident { $($body:tt)* })*) => {
        $(#[derive(Subcommand)] pub enum $name { $($body)* })*
    };
}

pub struct Size;

mod args;
mod day;
mod more;
mod night;
mod rows;
mod shelf;
mod start;
";
const MODULES: [&str; 6] = ["day", "more", "night", "rows", "shelf", "start"];
const CLAP: &str = "pub use derives::{Args, Parser, Subcommand, ValueEnum};
pub trait Args {}
pub trait Parser {}
pub trait Subcommand {}
pub trait ValueEnum {}
";
const DERIVES: &str = "use proc_macro::{TokenStream, TokenTree};

fn derived(of: &str, item: TokenStream) -> TokenStream {
    let mut words = item.into_iter().filter_map(|word| match word {
        TokenTree::Ident(word) => Some(word.to_string()),
        _ => None,
    });
    words.find(|word| word == \"struct\" || word == \"enum\");
    let name = words.next().unwrap();
    format!(\"#[automatically_derived] impl ::{of} for {name} {{}}\").parse().unwrap()
}

#[proc_macro_derive(Args, attributes(arg, command))]
pub fn args(item: TokenStream) -> TokenStream {
    derived(\"clap::Args\", item)
}

#[proc_macro_derive(Parser, attributes(arg, command))]
pub fn parser(item: TokenStream) -> TokenStream {
    derived(\"clap::Parser\", item)
}

#[proc_macro_derive(Subcommand, attributes(arg, command))]
pub fn subcommand(item: TokenStream) -> TokenStream {
    derived(\"clap::Subcommand\", item)
}

#[proc_macro_derive(ValueEnum, attributes(value))]
pub fn value_enum(item: TokenStream) -> TokenStream {
    derived(\"clap::ValueEnum\", item)
}

#[proc_macro_derive(Deserialize, attributes(serde))]
pub fn deserialize(item: TokenStream) -> TokenStream {
    derived(\"serde::Deserialize\", item)
}
";

const ARGS: &str = "crates/shop/src/args.rs";
const CODE: &str = r#"
#[derive(clap::Parser)]
#[command(name = "shop")]
pub struct Cli {
    #[command(subcommand)]
    area: Area,
}

#[derive(Subcommand)]
pub enum Area {
    #[command(subcommand)]
    Order(OrderArgs),
    CloseDay,
}

#[derive(Subcommand)]
pub enum OrderArgs {
    Send(SendArgs),
    Drop {
        #[arg(long)]
        now: bool,
    },
}

/// `shop order send`
#[derive(Args)]
pub struct SendArgs {
    /// The parcel.
    #[arg(long)]
    parcel_size: u32,
    #[arg(long, value_name = "WHEN")]
    now: Option<String>,
    #[command(flatten)]
    label: Label,
}

#[derive(Args)]
pub struct Label {
    #[arg(long = "ink")]
    colour: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Shelf {
    top_row: u32,
    #[serde(rename = "row_below")]
    second: u32,
    depth: u32,
}
"#;
const SCRIPT: &str = "shop order send --parcel-size 3 --now noon \\\n  --ink red\nshop order drop --now\nshop \
                      close-day\njq .top-row shelf.json\njq .row_below shelf.json\njq .depth shelf.json\n";

/// The program, and a repository beside it.
struct Shop {
    own: Program,
    beside: TempDir,
    base: Sha,
}

impl Shop {
    fn new() -> Shop {
        let beside = tempfile::tempdir().expect("a folder");
        beside.path().init("main");
        let library = |name: &str, more: &str| {
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}"
            )
        };
        let own = Program::of(&[
            ("Cargo.toml", PACKAGES),
            ("crates/shop/Cargo.toml", PACKAGE),
            ("crates/shop/src/lib.rs", LIBRARY),
            (ARGS, CODE),
            (
                "clap/Cargo.toml",
                &library(
                    "clap",
                    "[dependencies]\nderives = { path = \"../derives\" }\n",
                ),
            ),
            ("clap/src/lib.rs", CLAP),
            ("serde/Cargo.toml", &library("serde", "")),
            ("serde/src/lib.rs", "pub trait Deserialize {}\n"),
            (
                "derives/Cargo.toml",
                &library("derives", "[lib]\nproc-macro = true\n"),
            ),
            ("derives/src/lib.rs", DERIVES),
        ])
        .expect("the program");
        for module in MODULES {
            write(own.path(), &format!("crates/shop/src/{module}.rs"), "");
        }
        for folder in [own.path(), beside.path()] {
            write(folder, "run.sh", SCRIPT);
            write(
                folder,
                "shelf.toml",
                "top-row = 1\nrow_below = 2\nclose = \"shop close-day\"\n",
            );
            write(folder, "past/1.md", SCRIPT);
        }
        beside.path().commit_all("the scripts");
        let base = commit(own.path());
        Shop { own, beside, base }
    }

    /// What is used of the names that a change takes away or alters which puts each `new` in the place of its `old`.
    fn used(&self, changes: &[(&str, &str)]) -> Vec<Used> {
        let mut text = CODE.to_owned();
        for (old, new) in changes {
            assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
            text = text.replace(old, new);
        }
        write(self.own.path(), ARGS, &text);
        self.found(&commit(self.own.path()))
    }

    fn found(&self, head: &Sha) -> Vec<Used> {
        let found = self.all(head);
        assert_eq!(found.too_many, None);
        found.used
    }

    fn all(&self, head: &Sha) -> Found {
        let beside = Beside {
            repo: "ada/scripts".parse().expect("a repository"),
            git_dir: self.beside.path().join(".git"),
            commit: "main".to_owned(),
        };
        let uses = Uses {
            clone: self.own.path(),
            base: &self.base,
            head,
            beside: &[beside],
            past: &Globs::new(vec!["past/**".to_owned()]).expect("a pattern"),
            why_none: None,
        };
        let [before, after] = [&self.base, head].map(|commit| self.index(commit));
        let read = Read::Compiled {
            before: &before,
            after: &after,
        };
        uses.found(read, &System::default()).expect("git answers")
    }

    fn index(&self, commit: &Sha) -> Index {
        self.own.index_of(commit).expect("it compiles")
    }

    /// The same with the file `more.rs`, whose text the change puts from `old` to `new`, where `run.sh` holds `script`.
    fn told_of_more(old: &str, new: &str, script: &str) -> Vec<String> {
        Shop::new().told_of("crates/shop/src/more.rs", [old, new], script)
    }

    /// The same with any `file`.
    fn told_of(self, file: &str, [old, new]: [&str; 2], script: &str) -> Vec<String> {
        write(self.own.path(), "run.sh", script);
        write(self.own.path(), file, old);
        let base = commit(self.own.path());
        let shop = Shop { base, ..self };
        write(shop.own.path(), file, new);
        shop.found(&commit(shop.own.path()))
            .iter()
            .map(Shop::line)
            .collect()
    }

    /// `used` in one line: whether it is gone, and where it is used.
    fn line(used: &Used) -> String {
        let uses = used.uses.iter().map(|one| match &one.repo {
            Some(repo) => format!("{repo} {}", one.at),
            None => one.at.to_string(),
        });
        let is = if used.gone { "gone" } else { "altered" };
        format!(
            "{} {is}: {}",
            used.name,
            uses.collect::<Vec<_>>().join(", ")
        )
    }

    /// The same, a line each.
    fn told(&self, changes: &[(&str, &str)]) -> Vec<String> {
        self.used(changes).iter().map(Shop::line).collect()
    }
}

fn commit(folder: &Path) -> Sha {
    folder.commit_all("a change").parse().expect("a commit")
}

/// `name` as it is told once line `line` of both scripts uses it.
fn both(name: &str, line: u32) -> String {
    format!("{name}: run.sh:{line}, ada/scripts run.sh:{line}")
}

/// The same of a name that line `set` of both settings files uses too.
fn both_set(name: &str, line: u32, set: u32) -> String {
    let uses = |repo: &str| format!("{repo}run.sh:{line}, {repo}shelf.toml:{set}");
    format!("{name}: {}, {}", uses(""), uses("ada/scripts "))
}

/// Breaks: look in this repository alone; take the text of a list of past changes for a use; or pass over the settings,
/// where a field stands.
#[test]
fn a_name_taken_away_tells_who_uses_it_in_both_repositories() {
    let shop = Shop::new();
    let used = shop.used(&[("parcel_size", "weight")]);
    assert_eq!(Shop::line(&used[0]), both("--parcel-size gone", 1));
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].at.to_string(), format!("{ARGS}:30"));
    assert_eq!(
        used[0].uses[0].text,
        "shop order send --parcel-size 3 --now noon \\"
    );
    assert_eq!(
        shop.told(&[("top_row", "first_row")]),
        [both_set("top-row gone", 5, 1)]
    );
}

/// Breaks: leave the mark off a repository that strangers do not read; or put it on one that they do, or on the change's
/// own.
#[test]
fn a_place_in_a_repository_not_listed_as_public_says_so() {
    let place = |repo: Option<&str>| Use {
        repo: repo.map(|repo| repo.parse().expect("a repository")),
        at: Place {
            file: "run.sh".to_owned(),
            line: 3,
        },
        text: String::new(),
    };
    let told = [None, Some("ada/co-page"), Some("ada/scripts")]
        .map(|repo| place(repo).to_string());
    let marked = "ada/scripts run.sh:3 (not listed as public: tell the name alone)";
    assert_eq!(told, ["run.sh:3", "ada/co-page run.sh:3", marked]);
}

/// Breaks: go by the name in the code; or pass over an option that several commands take in.
#[test]
fn a_name_goes_by_what_is_written_outside() {
    let shop = Shop::new();
    assert_eq!(
        shop.told(&[("\"row_below\"", "\"low\"")]),
        [both_set("row_below gone", 6, 2)]
    );
    assert_eq!(
        shop.told(&[("\"ink\"", "\"paint\"")]),
        [both("--ink gone", 2)]
    );
    assert_eq!(
        shop.told(&[("second: u32", "third: u32"), ("colour", "color")]),
        [""; 0]
    );
}

/// Breaks: tell an option of another command; look for a command by its last word alone; or pass over one in the settings.
#[test]
fn an_option_that_two_commands_have_and_a_command_go_by_the_command_s_words() {
    let shop = Shop::new();
    let of_drop = ("        now: bool", "        soon: bool");
    assert_eq!(shop.told(&[of_drop]), [both("--now gone", 3)]);
    assert_eq!(
        shop.told(&[("    CloseDay,\n", "")]),
        [both_set("close-day gone", 4, 3)]
    );
    assert_eq!(
        shop.told(&[("    Drop {", "    Leave {")]),
        [both("drop gone", 3), both("--now gone", 3)]
    );
}

/// Breaks: pass over a name that is read another way; or tell of a text for the reader.
#[test]
fn what_is_read_another_way_is_told_and_a_text_is_not() {
    let shop = Shop::new();
    let altered = shop.told(&[("parcel_size: u32", "parcel_size: crate::Size")]);
    assert_eq!(altered, [both("--parcel-size altered", 1)]);
    let texts = [("The parcel.", "How large."), ("\"WHEN\"", "\"HOUR\"")];
    assert_eq!(shop.told(&texts), [""; 0]);
}

/// Breaks: take a command or an option for gone whose type has another name; or miss an option that one of two commands
/// lost.
#[test]
fn a_command_whose_type_has_another_name_is_the_same_one() {
    let shop = Shop::new();
    let text = CODE
        .replace("OrderArgs", "Orders")
        .replace("SendArgs", "Send");
    write(shop.own.path(), ARGS, &text);
    assert_eq!(shop.found(&commit(shop.own.path())), []);
    let without = text.replace(
        "    #[arg(long, value_name = \"WHEN\")]\n    now: Option<String>,\n",
        "",
    );
    assert_ne!(text, without);
    write(shop.own.path(), ARGS, &without);
    let used = shop.found(&commit(shop.own.path()));
    assert_eq!(
        used.iter().map(Shop::line).collect::<Vec<_>>(),
        [both("--now gone", 1)]
    );
}

/// Breaks: take the commands for gone that a macro lists, whose derive stands in the macro; or miss one that goes there.
#[test]
fn a_macro_may_list_the_commands() {
    let shop = Shop::new();
    let at = CODE
        .find("#[derive(Subcommand)]\npub enum Area")
        .expect("the commands");
    let end = CODE.find("/// `shop order send`").expect("the arguments");
    let lists = CODE[at..end].replace("#[derive(Subcommand)]\n", "");
    let text = format!("{}listed! {{\n{lists}}}\n{}", &CODE[..at], &CODE[end..]);
    write(shop.own.path(), ARGS, &text);
    let base = commit(shop.own.path());
    assert_eq!(shop.found(&base), []);
    let shop = Shop { base, ..shop };
    write(shop.own.path(), ARGS, &text.replace("    CloseDay,\n", ""));
    let used = shop.found(&commit(shop.own.path()));
    assert_eq!(
        used.iter().map(Shop::line).collect::<Vec<_>>(),
        [both_set("close-day gone", 4, 3)]
    );
}

/// Break: take the types of one name in two files for one.
#[test]
fn an_option_goes_from_one_of_two_types_that_have_one_name() {
    let shop = Shop::new();
    let of = |name: &str, option: &str| {
        let cli = format!(
            "#[derive(Parser)]\n#[command(name = \"{name}\")]\npub struct Cli {{\n    #[command(flatten)]\n"
        );
        format!(
            "{cli}    list: ListArgs,\n}}\n#[derive(Args)]\npub struct ListArgs {{\n    #[arg(long)]\n    {option}: bool,\n}}\n"
        )
    };
    let [day, night] = ["day", "night"].map(|name| format!("crates/shop/src/{name}.rs"));
    write(shop.own.path(), &day, &of("day", "all_rows"));
    write(shop.own.path(), &night, &of("night", "all_rows"));
    write(
        shop.own.path(),
        "run.sh",
        "day --all-rows\nnight --all-rows\n",
    );
    let base = commit(shop.own.path());
    write(shop.own.path(), &day, &of("day", "whole"));
    let shop = Shop { base, ..shop };
    let used = shop.found(&commit(shop.own.path()));
    assert_eq!(
        used.iter().map(Shop::line).collect::<Vec<_>>(),
        ["--all-rows gone: run.sh:1"]
    );
}

/// Breaks: tell a name that everybody has; one of a type that moved to another file; or a use that the change mends.
#[test]
fn a_plain_name_a_moved_type_and_a_mended_use_tell_nothing() {
    let shop = Shop::new();
    assert_eq!(shop.told(&[("depth", "deep")]), [""; 0]);
    let at = CODE.find("#[derive(Deserialize)]").expect("the shelf");
    write(shop.own.path(), ARGS, &CODE[..at]);
    write(shop.own.path(), "crates/shop/src/shelf.rs", &CODE[at..]);
    assert_eq!(shop.found(&commit(shop.own.path())), []);
    write(
        shop.own.path(),
        "run.sh",
        &SCRIPT.replace("--parcel-size", "--weight"),
    );
    assert_eq!(
        shop.told(&[("parcel_size", "weight")]),
        ["--parcel-size gone: ada/scripts run.sh:1"]
    );
}

/// Breaks: read the names of an enum's variants alone; write its fields as the variants; or read the first alias alone.
#[test]
fn the_fields_of_a_variant_and_each_alias_are_names_too() {
    let rule = "#[derive(Deserialize)]\n#[serde(tag = \"kind\", rename_all = \"kebab-case\")]\nenum Rule {\n    Near { \
                max_steps: u32 },\n}\n";
    let gone = |old: &str, from: &str, to: &str, script: &str| {
        assert!(old.contains(from));
        Shop::told_of_more(old, &old.replace(from, to), script)
    };
    let most = gone(rule, "max_steps", "most", "jq .max_steps x\n");
    assert_eq!(most, ["max_steps gone: run.sh:1"]);
    let of_all = rule.replace("rename_all =", "rename_all_fields =");
    let most = gone(&of_all, "max_steps", "most", "jq .max-steps x\n");
    assert_eq!(most, ["max-steps gone: run.sh:1"]);
    let camel = of_all.replace("kebab-case", "camelCase");
    let most = gone(&camel, "max_steps", "most", "jq .maxSteps x\n");
    assert_eq!(most, ["maxSteps gone: run.sh:1"]);

    let field = "#[derive(Deserialize)]\nstruct Rule {\n    #[serde(alias = \"old_one\", alias = \"old_two\")]\n    \
                 new_one: u32,\n}\n";
    let two = gone(field, ", alias = \"old_two\"", "", "jq .old_two x\n");
    assert_eq!(two, ["old_two gone: run.sh:1"]);
    let command = "#[derive(Parser)]\n#[command(name = \"till\")]\nenum Till {\n    #[command(aliases = [\"log\", \
                   \"search\"])]\n    List,\n}\n";
    let search = gone(command, ", \"search\"", "", "till search\n");
    assert_eq!(search, ["search gone: run.sh:1"]);
}

/// Break: take the fields for gone of a type that only has another name.
#[test]
fn a_type_with_another_name_keeps_its_fields() {
    let old = "#[derive(Deserialize)]\nstruct Rule {\n    new_one: u32,\n    old_one: u32,\n}\n";
    let script = "jq .new_one x\njq .old_one x\n";
    assert_eq!(
        Shop::told_of_more(old, &old.replace("Rule", "Law"), script),
        [""; 0]
    );
    let without = old
        .replace("Rule", "Law")
        .replace("    old_one: u32,\n", "");
    assert_eq!(
        Shop::told_of_more(old, &without, script),
        ["old_one gone: run.sh:2"]
    );
}

/// Break: count the word of a variant whose commands stand in its place, for them or by itself.
#[test]
fn a_list_of_commands_may_stand_in_place_of_one() {
    let old = "#[derive(Parser)]\n#[command(name = \"till\")]\nenum Till {\n    #[command(flatten)]\n    Night(Night),\n}\n\
               #[derive(Subcommand)]\nenum Night {\n    ShutDown {\n        #[arg(long)]\n        dry_run: bool,\n    },\n}\n";
    let script = "till shut-down --dry-run\ntill night\n";
    assert_eq!(
        Shop::told_of_more(old, &old.replace("dry_run", "trial"), script),
        ["--dry-run gone: run.sh:1"]
    );
    assert_eq!(
        Shop::told_of_more(old, &old.replace("Night(", "Late("), script),
        [""; 0]
    );
}

/// Break: take the type of another file, which the change leaves alone, for the one that it takes away.
#[test]
fn a_type_that_goes_is_not_the_one_of_its_name_elsewhere() {
    let shop = Shop::new();
    let at = CODE.find("#[derive(Deserialize)]").expect("the shelf");
    write(shop.own.path(), "crates/shop/src/rows.rs", &CODE[at..]);
    let base = commit(shop.own.path());
    let shop = Shop { base, ..shop };
    write(shop.own.path(), ARGS, &CODE[..at]);
    let used = shop.found(&commit(shop.own.path()));
    assert_eq!(
        used.iter().map(Shop::line).collect::<Vec<_>>(),
        [
            both_set("row_below gone", 6, 2),
            both_set("top-row gone", 5, 1)
        ]
    );
}

/// Breaks: tell a name that a module of tests alone declares; or pass over every module.
#[test]
fn a_module_of_tests_declares_no_name() {
    let old = "mod rows {\n    #[derive(Deserialize)]\n    struct Row {\n        old_one: u32,\n    }\n}\n";
    let script = "jq .old_one row.json\n";
    let told =
        |old: &str| Shop::told_of_more(old, &old.replace("old_one", "new_one"), script);
    assert_eq!(told(old), ["old_one gone: run.sh:1"]);
    assert_eq!(told(&format!("#[cfg(test)]\n{old}")), [""; 0]);
}

/// Breaks: take a type of another module for the one of the same name in this file; or follow it round without an end.
#[test]
fn a_command_may_hold_a_type_of_its_own_name() {
    let shop = Shop::new();
    let commands = "use crate::start;\n#[derive(Parser)]\n#[command(name = \"till\")]\nstruct Cli {\n    #[command(subcommand)]\n    command: \
                    Command,\n}\n#[derive(Subcommand)]\nenum Command {\n    Start(start::Command),\n    \
                    Again(Box<Command>),\n}\n";
    let start = "#[derive(Args)]\npub struct Command {\n    #[arg(long)]\n    dry_run: bool,\n}\n";
    write(shop.own.path(), "crates/shop/src/more.rs", commands);
    write(shop.own.path(), "crates/shop/src/start.rs", start);
    write(shop.own.path(), "run.sh", "till start --dry-run\n");
    let base = commit(shop.own.path());
    let shop = Shop { base, ..shop };
    write(
        shop.own.path(),
        "crates/shop/src/start.rs",
        &start.replace("dry_run", "trial"),
    );
    let used = shop.found(&commit(shop.own.path()));
    assert_eq!(
        used.iter().map(Shop::line).collect::<Vec<_>>(),
        ["--dry-run gone: run.sh:1"]
    );
}

/// The program `till` with `deep` types of `wide` commands, each of which holds the next type; the innermost has `count`
/// commands that begin with `last`.
fn nested(deep: usize, wide: usize, last: &str, count: usize) -> String {
    let mut code = "#[derive(Parser)]\n#[command(name = \"till\")]\nstruct Cli {\n    #[command(subcommand)]\n    \
                    command: List0,\n}\n"
        .to_owned();
    for at in 0..=deep {
        let commands: String = if at < deep {
            (0..wide)
                .map(|one| format!("    Go{one}(List{}),\n", at + 1))
                .collect()
        } else {
            (0..count)
                .map(|one| format!("    {last}{one},\n"))
                .collect()
        };
        code += &format!("#[derive(Subcommand)]\nenum List{at} {{\n{commands}}}\n");
    }
    code
}

/// Breaks, each in turn: follow every way down, however many there are; go down without an end; write every way of every
/// name that goes; or tell no field where the commands are too many.
#[test]
fn commands_that_are_too_many_are_told_as_not_looked_for() {
    let field = |name: &str| {
        format!("#[derive(Deserialize)]\nstruct Shelf {{\n    {name}: u32,\n}}\n")
    };
    // A quarter of a million ways, one deep way, and more text than one git takes.
    for (deep, wide, count) in [(5, 12, 1), (100, 1, 1), (1, 200, 200)] {
        let shop = Shop::new();
        let code =
            |last: &str, name: &str| nested(deep, wide, last, count) + &field(name);
        let file = "crates/shop/src/more.rs";
        write(shop.own.path(), file, &code("Old", "row_below"));
        let base = commit(shop.own.path());
        let shop = Shop { base, ..shop };
        write(shop.own.path(), file, &code("New", "row_above"));
        let found = shop.all(&commit(shop.own.path()));
        assert_eq!(
            found.too_many,
            Some(TooManyNames::Commands),
            "{deep} types of {wide} commands"
        );
        let told: Vec<_> = found.used.iter().map(Shop::line).collect();
        assert_eq!(told, [both_set("row_below gone", 6, 2)]);
    }
}

/// Break: look for every way of every option, however many there are, where the type of the options has another name.
#[test]
fn options_of_too_many_commands_are_told_as_not_looked_for() {
    let count = 800;
    let commands: String = (0..count)
        .map(|one| format!("    Go{one}(Options),\n"))
        .collect();
    let options: String = (0..count)
        .map(|one| format!("    #[arg(long)]\n    ink_{one}: bool,\n"))
        .collect();
    let code = format!(
        "#[derive(Parser)]\n#[command(name = \"till\")]\nenum Cli {{\n{commands}}}\n#[derive(Args)]\nstruct Options \
         {{\n{options}}}\n"
    );
    let shop = Shop::new();
    let file = "crates/shop/src/more.rs";
    write(shop.own.path(), file, &code);
    let base = commit(shop.own.path());
    let shop = Shop { base, ..shop };
    write(shop.own.path(), file, &code.replace("Options", "Choices"));
    let found = shop.all(&commit(shop.own.path()));
    assert_eq!(found.too_many, Some(TooManyNames::Commands));
    assert_eq!(found.used, []);
}

/// Breaks, each in turn: hand git the fields however many they are; compare every line with every one; keep every line
/// that uses one; or hold all lines however long they are.
#[test]
fn fields_that_are_too_many_are_told_as_not_looked_for() {
    let named = |count: usize| (0..count).map(|one| format!("row_{one}"));
    let every = named(150).collect::<Vec<_>>().join(" ") + "\n";
    let long = format!("row_0 {}\n", " ".repeat(300_000));
    let many = every.repeat(150);
    let longest = format!("row_0 {}\n", " ".repeat(64 << 20));
    for (count, script) in [
        (8_000, SCRIPT),
        (5_000, long.as_str()),
        (150, many.as_str()),
        (1, longest.as_str()),
    ] {
        let shop = Shop::new();
        let fields: String = named(count)
            .map(|name| format!("    {name}: u32,\n"))
            .collect();
        let code = |fields: &str| {
            format!("#[derive(Deserialize)]\nstruct Rows {{\n{fields}}}\n")
        };
        let file = "crates/shop/src/rows.rs";
        write(shop.own.path(), file, &code(&fields));
        write(shop.own.path(), "run.sh", script);
        let base = commit(shop.own.path());
        let shop = Shop { base, ..shop };
        write(shop.own.path(), file, &code(""));
        let found = shop.all(&commit(shop.own.path()));
        assert_eq!(found.too_many, Some(TooManyNames::All), "{count} fields");
        assert_eq!(found.used, []);
    }
}

/// Breaks: read the aliases of an option's values from serde's attribute; or write each value with hyphens, whatever the
/// type says.
#[test]
fn a_value_of_an_option_goes_by_clap_s_words() {
    let old = "#[derive(ValueEnum)]\n#[value(rename_all = \"snake_case\")]\nenum Way {\n    #[value(alias = \"by_road\")]\n    \
               ByCar,\n    ByTrain,\n}\n";
    let new = old
        .replace("    #[value(alias = \"by_road\")]\n", "")
        .replace("ByTrain", "ByRail");
    let script = "till --way by_road\ntill --way by_train\ntill --way by_car\n";
    assert_eq!(
        Shop::told_of_more(old, &new, script),
        ["by_road gone: run.sh:1", "by_train gone: run.sh:2"]
    );
}

/// Breaks: write each command, or each option, with hyphens, whatever their type says.
#[test]
fn commands_and_options_are_written_as_their_type_says() {
    let old = "#[derive(Parser)]\n#[command(name = \"till\", rename_all = \"snake_case\")]\nstruct Cli {\n    #[arg(long)]\n    \
               dry_run: bool,\n    #[command(subcommand)]\n    area: Area,\n}\n#[derive(Subcommand)]\n#[command(rename_all = \
               \"snake_case\")]\nenum Area {\n    LookUp,\n    StockTake {\n        #[arg(long)]\n        by_hand: bool,\n    \
               },\n}\n";
    let new = old
        .replace("dry_run", "trial")
        .replace("LookUp", "Find")
        .replace("by_hand", "by_eye");
    let script = "till --dry_run\ntill stock_take --by_hand\ntill look_up\n";
    assert_eq!(
        Shop::told_of_more(old, &new, script),
        [
            "look_up gone: run.sh:3",
            "--by_hand gone: run.sh:2",
            "--dry_run gone: run.sh:1"
        ]
    );
}

/// Breaks: name a program whose code says no name by the folder of its package; or by its package, where the manifest names one
/// for this file, where it names one alone, or where the file stands among the programs that cargo finds by itself.
#[test]
fn a_program_that_says_no_name_goes_by_its_manifest() {
    let code = "#[derive(Parser)]\nstruct Cli {\n    #[command(subcommand)]\n    area: \
                Area,\n}\n#[derive(Subcommand)]\nenum Area {\n    LookUp,\n}\n";
    let main = format!("#[macro_use]\nextern crate derives;\n\nfn main() {{}}\n\n{code}");
    let library = "crates/shop/src/more.rs";
    let one = "[[bin]]\nname = \"sell\"\npath = \"programs/sell.rs\"\n";
    let two = format!("{one}[[bin]]\nname = \"count\"\npath = \"programs/count.rs\"\n");
    for (package, told, file, program) in [
        ("shop", "", library, "shop"),
        ("store", "", library, "store"),
        ("store", one, library, "sell"),
        ("store", &two, library, "store"),
        ("store", &two, "crates/shop/programs/count.rs", "count"),
        ("store", one, "crates/shop/src/bin/wash.rs", "wash"),
    ] {
        let shop = Shop::new();
        let root = shop.own.path();
        for name in ["sell", "count"] {
            write(
                root,
                &format!("crates/shop/programs/{name}.rs"),
                "fn main() {}\n",
            );
        }
        let manifest = PACKAGE.replacen("\"shop\"", &format!("{package:?}"), 1);
        write(root, "crates/shop/Cargo.toml", &format!("{manifest}{told}"));
        shop.own.lock_in("").expect("a lock");
        let old = if file == library { code } else { &main };
        let new = old.replace("LookUp", "Find");
        let names = ["shop", "store", "sell", "count", "wash"];
        let script = names.map(|name| format!("{name} look-up\n")).concat();
        let line = names.iter().position(|name| *name == program);
        assert_eq!(
            shop.told_of(file, [old, &new], &script),
            [format!(
                "look-up gone: run.sh:{}",
                line.expect("a name") + 1
            )],
            "{package} {told} {file}"
        );
    }
}

/// Breaks, each in turn: know a command by its first word alone; look for the command on the option's own line alone; or
/// take the command of the line above where that one ends there.
#[test]
fn an_option_is_found_by_each_word_of_its_command_and_on_a_line_that_goes_on() {
    let old = "#[derive(Parser)]\n#[command(name = \"till\")]\nenum Cli {\n    #[command(alias = \"log\")]\n    List {\n        \
               #[arg(long)]\n        dry_run: bool,\n    },\n    Drop {\n        #[arg(long)]\n        dry_run: bool,\n    },\n}\n";
    let new = old.replacen("dry_run", "trial", 1);
    let script = "till list --dry-run\ntill log --dry-run\ntill drop --dry-run\ntill list \\\n  --all \\\n  --dry-run\ntill \
                  drop \\\n  --dry-run\ntill list\nsell --dry-run\n";
    assert_eq!(
        Shop::told_of_more(old, &new, script),
        ["--dry-run gone: run.sh:1, run.sh:2, run.sh:6"]
    );
}

/// Breaks: end a word elsewhere than clap does, by a digit or by capitals in a row; or write one of its cases as another.
#[test]
fn a_command_is_written_in_each_case_of_clap() {
    let cases = [
        ("kebab-case", "http-send2-go"),
        ("snake_case", "http_send2_go"),
        ("SCREAMING_SNAKE_CASE", "HTTP_SEND2_GO"),
        ("PascalCase", "HttpSend2Go"),
        ("camelCase", "httpSend2Go"),
        ("lower", "httpsend2go"),
        ("UPPER", "HTTPSEND2GO"),
        ("verbatim", "HTTPSend2Go"),
    ];
    let program = |(at, (case, _)): (usize, &(&str, &str))| {
        format!(
            "#[derive(Parser)]\n#[command(name = \"till\", rename_all = \"{case}\")]\nenum Cli{at} {{\n    \
             HTTPSend2Go,\n}}\n"
        )
    };
    let old: String = cases.iter().enumerate().map(program).collect();
    let script: String = cases
        .iter()
        .map(|(_, name)| format!("till {name}\n"))
        .collect();
    let mut told = Shop::told_of_more(&old, &old.replace("HTTPSend2Go", "Left"), &script);
    told.sort();
    let mut all: Vec<_> = (1..)
        .zip(cases)
        .map(|(line, (_, name))| format!("{name} gone: run.sh:{line}"))
        .collect();
    all.sort();
    assert_eq!(told, all);
}

/// Breaks: write a variant as clap does, which leaves capitals in a row together; write a field as a variant; or write one
/// of serde's cases as another.
#[test]
fn a_field_and_a_variant_are_written_in_each_case_of_serde() {
    let cases = [
        ("PascalCase", "HTTPSend2Go", "Send2goNow"),
        ("camelCase", "hTTPSend2Go", "send2goNow"),
        ("snake_case", "h_t_t_p_send2_go", "send_2go_now"),
        ("SCREAMING_SNAKE_CASE", "H_T_T_P_SEND2_GO", "SEND_2GO_NOW"),
        ("kebab-case", "h-t-t-p-send2-go", "send-2go-now"),
        ("SCREAMING-KEBAB-CASE", "H-T-T-P-SEND2-GO", "SEND-2GO-NOW"),
    ];
    let types = |(at, (case, ..)): (usize, &(&str, &str, &str))| {
        let head = format!("#[derive(Deserialize)]\n#[serde(rename_all = \"{case}\")]\n");
        format!(
            "{head}enum Way{at} {{\n    HTTPSend2Go,\n}}\n{head}struct Order{at} {{\n    send_2go_now: bool,\n}}\n"
        )
    };
    let old: String = cases.iter().enumerate().map(types).collect();
    let new = old
        .replace("HTTPSend2Go", "Left")
        .replace("send_2go_now", "left");
    let names = || {
        cases
            .iter()
            .flat_map(|(_, variant, field)| [variant, field])
    };
    let script: String = names().map(|name| format!("till {name}\n")).collect();
    let mut told = Shop::told_of_more(&old, &new, &script);
    told.sort();
    let mut all: Vec<_> = (1..)
        .zip(names())
        .map(|(line, name)| format!("{name} gone: run.sh:{line}"))
        .collect();
    all.sort();
    assert_eq!(told, all);
}

/// Break: read every file of the change as Rust, or leave out which files were read, and a change in another language is
/// told that nothing uses the names that it takes away.
#[test]
fn a_change_in_another_language_is_named_as_not_read() {
    let shop = Shop::new();
    write(
        shop.own.path(),
        "tools/shelf.py",
        "def top_row():\n    return 1\n",
    );
    write(
        shop.own.path(),
        "tools/tests/test_shelf.py",
        "def test_top_row():\n    pass\n",
    );
    let shop = Shop {
        base: commit(shop.own.path()),
        ..shop
    };
    write(
        shop.own.path(),
        "tools/shelf.py",
        "def first_row():\n    return 1\n",
    );
    write(
        shop.own.path(),
        "tools/tests/test_shelf.py",
        "def test_first_row():\n    pass\n",
    );
    let found = shop.all(&commit(shop.own.path()));
    assert_eq!(found.read, Vec::<String>::new());
    assert_eq!(found.unread, ["tools/shelf.py"]);
    assert_eq!(found.used, []);
    let text = CODE.replace("top_row", "top_shelf");
    write(shop.own.path(), ARGS, &text);
    let found = shop.all(&commit(shop.own.path()));
    assert_eq!(found.read, [ARGS]);
}

/// Break: go by the usual places of tests alone, and a script that the project's settings name for one is told as not read.
#[test]
fn a_script_that_the_settings_name_for_a_test_is_none_of_the_unread() {
    let shop = Shop::new();
    let own = shop.own.path();
    write(own, "callers.toml", "[tests]\nfiles = [\"checks/**\"]\n");
    write(own, "checks/shelf.py", "top = 1\n");
    write(own, "tools/shelf.py", "top = 1\n");
    let shop = Shop {
        base: commit(own),
        ..shop
    };
    let own = shop.own.path();
    write(own, "checks/shelf.py", "top = 2\n");
    write(own, "tools/shelf.py", "top = 2\n");
    let found = shop.all(&commit(own));
    assert_eq!(found.unread, ["tools/shelf.py"]);
}

/// Break: take a name for gone, or for one that nothing takes away, where its file stands and no compiler read it.
#[test]
fn a_file_of_a_commit_that_does_not_compile_is_unseen() {
    let shop = Shop::new();
    let broken = CODE.replace("parcel_size: u32", "parcel_size: Gone");
    write(shop.own.path(), ARGS, &broken);
    let broken = commit(shop.own.path());
    let found = shop.all(&broken);
    assert_eq!(found.unseen, [ARGS]);
    assert_eq!(found.used, []);
    let shop = Shop {
        base: broken,
        ..shop
    };
    let text = CODE.replace("parcel_size", "crate_size");
    write(shop.own.path(), ARGS, &text);
    let found = shop.all(&commit(shop.own.path()));
    assert_eq!(found.unseen, [ARGS]);
    assert_eq!(found.used, []);
}
