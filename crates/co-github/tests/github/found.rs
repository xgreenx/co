//! What co finds of a clone's repository by itself: its name, its default branch, and who named that.

use co_core::{
    GitDir,
    Home,
    NamedBy,
    company::Place,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
    TRUNK,
};
use co_github::{
    FoundRepo,
    NotFound,
};
use std::fs;
use tempfile::TempDir;

use crate::repo;

/// A home folder with a clone of `acme/shop` in it, whose origin called `line/2` its default branch once.
struct Shop {
    home: TempDir,
}

impl Shop {
    fn open() -> Shop {
        let shop = Shop {
            home: tempfile::tempdir().expect("a home folder"),
        };
        let clone = shop.home.path().join("shop");
        fs::create_dir(&clone).expect("a folder");
        clone.run(&["init", "-q", "-b", "main"]);
        clone.run(&["remote", "add", "origin", "https://github.com/acme/shop"]);
        clone.run(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/line/2",
        ]);
        shop
    }

    /// `git <args>` in the clone.
    fn git(&self, args: &[&str]) {
        self.home.path().join("shop").run(args);
    }

    /// What is found of the clone, with GitHub asked where `github` is there: the repository, its branch, who named that and
    /// the branch's full name in the clone.
    fn found(
        &self,
        places: &[Place],
        github: Option<&FakeGitHub>,
    ) -> Result<(String, String, NamedBy, String), NotFound> {
        let clone = GitDir::of(&self.home.path().join("shop")).expect("a clone");
        let home = Home::at(self.home.path());
        let found = match github {
            Some(github) => FoundRepo::asked(&clone, places, &home, github),
            None => FoundRepo::in_clone(&clone, places, &home),
        }?;
        let (main, at) = (found.main.clone(), found.main.in_clone());
        Ok((found.repo.to_string(), main.name, main.by, at))
    }
}

/// The settings name the branch of a repository of this computer, GitHub that of one it holds, and the clone while GitHub is
/// not asked or does not answer. Break: ask GitHub before the settings, or the clone before GitHub.
#[test]
fn the_default_branch_is_named_by_who_holds_the_repository() {
    let shop = Shop::open();
    let named = |name: &str, by, at: &str| {
        Ok(("acme/shop".to_owned(), name.to_owned(), by, at.to_owned()))
    };
    let clone = named("line/2", NamedBy::Clone, "refs/remotes/origin/line/2");
    let github = FakeGitHub::default();
    assert_eq!(
        shop.found(&[], Some(&github)),
        named(TRUNK, NamedBy::GitHub, "refs/remotes/origin/trunk")
    );
    let silent = FakeGitHub {
        unnamed: true,
        ..FakeGitHub::default()
    };
    assert_eq!(shop.found(&[], Some(&silent)), clone);
    assert_eq!(shop.found(&[], None), clone);

    let place = Place {
        repo: repo("this.computer/shop"),
        checkout: "shop".to_owned(),
        main: "first".to_owned(),
    };
    assert_eq!(
        shop.found(&[place], Some(&github)),
        Ok((
            "this.computer/shop".to_owned(),
            "first".to_owned(),
            NamedBy::Settings,
            "refs/heads/first".to_owned()
        ))
    );
}

/// Break: take `main` for the default branch where nobody names one.
#[test]
fn a_clone_that_nobody_names_a_branch_for_says_what_to_do() {
    let shop = Shop::open();
    shop.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    shop.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    shop.git(&["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
    let unnamed = shop.found(&[], None).expect_err("no default branch");
    assert_eq!(
        unnamed.to_string(),
        "this clone of acme/shop does not know the default branch of its origin: `git remote set-head origin -a` asks for it"
    );
    shop.git(&["remote", "remove", "origin"]);
    assert_eq!(shop.found(&[], None), Err(NotFound::NoOrigin));
}
