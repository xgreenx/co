//! Whose merge a change is, by the sample's `[gate.merge]`.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    Build,
    Changed,
    Config,
    ConfigError,
    Critical,
    HeldBy,
    MergeTable,
    Ruling,
    company::OWNER,
};

/// Where the owner merges.
const INFRA: &str = "acme/infra";
/// Where the company merges.
const ENGINE: &str = "acme-labs/engine";
/// An overlay the company moves to a new version alone.
const SHOP: &str = "overlays/live/shop-api.yaml";
/// A line of [`SHOP`] that names a version.
const IMAGE: &str = "  image: registry.example/acme/shop:1.2.3";

/// A table with a path in `never` and `routine`, one in `marked` and `asked`, and one in two rows of `asked`.
const TWICE: &str = r#"
opener = { "*" = "app" }
merger = { "*" = "company", "acme/infra" = "owner" }
method = { "*" = "rebase" }
retargeter = { "*" = "app" }

[never]
"acme/infra" = ["docs/live/**"]

[routine]
"acme/infra" = ["docs/**"]

[[marked]]
repos = ["acme-labs/engine"]
globs = ["docs/**"]
line = "0x"

[[asked]]
repos = ["acme-labs/engine"]
globs = ["docs/**"]
role = "security-auditor"
check = "not-critical"

[[asked]]
repos = ["acme-labs/engine"]
globs = ["docs/*.md"]
role = "architect"
check = "fits"
"#;

fn table() -> MergeTable {
    let sample = Config::load(&Build::compiled()).expect("the sample loads");
    sample.approvals.merge
}

