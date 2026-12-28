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
            Some(github) => FoundRepo::asked(&repo("acme/shop"), &clone, github),
            None => FoundRepo::in_clone(&clone, places, &home),
        }?;
        let (main, at) = (found.main.clone(), found.main.in_clone());
        Ok((found.repo.to_string(), main.name, main.by, at))
    }
}

/// The settings name the branch of a repository of this computer, GitHub that of one it holds, and the clone while GitHub is
/// not asked or does not answer. Break: ask the clone before the settings, or before GitHub.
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
        unnamed: true.into(),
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
        shop.found(&[place], None),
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

/// Breaks: take the first of two projects that have the origin of a clone; or ask the origin where the folder of one of them
/// decides.
#[test]
fn a_clone_of_an_origin_that_two_projects_have_names_both() {
    let shop = Shop::open();
    let place = |name: &str| Place {
        repo: repo(&format!("this.computer/{name}")),
        checkout: name.to_owned(),
        main: "main".to_owned(),
    };
    let places = [place("lamp"), place("desk")];
    let origin = "https://gitlab.com/ada/shop";
    for name in ["lamp", "desk"] {
        let folder = shop.home.path().join(name);
        fs::create_dir(&folder).expect("a folder");
        folder.run(&["init", "-q", "-b", "main"]);
        folder.run(&["remote", "add", "origin", origin]);
    }
    shop.git(&["remote", "set-url", "origin", origin]);
    let either = shop.found(&places, None).expect_err("one of two");
    assert_eq!(
        either.to_string(),
        "this clone's origin is that of this.computer/lamp and of this.computer/desk: clone the folder of the one you mean"
    );
    let only = shop.found(&places[1..], None).expect("the only one");
    assert_eq!(only.0, "this.computer/desk");
    shop.git(&["remote", "set-url", "origin", "../desk"]);
    let named = shop.found(&places, None).expect("by its folder");
    assert_eq!(named.0, "this.computer/desk");
}
