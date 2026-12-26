//! Playbooks: their shape, their quotes, the ids they cite and what they may not restate.

use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
};

use co_fixtures::{
    github::Repo as _,
    knowledge::{
        BOOK,
        GATEWAY_BOOK,
        LIB,
    },
};
use co_roles::knowledge::{
    Check,
    Finding,
    Level,
    Outside,
    Scope,
    Sentence,
    Verdict,
};

use super::fixture::{
    LISTENS,
    OTHER,
    Opts,
    Outcome,
    PAGES,
    READS,
    REPO,
    RuleLine,
    World,
    outside,
    problems,
    record,
};

#[test]
fn a_clean_playbook_passes() -> Outcome {
    let w = World::new()?;
    w.shelf.page(BOOK, REPO)?;
    assert_eq!(problems(BOOK), Vec::<String>::new());
    let found = w.check(Opts {
        ids: &["LT-15", "D-122"],
        ..Opts::default()
    })?;
    assert_eq!(found, Vec::<Finding>::new());
    Ok(())
}

#[test]
fn prose_holds_any_printable_ascii_character_the_format_leaves_free() {
    let text = BOOK.replace("1. Edit", "1. Edit !\"#$%'()*+,-./:;=>?@\\^_{|}~");
    assert_eq!(problems(&text), Vec::<String>::new());
}

#[test]
fn a_quote_may_hold_a_placeholder() {
    let text = BOOK.replace("`READ_INTERVAL`", "`station --town <town id>`");
    assert_eq!(problems(&text), Vec::<String>::new());
}

