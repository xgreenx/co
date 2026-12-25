//! `consents.toml`: the question about a line that needs a yes, asked while its pull request is open.

use co_core::Build;
use co_fixtures::github::FakeGitHub;
use co_fixtures::tasks::{HEAD, URL, pull};
use co_ledger::{Consent, ConsentError};

/// The pull request of the shop.
const SHOP: &str = "https://github.com/ada/shop/pull/4";
/// The file whose lines need a yes.
const LICENCES: &str = "licences.toml";

/// What the author of `url` is told, where it changes the shop's list by `patch`.
fn told(url: &str, patch: &str) -> Result<Vec<String>, ConsentError> {
    let mut github = FakeGitHub::new();
    github.add(SHOP, HEAD, &["src/till.rs", LICENCES]);
    github.patches.insert(LICENCES.into(), patch.into());
    Consent::questions(&Build::compiled(), &github, &pull(url), "T-0001")
}

/// Breaks: leave a word of the command unquoted; name the whole patch in place of what it adds.
#[test]
fn a_line_that_needs_a_yes_comes_with_the_command_that_asks_for_it() {
    let patch = "@@ -1,3 +1,4 @@\n accepted = [\n     \"MIT\",\n+    \"Zlib\",\n ]";

    let question = "T-0001: https://github.com/ada/shop/pull/4 adds \"Zlib\" to licences.toml, which needs a yes \
                    before it merges. Unless the same is asked already, ask now, with `--recommend` and `--because` \
                    in your own words:\n  co ask T-0001 \"May the shop's program carry code under \\\"Zlib\\\"\" --why \
                    'https://github.com/ada/shop/pull/4 adds \"Zlib\" to licences.toml.' --choice 'yes: the licence \
                    joins the list.' --choice 'no: the code goes, or another takes its place.' --topic product \
                    --step 'https://github.com/ada/shop/pull/4 is open.' --by 'before \
                    https://github.com/ada/shop/pull/4 merges' --undo 'The line and the code under it go again.'";
    assert_eq!(told(SHOP, patch).expect("the question"), [question]);
}

/// Break: take each `+` line of the patch for a new one.
#[test]
fn a_line_that_moved_a_comment_and_a_bracket_need_no_yes() {
    let patch = "@@ -1,3 +1,5 @@\n-accepted = [\"MIT\"]\n-\"Zlib\"\n+# The licences.\n+\n+[\n+  \"Zlib\",\n+]\n\
                 +accepted = [\"MIT\"]";

    assert_eq!(told(SHOP, patch).expect("no question"), Vec::<String>::new());
}

/// The fake GitHub knows no file of this pull request, so a read of it fails. Break: read the files of a pull request in
/// a repository the table does not name.
#[test]
fn a_repository_the_table_does_not_name_is_not_read() {
    assert_eq!(told(URL, "+x").expect("no read"), Vec::<String>::new());
}
