//! The pre-push hook of a clone of a repository strangers read: nothing is sent unless `co names push` passes.

use std::{
    fs,
    path::PathBuf,
    process::{
        Command,
        ExitStatus,
    },
};

use co_command::laid::Laid;
use co_fixtures::Program as _;
use tempfile::TempDir;

use super::CompanyText as _;

/// A checkout holding the hook co lays, and a `bin/co` in place of the search where one is given.
struct Checkout(TempDir);

impl Checkout {
    fn open(search: Option<&str>) -> Checkout {
        let checkout = Checkout(tempfile::tempdir().expect("a checkout"));
        let hook = checkout.0.path().join(Laid::PublicPrePush.path());
        fs::create_dir_all(hook.parent().expect("its folder")).expect("its folder");
        hook.script(&Laid::PublicPrePush.company_text())
            .expect("the hook");
        if let Some(search) = search {
            fs::create_dir_all(checkout.0.path().join("bin")).expect("bin");
            checkout.search().script(search).expect("the search");
        }
        checkout
    }

    fn search(&self) -> PathBuf {
        self.0.path().join("bin/co")
    }

    /// The hook as git runs it before a push to `origin`.
    fn push(&self) -> ExitStatus {
        Command::new(self.0.path().join(Laid::PublicPrePush.path()))
            .args(["origin", "https://example.com/ada/co"])
            .status()
            .expect("the hook runs")
    }
}

/// Break: let the hook pass where the search is not there.
#[test]
fn nothing_is_pushed_where_the_search_is_missing() {
    assert!(!Checkout::open(None).push().success());
}

/// Break: let the hook pass whatever the search answers.
#[test]
fn nothing_is_pushed_where_the_search_fails() {
    assert!(!Checkout::open(Some("#!/bin/sh\nexit 1\n")).push().success());
}

/// The search is asked of the push, by its remote. Break: leave `names push` or the remote out of the call.
#[test]
fn a_push_the_search_passes_goes() {
    let checkout = Checkout::open(Some(
        "#!/bin/sh\n[ \"$1 $2 $3\" = \"names push origin\" ]\n",
    ));
    assert!(checkout.push().success());
}
