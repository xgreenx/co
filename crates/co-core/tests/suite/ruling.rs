//! Whose merge a change is, by the sample's `[gate.merge]`.

use std::slice;

use co_core::company::OWNER;
use co_core::{Build, Changed, Config, Critical, HeldBy, MergeTable, Ruling};

/// Where the owner merges.
const INFRA: &str = "acme/infra";
/// Where the company merges.
const ENGINE: &str = "acme-labs/engine";
/// An overlay the company moves to a new version alone.
const SHOP: &str = "overlays/live/shop-api.yaml";
/// A line of [`SHOP`] that names a version.
const IMAGE: &str = "  image: registry.example/acme/shop:1.2.3";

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
fn held(repo: &str, files: &[Changed<'_>], said: &[(&str, &str)]) -> Option<(String, HeldBy)> {
    let repo = repo.parse().expect("a repo");
    match table().ruling(&repo, files, |role, check| said.contains(&(role, check))) {
        Ruling::Company => None,
        Ruling::Owner(Critical::Path { path, why, .. }) => Some((path, why)),
        Ruling::Owner(Critical::Unlisted) => panic!("no file is listed"),
    }
}

/// Break: ask whether any file is routine, or read a rename's new path alone.
#[test]
fn where_the_owner_merges_every_path_must_be_routine() {
    let docs = edited("docs/setup.md", &["one"]);
    assert_eq!(held(INFRA, slice::from_ref(&docs), &[]), None);
    let unnamed = |path: &str| Some((path.to_owned(), HeldBy::Unnamed));
    let agents = edited("overlays/live/shop.toml", &["one"]);
    assert_eq!(held(INFRA, &[docs, agents], &[]), unnamed("overlays/live/shop.toml"));
    let moved = Changed {
        path: "docs/old.md",
        previous: Some("alerts/old.md"),
        lines: Some(Vec::new()),
    };
    assert_eq!(held(INFRA, &[moved], &[]), unnamed("alerts/old.md"));
    // `!src/till/**` takes a folder out of `src/**`.
    assert_eq!(held("acme/site", &[edited("src/page.ts", &["one"])], &[]), None);
    let till = edited("src/till/pay.ts", &["one"]);
    assert_eq!(held("acme/site", &[till], &[]), unnamed("src/till/pay.ts"));
}

/// Break: read `never` after `routine`, or pass over an empty list.
#[test]
fn a_never_path_and_an_empty_list_are_the_owners_and_the_refusal_says_why() {
    let infra = INFRA.parse().expect("a repo");
    let terraform = [edited("terraform/README.md", &["one"])];
    let Ruling::Owner(why) = table().ruling(&infra, &terraform, |_, _| true) else {
        panic!("the company merges terraform");
    };
    let says = "terraform/README.md: [gate.merge.never] names it (it goes live with the next run)";
    assert_eq!(why.to_string(), says);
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
    let asked = Some((
        ".github/workflows/ci.yml".to_owned(),
        HeldBy::Asked {
            role: "security-auditor".into(),
            check: "not-critical".into(),
        },
    ));
    assert_eq!(held(ENGINE, &workflow, &[]), asked);
    assert_eq!(held(ENGINE, &workflow, &[("developer", "not-critical")]), asked);
    assert_eq!(held(ENGINE, &workflow, &[("security-auditor", "notcritical")]), asked);
    let said = [("security-auditor", "not-critical")];
    assert_eq!(held(ENGINE, &workflow, &said), None);
    // The row names no repo of the owner's.
    let unnamed = Some((".github/workflows/ci.yml".to_owned(), HeldBy::Unnamed));
    assert_eq!(held(INFRA, &workflow, &said), unnamed);
    let (_, why) = asked.expect("held");
    let says =
        format!("it is {OWNER}'s until a security-auditor's approve at this head carries `--checks not-critical`");
    assert_eq!(why.to_string(), says);
}

/// Break: match a part of a line, any line instead of all, or take a rename or a file with no patch as read.
#[test]
fn a_row_with_lines_lets_a_change_of_those_whole_lines_alone_through() {
    let said = [("release-operator", "on-testnet")];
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
        assert_eq!(held(INFRA, slice::from_ref(&file), &said), lines, "{file:?}");
    }
    assert!(held(INFRA, &[edited(SHOP, &[IMAGE])], &[]).is_some());
}

/// Break: look at the first line alone, or take a rename or a file with no patch as read.
#[test]
fn a_marked_line_is_the_owners_and_so_is_one_github_does_not_show() {
    let address = format!("the vault is 0x{}", "a1".repeat(20));
    let page = "docs/vault.md";
    assert_eq!(held(ENGINE, &[edited(page, &["the vault moves"])], &[]), None);
    assert_eq!(held(ENGINE, &[edited("src/vault.rs", &[&address])], &[]), None);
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
