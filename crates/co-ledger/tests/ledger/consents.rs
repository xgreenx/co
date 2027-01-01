//! `consents.toml`: the question about an entry that needs a yes, asked while its pull request is open.

use std::fs;

use co_core::{
    Build,
    Config,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        HEAD,
        URL,
        pull,
    },
};
use co_ledger::{
    Consent,
    ConsentError,
};

/// The pull request of the shop.
const SHOP: &str = "https://github.com/ada/shop/pull/4";
/// The file whose list `accepted` needs a yes for each new entry.
const LICENCES: &str = "licences.toml";
/// That file where the pull request merges into.
const AGREED: &str =
    "accepted = [\n    \"ISC\",\n    \"MIT\",\n]\n\n[mit]\ncrates = [\"till 0.1.0\"]\n";

/// What the author of `url` is told, where the shop's file is `text` at the head of its pull request.
fn told(url: &str, text: &str) -> Result<Vec<String>, ConsentError> {
    told_of(&["src/till.rs", LICENCES], url, text)
}

/// The same, where the shop's pull request changes `files`.
fn told_of(files: &[&str], url: &str, text: &str) -> Result<Vec<String>, ConsentError> {
    let mut github = FakeGitHub::new();
    github.add(SHOP, HEAD, files);
    for (at, text) in [("refs/pull/4/head", text), ("HEAD", AGREED)] {
        let file = ("ada/shop".into(), LICENCES.into(), at.into());
        github.texts.insert(file, text.into());
    }
    Consent::questions(&Build::compiled(), &github, &pull(url), "T-0001")
}

/// A crate's new version stands beside the new licence. Breaks: leave a word of the command unquoted; take each new line
/// of the file for an entry.
#[test]
fn an_entry_that_needs_a_yes_comes_with_the_command_that_asks_for_it() {
    let text = "accepted = [\"MIT\", \"ISC\", \"MIT OR Zlib\"]\n\n[mit]\ncrates = [\"till 0.2.0\"]\n";

    let question = "T-0001: https://github.com/ada/shop/pull/4 adds MIT OR Zlib to licences.toml, which needs a yes \
                    before it merges. Unless the same is asked already, ask now, with `--recommend` and `--because` \
                    in your own words:\n  co ask T-0001 \"May the shop's program carry code under MIT OR Zlib\" --why \
                    'https://github.com/ada/shop/pull/4 adds MIT OR Zlib to licences.toml.' --choice 'yes: the licence \
                    joins the list.' --choice 'no: the code goes, or another takes its place.' --topic product \
                    --step 'https://github.com/ada/shop/pull/4 is open.' --by 'before \
                    https://github.com/ada/shop/pull/4 merges' --undo 'The entry and the code under it go again.'";
    assert_eq!(told(SHOP, text).expect("the question"), [question]);
}

/// Break: compare the file's lines in place of the list's entries.
#[test]
fn a_crate_s_new_version_and_a_list_in_another_order_need_no_yes() {
    let text = "# The licences.\naccepted = [\"MIT\", \"ISC\"]\n\n[mit]\ncrates = [\"till 0.2.0\"]\n";

    assert_eq!(told(SHOP, text).expect("no question"), Vec::<String>::new());
}

/// The pull request stands on a commit from before an entry went. Breaks: read the list of a pull request that leaves
/// its file alone; take a file of the same name in another folder for it.
#[test]
fn a_pull_request_that_leaves_the_file_alone_needs_no_yes() {
    let older = "accepted = [\"ISC\", \"MIT\", \"Zlib\"]\n";
    let files = ["src/till.rs", "till/licences.toml"];

    assert_eq!(
        told_of(&files, SHOP, older).expect("no question"),
        Vec::<String>::new()
    );
}

/// Break: take a file without the list for one with no entry, and a renamed key asks nobody.
#[test]
fn a_file_without_the_list_is_named() {
    let error = told(SHOP, "allowed = [\"Zlib\"]\n").expect_err("no list");

    assert_eq!(error.to_string(), "licences.toml holds no list `accepted`");
}

/// The fake GitHub knows no file of this pull request, so a read of it fails. Break: read the files of a pull request in
/// a repository the table does not name.
#[test]
fn a_repository_the_table_does_not_name_is_not_read() {
    assert_eq!(told(URL, AGREED).expect("no read"), Vec::<String>::new());
}

/// Break: check that the table reads alone, and the author is given a command `co ask` refuses.
#[test]
fn a_topic_the_routing_has_no_owner_for_is_refused() {
    let shipped = Build::compiled();
    let routing = Config::load(&shipped).expect("the build's tables").routing;
    Consent::check(&shipped, &routing).expect("the shipped table");
    let build = tempfile::tempdir().expect("a build folder");
    let table = fs::read_to_string(shipped.path().join("consents.toml"))
        .expect("the shipped table");
    fs::write(
        build.path().join("consents.toml"),
        table.replace("product", "weather"),
    )
    .expect("the table");

    let refused =
        Consent::check(&Build::at(build.path()), &routing).expect_err("no such topic");

    assert!(refused.to_string().contains("weather"), "{refused}");
}