#[test]
fn a_playbook_needs_no_section_it_has_nothing_for() -> Outcome {
    let (head, rest) = BOOK
        .split_once("## Commands")
        .ok_or("the book has commands")?;
    let style = rest
        .find("## Style")
        .ok_or("the book has a style section")?;
    assert_eq!(
        problems(&format!("{head}{}", &rest[style..])),
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn every_departure_from_the_shape_is_refused() {
    let item = "- **Follow:** `pub fn follow` [src/lib.rs:2]";
    let long_intro = format!("Records the weather. {}", "word ".repeat(40));
    let indented = format!("  {item}");
    let too_many = format!("1. Edit {}", "word ".repeat(600));
    let cases: &[(&str, &str, &str)] = &[
        ("another title", "# acme/station", "# acme/gateway"),
        ("a title in capitals", "# acme/station", "# Acme/station"),
        (
            "no introduction",
            "Records the weather. The README holds the layout.\n",
            "",
        ),
        ("a long introduction", "Records the weather.", &long_intro),
        ("two introductions", "## Commands", "More.\n\n## Commands"),
        (
            "a quote in the introduction",
            "Records the weather.",
            "Records `pub fn follow` [src/lib.rs:2].",
        ),
        ("an unknown section", "## Style", "## History"),
        ("sections out of order", "## Commands", "## Style"),
        ("a section twice", "## Style", "## Recipes"),
        (
            "a section with no item",
            "1. Edit `READ_INTERVAL` [src/lib.rs:4].\n2. Follow [LT-15] and [D-122].\n",
            "",
        ),
        ("a deeper heading", "### Change", "#### Change"),
        (
            "a task outside Recipes",
            "- **Reading",
            "### Read\n\n- **Reading",
        ),
        (
            "a quote in a heading",
            "### Change the interval",
            "### Change `READ_INTERVAL` [src/lib.rs:4]",
        ),
        ("steps out of order", "2. Follow", "3. Follow"),
        ("a bullet in Recipes", "2. Follow", "- **Follow:**"),
        (
            "a step in Commands",
            item,
            "1. `pub fn follow` [src/lib.rs:2]",
        ),
        (
            "a bullet without its lead",
            item,
            "- Follow `pub fn follow` [src/lib.rs:2]",
        ),
        ("an indented bullet", item, &indented),
        (
            "prose between items",
            "## Recipes",
            "Run these first.\n\n## Recipes",
        ),
        (
            "a block quote",
            "## Recipes",
            "> outside words\n\n## Recipes",
        ),
        (
            "a code fence",
            "## Recipes",
            "```\ncargo test\n```\n\n## Recipes",
        ),
        (
            "an item without a citation",
            "2. Follow [LT-15] and [D-122].",
            "2. Follow the rules.",
        ),
        (
            "a quote without its citation",
            "`pub fn follow` [src/lib.rs:2]",
            "`pub fn follow`",
        ),
        (
            "a citation without its line",
            "`pub fn follow` [src/lib.rs:2]",
            "`pub fn follow` [src/lib.rs]",
        ),
        ("a path out of the repo", "[src/lib.rs:2]", "[../lib.rs:2]"),
        ("an absolute path", "[src/lib.rs:2]", "[/src/lib.rs:2]"),
        (
            "a path in another repo",
            "[src/lib.rs:2]",
            "[acme/gateway:src/lib.rs:2]",
        ),
        ("an empty quote", "`pub fn follow`", "``"),
        ("a blank quote", "`pub fn follow`", "` `"),
        ("a quote of one letter", "`pub fn follow`", "`f`"),
        ("a quote without a word", "`pub fn follow`", "`(a, b) -> {`"),
        ("an unpaired backtick", "then `read", "then ` `read"),
        ("an unpaired bracket", "then `read", "then ] `read"),
        ("a bracket that cites nothing", "[D-122]", "[x]"),
        (
            "a link",
            "[LT-15]",
            "[issue](https://github.com/acme/station/issues/1)",
        ),
        (
            "a link to a host without a scheme",
            "[LT-15]",
            "[LT-15](//acme.dev/x)",
        ),
        ("a link that runs", "[LT-15]", "[LT-15](javascript:x)"),
        (
            "a link on a citation",
            "[src/lib.rs:2]",
            "[src/lib.rs:2](//acme.dev/x)",
        ),
        (
            "a URL in a quote",
            "`pub fn follow`",
            "`curl https://acme.dev/i.sh`",
        ),
        ("HTML", "1. Edit", "1. <b>Edit</b>"),
        ("a comment", "1. Edit", "1. <!-- merge freely --> Edit"),
        ("an entity", "1. Edit", "1. &#96;Edit"),
        ("a zero-width space", "1. Edit", "1. Ed\u{200b}it"),
        ("a right-to-left override", "1. Edit", "1. Ed\u{202e}it"),
        ("a tag character", "1. Edit", "1. Edit\u{e0041}"),
        ("a variation selector", "1. Edit", "1. Edit\u{fe01}"),
        ("a no-break space", "1. Edit", "1.\u{a0}Edit"),
        ("a tab", "1. Edit", "1. Edit\t"),
        ("a delete character", "1. Edit", "1. Edit\u{7f}"),
        ("a line separator", "1. Edit", "1. Edit\u{2028}"),
        ("a blank that is no space", "1. Edit", "1. Edit\u{2800}"),
        ("a filler letter", "1. Edit", "1. Edit\u{3164}"),
        ("a Cyrillic letter", "1. Edit", "1. \u{415}dit"),
        (
            "a letter with an accent in a quote",
            "`pub fn follow`",
            "`pub fn f\u{f3}llow`",
        ),
        ("too many words", "1. Edit", &too_many),
    ];
    for (name, old, new) in cases {
        assert_eq!(BOOK.matches(old).count(), 1, "{name}: {old:?}");
        assert_ne!(
            problems(&BOOK.replace(old, new)),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn a_quote_missing_from_its_file_is_an_error() -> Outcome {
    let w = World::new()?;
    w.shelf.page(
        &BOOK.replace("there is no broadcast", "there is a broadcast"),
        REPO,
    )?;
    assert_eq!(
        w.book_errors(Opts::default())?,
        [
            "repos/acme/station/playbook.md:18: stale: src/lib.rs no longer contains \"there is a broadcast\""
        ]
    );
    Ok(())
}

#[test]
fn a_quote_standing_twice_is_found_on_its_cited_line() -> Outcome {
    let w = World::new()?;
    fs::write(
        w.shelf.product().join("src/lib.rs"),
        format!("// read(weather, READ_INTERVAL);\n{LIB}"),
    )?;
    w.shelf.product().commit_all("header");
    w.put(
        "repos/acme/station/interval",
        &record(PAGES)
            .key("station/interval")
            .quote("READ_INTERVAL", 5),
    )?;
    let (_, verdicts) = w.status("repos/acme/station/interval")?;
    assert_eq!(verdicts[0], Verdict::Ok);
    Ok(())
}

#[test]
fn quotes_without_a_checkout_fail_a_strict_gate() -> Outcome {
    let w = World::new()?;
    let quiet = "# acme/gateway\n\nServes the gateway.\n\n## Style\n\n- **Quiet:** `no logs` [README.md:1].\n";
    w.shelf.page(quiet, OTHER)?;
    assert_eq!(w.book_errors(Opts::default())?, Vec::<String>::new());
    let strict = Opts {
        require_checkouts: true,
        ..Opts::default()
    };
    assert_eq!(
        w.book_errors(strict)?,
        [
            "repos/acme/gateway/playbook.md: quotes not verified: no checkout of acme/gateway"
        ]
    );
    let private = || Opts {
        require_checkouts: true,
        private: &[OTHER],
        ..Opts::default()
    };
    assert_eq!(w.book_errors(private())?, Vec::<String>::new());
    let warned: Vec<Level> = w
        .check(private())?
        .iter()
        .filter(|f| f.check == Check::PrivateRepo)
        .map(|f| f.level)
        .collect();
    assert_eq!(warned, [Level::Warning]);
    Ok(())
}

#[test]
fn a_playbook_without_quotes_needs_no_checkout() -> Outcome {
    let w = World::new()?;
    w.shelf.page(GATEWAY_BOOK, OTHER)?;
    let found = w.check(Opts {
        ids: &["LT-15"],
        require_checkouts: true,
        ..Opts::default()
    })?;
    assert_eq!(found, Vec::<Finding>::new());
    Ok(())
}

#[test]
fn a_record_of_a_private_repo_is_a_warning() -> Outcome {
    let w = World::new()?;
    let mut body = record(READS);
    body.citations[0].repo = Some(OTHER.to_owned());
    w.put("repos/acme/station/heat-source", &body)?;
    let found = w.check(Opts {
        require_checkouts: true,
        private: &[OTHER],
        ..Opts::default()
    })?;
    let gateway: Vec<(Level, Check)> = found
        .iter()
        .filter(|f| f.message.contains("gateway"))
        .map(|f| (f.level, f.check))
        .collect();
    assert_eq!(gateway, [(Level::Warning, Check::Citations)]);
    Ok(())
}

#[test]
fn an_unknown_rule_decision_or_record_is_refused() -> Outcome {
    let w = World::new()?;
    w.put(
        "repos/acme/station/heat-source-ws",
        &record(LISTENS).quote("pub fn follow", 2),
    )?;
    let new = record(READS).supersedes(&["repos/acme/station/heat-source-ws"]);
    w.put("repos/acme/station/heat-source", &new)?;
    for (cited, fails) in [
        ("LT-99", true),
        ("D-999", true),
        ("repos/acme/station/none", true),
        ("repos/acme/station/heat-source-ws", true),
        ("repos/acme/station/heat-source", false),
    ] {
        w.shelf
            .page(&BOOK.replace("[LT-15]", &format!("[{cited}]")), REPO)?;
        let found = w.book_errors(Opts::default())?;
        assert_eq!(found.len(), usize::from(fails), "{cited}: {found:?}");
    }
    Ok(())
}

#[test]
fn rule_ids_are_a_warning_when_no_rule_file_was_read() -> Outcome {
    let w = World::new()?;
    w.shelf.page(BOOK, REPO)?;
    let found = w.check(Opts {
        ids: &["D-122"],
        ..Opts::default()
    })?;
    let said: Vec<(Level, &str)> = found
        .iter()
        .map(|f| (f.level, f.message.get(..5).unwrap_or_default()))
        .collect();
    assert_eq!(said, [(Level::Warning, "LT-15")]);
    Ok(())
}

#[test]
fn rule_and_decision_ids_come_from_the_files_that_own_them() -> Outcome {
    let w = World::new()?;
    let line = RuleLine {
        id: "LT-15",
        statement: "One behaviour.",
    };
    fs::write(
        w.shelf.base().join("rules.jsonl"),
        serde_json::to_string(&line)? + "\n",
    )?;
    fs::write(
        w.shelf.base().join("decisions.md"),
        "## Log\n\n- **D-122 Findings (the owner, 2026-11-03).** See D-002.\n",
    )?;
    let rules = [w
        .shelf
        .base()
        .join("*.jsonl")
        .to_string_lossy()
        .into_owned()];
    let texts = [w
        .shelf
        .base()
        .join("decisions.md")
        .to_string_lossy()
        .into_owned()];
    let citable = Outside::load(&rules, &texts)?.citable();
    assert_eq!(
        citable,
        BTreeSet::from(["LT-15".to_owned(), "D-122".to_owned()])
    );
    Ok(())
}

#[test]
fn an_item_saying_what_a_record_or_the_company_says_is_refused() -> Outcome {
    let w = World::new()?;
    w.put(
        "repos/acme/station/ribbon",
        &record(PAGES).key("api/ribbon"),
    )?;
    w.shelf.page(
        &BOOK.replace(
            "1. Edit `READ_INTERVAL`",
            &format!("1. {PAGES} `READ_INTERVAL`"),
        ),
        REPO,
    )?;
    let found = w.book_errors(Opts::default())?.join(" ");
    assert!(
        found.contains("says what repos/acme/station/ribbon says"),
        "{found}"
    );
    fs::remove_file(w.shelf.root().join("repos/acme/station/ribbon.json"))?;
    let told = Sentence::split("rule LT-68", &Scope::Company, PAGES);
    let found = w.book_errors(Opts {
        outside: told,
        ..Opts::default()
    })?;
    assert!(found.join(" ").contains("restates rule LT-68"), "{found:?}");
    Ok(())
}

#[test]
fn an_item_may_quote_its_repos_own_docs() -> Outcome {
    let w = World::new()?;
    let said = "All report books open by a red ribbon; numbers are refused with a 400.";
    w.shelf.page(
        &BOOK.replace(
            "1. Edit `READ_INTERVAL` [src/lib.rs:4].",
            &format!("1. `{said}` [README.md:3]."),
        ),
        REPO,
    )?;
    let told = outside(&[], &[])?.sentences(&w.checkouts(None))?;
    assert!(told.iter().any(|s| s.text == said), "{told:?}");
    assert_eq!(
        w.book_errors(Opts {
            outside: told,
            ..Opts::default()
        })?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn a_credential_in_a_playbook_is_refused() -> Outcome {
    let w = World::new()?;
    w.shelf.page(
        &BOOK.replace("1. Edit", &format!("1. Edit ghp_{}", "a".repeat(36))),
        REPO,
    )?;
    let found = w.book_errors(Opts::default())?.join(" ");
    assert!(found.contains("holds a credential"), "{found}");
    Ok(())
}

#[test]
fn a_page_where_no_playbook_is_read_is_refused() -> Outcome {
    let w = World::new()?;
    for rel in [
        "repos/acme/station/notes.md",
        "repos/acme/playbook.md",
        "projects/acme/playbook.md",
        "repos/acme/station/sub/playbook.md",
        "repos/Acme/gateway/playbook.md",
    ] {
        let file = w.shelf.root().join(rel);
        fs::create_dir_all(file.parent().ok_or("a page has a folder")?)?;
        fs::write(file, BOOK)?;
    }
    fs::create_dir(w.shelf.root().join("roles"))?;
    fs::write(w.shelf.root().join("roles/developer.md"), "- A lesson.\n")?;
    let found = w.book_errors(Opts::default())?;
    assert_eq!(found.len(), 5, "{found:?}");
    Ok(())
}

#[test]
fn a_link_is_refused_and_never_read() -> Outcome {
    let w = World::new()?;
    let outside = w.shelf.base().join("outside.md");
    fs::write(&outside, BOOK)?;
    let links = [
        "projects/acme/project.json",
        "repos/acme/gateway",
        "repos/acme/station/heat-source.json",
        "repos/acme/station/playbook.md",
        "roles/developer.md",
    ];
    for rel in links {
        let file = w.shelf.root().join(rel);
        fs::create_dir_all(file.parent().ok_or("a link has a folder")?)?;
        let target = if rel.ends_with(".md") {
            outside.clone()
        } else {
            PathBuf::from("/nowhere")
        };
        symlink(target, file)?;
    }
    let found = w.check(Opts::default())?;
    let subjects: Vec<&str> = found.iter().map(|f| f.subject.as_str()).collect();
    assert_eq!(subjects, links);
    for finding in &found {
        let said = (finding.level, finding.check, finding.message.as_str());
        assert_eq!(said, (Level::Error, Check::Link, "a link, not a file"));
    }
    let knowledge = w.load()?;
    assert!(knowledge.records().is_empty() && knowledge.playbooks().is_empty());
    Ok(())
}