/// A change of `path` that shows `lines`.
fn edited<'f>(path: &'f str, lines: &[&'f str]) -> Changed<'f> {
    Changed {
        path,
        previous: None,
        lines: Some(lines.to_vec()),
    }
}

/// Why `files` of `repo` are the owner's while the approvals at the head carry `said`, as `path: rule`; none where
/// they are the company's.
fn held(
    repo: &str,
    files: &[Changed<'_>],
    said: &[(&str, &str)],
) -> Option<(String, HeldBy)> {
    table().held_in(repo, files, said)
}

/// What holds a change for the owner.
trait HeldIn {
    /// [`held`], by this table.
    fn held_in(
        &self,
        repo: &str,
        files: &[Changed<'_>],
        said: &[(&str, &str)],
    ) -> Option<(String, HeldBy)>;
}

impl HeldIn for MergeTable {
    fn held_in(
        &self,
        repo: &str,
        files: &[Changed<'_>],
        said: &[(&str, &str)],
    ) -> Option<(String, HeldBy)> {
        let repo = repo.parse().expect("a repo");
        match self.ruling(&repo, files, |role, check| said.contains(&(role, check))) {
            Ruling::Company => None,
            Ruling::Owner(Critical::Path { path, why, .. }) => Some((path, why)),
            Ruling::Owner(why) => panic!("no path: {why}"),
            Ruling::Manager(judged) => panic!("a manager's: {judged}"),
        }
    }
}

/// Break: ask whether any file is routine, or read a rename's new path alone.
#[test]
fn where_the_owner_merges_every_path_must_be_routine() {
    let docs = edited("docs/setup.md", &["one"]);
    assert_eq!(held(INFRA, slice::from_ref(&docs), &[]), None);
    let unnamed = |path: &str| Some((path.to_owned(), HeldBy::Unnamed));
    let agents = edited("overlays/live/shop.toml", &["one"]);
    assert_eq!(
        held(INFRA, &[docs, agents], &[]),
        unnamed("overlays/live/shop.toml")
    );
    let moved = Changed {
        path: "docs/old.md",
        previous: Some("alerts/old.md"),
        lines: Some(Vec::new()),
    };
    assert_eq!(held(INFRA, &[moved], &[]), unnamed("alerts/old.md"));
    // `!src/till/**` takes a folder out of `src/**`.
    assert_eq!(
        held("acme/site", &[edited("src/page.ts", &["one"])], &[]),
        None
    );
    let till = edited("src/till/pay.ts", &["one"]);
    assert_eq!(held("acme/site", &[till], &[]), unnamed("src/till/pay.ts"));
}

/// Break: pass over `never`, or over an empty list.
#[test]
fn a_never_path_and_an_empty_list_are_the_owners_and_the_refusal_says_why() {
    let infra = INFRA.parse().expect("a repo");
    let terraform = [edited("terraform/README.md", &["one"])];
    let Ruling::Owner(why) = table().ruling(&infra, &terraform, |_, _| true) else {
        panic!("the company merges terraform");
    };
    let says = "terraform/README.md: [gate.merge.never] names it (it goes live with the next run)";
    assert_eq!(why.to_string(), says);
    // Where the company merges too, and beside a row that asks a reviewer.
    let said = [("security-auditor", "not-critical")];
    for reviewers in ["CODEOWNERS", ".github/CODEOWNERS"] {
        let why = held(ENGINE, &[edited(reviewers, &["one"])], &said);
        assert_eq!(why, Some((reviewers.to_owned(), HeldBy::Never)));
    }
    for repo in [INFRA, ENGINE] {
        let repo = repo.parse().expect("a repo");
        let ruling = table().ruling(&repo, &[], |_, _| true);
        assert_eq!(ruling, Ruling::Owner(Critical::Unlisted));
    }
}

/// Break: take the check of any role, or let a row's repo pass unread.
#[test]
fn an_asked_path_is_the_companys_once_its_role_says_its_check() {
    let workflow = [edited(".github/workflows/ci.yml", &["one"])];
    let why = HeldBy::Asked {
        role: "security-auditor".into(),
        check: "not-critical".into(),
    };
    let says = format!(
        "it is {OWNER}'s until a security-auditor's approve at this head carries `--checks not-critical`"
    );
    assert_eq!(why.to_string(), says);
    let asked = Some((".github/workflows/ci.yml".to_owned(), why));
    assert_eq!(held(ENGINE, &workflow, &[]), asked);
    assert_eq!(
        held(ENGINE, &workflow, &[("developer", "not-critical")]),
        asked
    );
    assert_eq!(
        held(ENGINE, &workflow, &[("security-auditor", "notcritical")]),
        asked
    );
    let said = [("security-auditor", "not-critical")];
    assert_eq!(held(ENGINE, &workflow, &said), None);
    // The row names other repos.
    let guard = Some((".github/workflows/ci.yml".to_owned(), HeldBy::Guard));
    assert_eq!(held(INFRA, &workflow, &said), guard);
}

/// Break: match a part of a line, any line instead of all, or take a rename or a file with no patch as read.
#[test]
fn a_row_with_lines_lets_a_change_of_those_whole_lines_alone_through() {
    let said = [("release-operator", "on-staging")];
    assert_eq!(held(INFRA, &[edited(SHOP, &[IMAGE, IMAGE])], &said), None);
    let lines = Some((SHOP.to_owned(), HeldBy::Lines));
    let hidden = format!("{IMAGE} # replicas: 9");
    let unshown = Changed {
        path: SHOP,
        previous: None,
        lines: None,
    };
    let moved = Changed {
        path: SHOP,
        previous: Some("docs/shop.yaml"),
        lines: Some(vec![IMAGE]),
    };
    for file in [
        edited(SHOP, &[IMAGE, "  replicas: 9"]),
        edited(SHOP, &[&hidden]),
        unshown,
        moved,
    ] {
        assert_eq!(
            held(INFRA, slice::from_ref(&file), &said),
            lines,
            "{file:?}"
        );
    }
    assert!(held(INFRA, &[edited(SHOP, &[IMAGE])], &[]).is_some());
}

/// Break: look at the first line alone, or take a rename or a file with no patch as read.
#[test]
fn a_marked_line_is_the_owners_and_so_is_one_github_does_not_show() {
    let address = format!("the vault is 0x{}", "a1".repeat(20));
    let page = "docs/vault.md";
    assert_eq!(
        held(ENGINE, &[edited(page, &["the vault moves"])], &[]),
        None
    );
    assert_eq!(
        held(ENGINE, &[edited("src/vault.rs", &[&address])], &[]),
        None
    );
    let unshown = Changed {
        path: page,
        previous: None,
        lines: None,
    };
    let gone = Changed {
        path: "old/vault.md",
        previous: Some(page),
        lines: Some(Vec::new()),
    };
    for file in [edited(page, &["one", &address]), unshown, gone] {
        assert_eq!(
            held(ENGINE, slice::from_ref(&file), &[]),
            Some((page.to_owned(), HeldBy::Marked))
        );
    }
}

/// Break: read `routine` before `never` or `asked` before `marked`, or stop at the first `asked` row that lets go.
#[test]
fn a_path_two_rows_hold_is_the_owners_until_both_let_it_go() {
    let table: MergeTable = toml::from_str(TWICE).expect("a merge table");
    let (audited, fits) = (("security-auditor", "not-critical"), ("architect", "fits"));
    let both = [audited, fits];
    let live = "docs/live/shop.md";
    let why = table.held_in(INFRA, &[edited(live, &["one"])], &both);
    assert_eq!(why, Some((live.to_owned(), HeldBy::Never)));
    let page = "docs/page.md";
    let why = table.held_in(ENGINE, &[edited(page, &["to 0x1"])], &both);
    assert_eq!(why, Some((page.to_owned(), HeldBy::Marked)));
    let plain = [edited(page, &["one"])];
    for (said, (role, check)) in [(audited, fits), (fits, audited)] {
        let asked = HeldBy::Asked {
            role: role.into(),
            check: check.into(),
        };
        assert_eq!(
            table.held_in(ENGINE, &plain, &[said]),
            Some((page.to_owned(), asked))
        );
    }
    assert_eq!(table.held_in(ENGINE, &plain, &both), None);
}

/// Breaks: stop at the manager's path before one of the owner's; leave a workflow or a path of `never` to the manager; or
/// ask the manager for what `routine` names.
#[test]
fn a_manager_judges_only_a_change_without_a_path_of_the_owners() {
    let table = TWICE.replace(r#""acme/infra" = "owner""#, r#""acme/infra" = "manager""#);
    let table: MergeTable = toml::from_str(&table).expect("a merge table");
    let repo = INFRA.parse().expect("a repo");
    let ruling = |paths: &[&'static str]| {
        let files: Vec<Changed<'_>> =
            paths.iter().map(|path| edited(path, &["one"])).collect();
        table.ruling(&repo, &files, |_, _| true)
    };
    let Ruling::Manager(judged) = ruling(&["docs/page.md", "src/pay.rs"]) else {
        panic!("no manager's");
    };
    assert_eq!(judged.path, "src/pay.rs");
    assert_eq!(ruling(&["docs/page.md"]), Ruling::Company);
    for (owners, held) in [
        ("docs/live/shop.md", HeldBy::Never),
        (".github/workflows/ci.yml", HeldBy::Guard),
    ] {
        let Ruling::Owner(Critical::Path { path, why, .. }) =
            ruling(&["src/pay.rs", owners])
        else {
            panic!("{owners} is not the owner's");
        };
        assert_eq!((path.as_str(), why), (owners, held));
    }
}

/// Break: pass over a key no rule has, and a misspelt `never` leaves its paths to the company.
#[test]
fn every_change_is_the_owners_while_the_table_has_a_key_co_does_not_know() {
    let table: MergeTable = toml::from_str(&TWICE.replace("[never]", "[nevr]"))
        .expect("the rest of the table still loads");
    let docs = [edited("docs/live/shop.md", &["one"])];
    for repo in [INFRA, ENGINE] {
        let repo = repo.parse().expect("a repo");
        let Ruling::Owner(why) = table.ruling(&repo, &docs, |_, _| true) else {
            panic!("the company merges in {repo}");
        };
        assert_eq!(
            why.to_string(),
            r#"[gate.merge] has a key "nevr" that `co` does not know"#
        );
    }
}

/// Break: ask only the rows, and a repo no row names opens its workflows; or let `routine` open them.
#[test]
fn what_ci_runs_and_who_reviews_is_the_owners_where_no_row_names_it() {
    let every = TWICE.replace(r#"["docs/**"]"#, r#"["**"]"#);
    let table: MergeTable = toml::from_str(&every).expect("a merge table");
    for repo in [INFRA, "acme/new"] {
        for path in [".github/workflows/ci.yml", "CODEOWNERS", "docs/CODEOWNERS"] {
            let why = table.held_in(repo, &[edited(path, &["one"])], &[]);
            assert_eq!(why, Some((path.to_owned(), HeldBy::Guard)), "{repo}");
        }
        assert_eq!(
            table.held_in(repo, &[edited("docs/CODEOWNERS.md", &["one"])], &[]),
            None
        );
    }
}

/// Break: hold the importance's paths of any repo, or none.
#[test]
fn a_row_that_names_an_importance_asks_for_the_paths_routing_gives_it() {
    const COMPANY: &str = "ada/company";
    let gate = [edited("build/routing.toml", &["next"])];
    let asked = HeldBy::Asked {
        role: "security-auditor".to_owned(),
        check: "not-critical".to_owned(),
    };
    assert_eq!(
        held(COMPANY, &gate, &[]),
        Some(("build/routing.toml".to_owned(), asked))
    );
    assert_eq!(
        held(COMPANY, &gate, &[("security-auditor", "not-critical")]),
        None
    );
    // The importance `design` holds this one.
    assert_eq!(
        held(COMPANY, &[edited("build/roles.toml", &["next"])], &[]),
        None
    );
    assert_eq!(held(ENGINE, &gate, &[]), None);
}

/// Breaks, each in turn: leave the row without paths and go on; or ask for a path in any one of its repos.
#[test]
fn an_importance_no_path_has_does_not_load_and_every_change_is_the_owners_until_routing_is_read()
 {
    let table = TWICE.replace(r#"globs = ["docs/*.md"]"#, r#"importance = "gate""#);
    let alone: MergeTable = toml::from_str(&table).expect("a merge table");
    let repo = ENGINE.parse().expect("a repo");
    assert_eq!(
        alone.ruling(&repo, &[edited("src/lib.rs", &["next"])], |_, _| true),
        Ruling::Owner(Critical::UnknownImportance("gate".to_owned()))
    );

    let row = "repos = [\"ada/company\"]\nimportance = \"gate\"\nrole";
    for (written, pathless) in [
        (row.replace("gate", "gaet"), "gaet in ada/company"),
        (
            row.replace("ada/company\"", "ada/company\", \"acme/infra\""),
            "gate in acme/infra",
        ),
    ] {
        let folder = tempfile::tempdir().expect("a folder");
        for name in ["routing.toml", "approvals.toml"] {
            let text = Build::compiled().text(name).expect("the sample's table");
            std::fs::write(folder.path().join(name), text.replace(row, &written))
                .expect("it writes");
        }
        let refused =
            Config::load(&Build::at(folder.path())).expect_err("a repo has no such path");
        assert!(
            matches!(&refused, ConfigError::Unknown { named, .. } if named == &[pathless]),
            "{refused}"
        );
    }
}

/// Break: let `importance` win over `globs`, or take a row with neither.
#[test]
fn an_asked_row_names_its_paths_in_one_way() {
    let globs = r#"globs = ["docs/*.md"]"#;
    for row in ["", "globs = [\"docs/*.md\"]\nimportance = \"gate\""] {
        toml::from_str::<MergeTable>(&TWICE.replace(globs, row)).expect_err(row);
    }
}

/// Breaks: name a check for a path that is the owner's in any case; for one of another repository.
#[test]
fn a_path_names_the_checks_that_its_merge_waits_for() {
    let table = table();
    let asks = |repo: &str, path: &str| -> Vec<(String, String)> {
        let repo = repo.parse().expect("a repo");
        let asks = table.asks(&repo, path);
        asks.map(|(role, check)| (role.to_owned(), check.to_owned()))
            .collect()
    };

    let auditor = ("security-auditor".to_owned(), "not-critical".to_owned());
    assert_eq!(asks(ENGINE, ".github/workflows/ci.yml"), [auditor]);
    for (repo, path) in [
        (ENGINE, ".github/CODEOWNERS"),
        (ENGINE, "src/lib.rs"),
        (INFRA, ".github/workflows/ci.yml"),
    ] {
        assert_eq!(asks(repo, path), [], "{path}");
    }
}

/// Breaks: pass over a row that names `lines`; name its role though another line than those changes; or name one that let the
/// change go.
#[test]
fn a_change_waits_for_each_role_that_may_let_it_go() {
    let repo = INFRA.parse().expect("a repo");
    let table = table();
    let awaited = |lines: &[&str], said: bool| {
        table.awaited(&repo, &[edited(SHOP, lines)], |_, _| said)
    };
    let operator = BTreeSet::from(["release-operator".to_owned()]);
    assert_eq!(awaited(&[IMAGE], false), operator);
    assert_eq!(awaited(&[IMAGE], true), BTreeSet::new());
    assert_eq!(awaited(&[IMAGE, "replicas: 3"], false), BTreeSet::new());
}
