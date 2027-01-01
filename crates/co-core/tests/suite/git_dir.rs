//! [`GitDir`] against git's own answers: the main checkout from a folder of it and from a linked work tree, a shared ref
//! from its own file and from `packed-refs`; and [`Build::main_checkout`], which starts no process where the files
//! answer and asks git where they do not.

use std::{
    cell::RefCell,
    error::Error,
    fs,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    GitDir,
    NamedBy,
    Origin,
    RunError,
};
use co_fixtures::{
    Prepared,
    Suite,
    github::Repo,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The ref a card's pin reads.
const ORIGIN_MAIN: &str = "refs/remotes/origin/main";

/// A repository with one commit that origin's main names, and a linked work tree of it.
struct Clone {
    suite: Suite,
    head: String,
}

impl Clone {
    fn open() -> Outcome<Clone> {
        static MAIN: Prepared = Prepared::new("company", |main| {
            fs::create_dir_all(main.join("build/rust"))?;
            fs::write(main.join("build/roles.toml"), "")?;
            main.run(&["init", "-q", "-b", "main"]);
            main.commit_paths(&["."], "first");
            main.run(&["update-ref", ORIGIN_MAIN, "HEAD"]);
            Ok(())
        });
        let clone = Clone {
            suite: Suite::open()?,
            head: String::new(),
        };
        let main = clone.main();
        MAIN.copy(&main)?;
        let head = main.head();
        let tree = clone.tree().display().to_string();
        main.run(&["worktree", "add", "-q", "-b", "work", &tree]);
        Ok(Clone { head, ..clone })
    }

    /// The main checkout.
    fn main(&self) -> PathBuf {
        self.suite.root().join("company")
    }

    /// The linked work tree.
    fn tree(&self) -> PathBuf {
        self.suite.root().join("work/tree")
    }
}

/// A runner that starts nothing: it records each command and answers as if it ran past its deadline.
#[derive(Default)]
struct Started(RefCell<Vec<String>>);

impl CommandRunner for Started {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.0.borrow_mut().push(command.argv().join(" "));
        Err(RunError::Timeout {
            program: command.argv()[0].clone(),
            deadline: Duration::ZERO,
        })
    }
}

/// Y-h: the shared git folder read from a folder of the checkout and from a linked work tree is git's. Break: take the work tree's
/// own git folder for the shared one, or stop at the first folder up instead of the nearest `.git`.
#[test]
fn the_shared_folder_is_gits_from_the_checkout_and_its_linked_work_tree() -> Outcome {
    let clone = Clone::open()?;
    let main = fs::canonicalize(clone.main())?;
    for folder in [clone.main().join("build/rust"), clone.main(), clone.tree()] {
        let started = Started::default();
        let read = GitDir::shared(&folder, &started)?;
        let common = PathBuf::from(folder.run(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ]));
        assert_eq!(read, common, "{}", folder.display());
        assert_eq!(read, main.join(".git"), "{}", folder.display());
    }
    Ok(())
}

/// Y-h: a shared ref reads the same from its own file and, once git packed it, from `packed-refs`. Break: read only
/// the ref's own file.
#[test]
fn a_shared_ref_is_read_from_its_file_and_from_packed_refs() -> Outcome {
    let clone = Clone::open()?;
    let tree = GitDir::of(&clone.tree()).ok_or("git files that answer")?;
    assert_eq!(tree.commit(ORIGIN_MAIN), Some(clone.head.parse()?));
    clone.main().run(&["pack-refs", "--all"]);
    assert!(!clone.main().join(".git").join(ORIGIN_MAIN).exists());
    assert_eq!(tree.commit(ORIGIN_MAIN), Some(clone.head.parse()?));
    Ok(())
}

/// Y-h: a ref no file holds as a commit id is left to git: one never made, and a symbolic one. Break: answer a
/// symbolic ref's text as its commit.
#[test]
fn a_ref_no_file_holds_as_a_commit_is_left_to_git() -> Outcome {
    let clone = Clone::open()?;
    let main = clone.main();
    main.run(&["symbolic-ref", "refs/remotes/origin/HEAD", ORIGIN_MAIN]);
    let git = GitDir::of(&main).ok_or("git files that answer")?;
    assert_eq!(git.commit("refs/remotes/origin/HEAD"), None);
    assert_eq!(git.commit("refs/remotes/origin/gone"), None);
    Ok(())
}

/// The default branch of origin is the one that the clone was told of, by its whole name, in a linked work tree too; a clone
/// that was told of none names none. Break: take `main` for it, or the last part of its name.
#[test]
fn a_clone_names_the_default_branch_that_origin_told_it() -> Outcome {
    let clone = Clone::open()?;
    let git = GitDir::of(&clone.tree()).ok_or("git files that answer")?;
    assert_eq!(git.origin_main(), None);
    let line = "refs/remotes/origin/line/2";
    clone.main().run(&["update-ref", line, "HEAD"]);
    clone
        .main()
        .run(&["symbolic-ref", "refs/remotes/origin/HEAD", line]);
    let told = git.origin_main().ok_or("a default branch")?;
    assert_eq!((told.name.as_str(), told.by), ("line/2", NamedBy::Clone));
    assert_eq!(told.in_clone(), line);
    Ok(())
}

/// Breaks: know a clone by GitHub's address alone; follow one folder alone, or go round for ever; or tell two addresses apart
/// by how they are reached.
#[test]
fn a_clone_is_of_the_repository_that_its_origin_leads_to() -> Outcome {
    let suite = Clone::open()?;
    let main = suite.main();
    let [copy, second] = ["copy", "second"].map(|name| suite.suite.root().join(name));
    main.run(&["clone", "-q", ".", &copy.display().to_string()]);
    copy.run(&["clone", "-q", ".", &second.display().to_string()]);
    let is_one = |clone: &PathBuf| -> Outcome<bool> {
        let (own, its) = (GitDir::of(clone), GitDir::of(&suite.tree()));
        let (own, its) = own.zip(its).ok_or("git files that answer")?;
        assert_eq!(own.same_repository(&its), its.same_repository(&own));
        Ok(own.same_repository(&its))
    };
    let folder = main.display().to_string();
    for origin in [&folder, &format!("file://{folder}"), "../company"] {
        copy.run(&["remote", "set-url", "origin", origin]);
        assert!(is_one(&copy)?, "{origin}");
        assert!(is_one(&second)?, "a clone of that clone");
    }
    let https = "https://gitlab.com/ada/shop.git";
    copy.run(&["remote", "set-url", "origin", https]);
    assert!(!is_one(&copy)?, "the checkout has no origin");
    main.run(&["remote", "add", "origin", "git@gitlab.com:ada/shop.git"]);
    for (origin, same) in [
        (https, true),
        ("https://ada@gitlab.com/ada/shop/", true),
        ("ssh://git@gitlab.com/ada/shop", true),
        ("https://gitlab.com/ada/lamp", false),
        ("https://example.com/ada/shop", false),
        ("../second", false),
    ] {
        copy.run(&["remote", "set-url", "origin", origin]);
        assert_eq!(is_one(&copy)?, same, "{origin}");
    }
    main.run(&["remote", "set-url", "origin", "git@github.com:ada/shop.git"]);
    copy.run(&["remote", "set-url", "origin", "https://github.com/ada/shop"]);
    assert!(is_one(&copy)?);
    Ok(())
}

/// Breaks: take a clone of another host for one without an origin; or one of GitHub for any other.
#[test]
fn a_clone_tells_whether_its_origin_is_on_github() -> Outcome {
    let clone = Clone::open()?;
    let main = clone.main();
    let git = GitDir::of(&clone.tree()).ok_or("git files that answer")?;
    assert_eq!(git.origin_at(), None);
    main.run(&["remote", "add", "origin", "git@gitlab.com:ada/shop.git"]);
    assert_eq!(git.origin_at(), Some(Origin::Elsewhere));
    assert_eq!(git.github_origin(), None);
    main.run(&["remote", "set-url", "origin", "git@github.com:ada/shop.git"]);
    let shop = "ada/shop".parse()?;
    assert_eq!(git.origin_at(), Some(Origin::GitHub(shop)));
    Ok(())
}

/// Y-h: the build's main checkout starts no process where the checkout's files answer, and asks git where they do
/// not. Break: ask git first.
#[test]
fn the_builds_main_checkout_starts_no_process_where_the_files_answer() -> Outcome {
    let clone = Clone::open()?;
    let started = Started::default();
    let main = Build::at(clone.tree().join("build")).main_checkout(&started)?;
    assert_eq!(main, fs::canonicalize(clone.main())?);
    assert_eq!(started.0.borrow().as_slice(), &[] as &[String]);
    let odd = clone.suite.root().join("odd");
    fs::create_dir_all(odd.join("build"))?;
    fs::write(odd.join(".git"), "gitdir: nowhere\n")?;
    assert!(GitDir::of(&odd).is_none());
    assert!(
        Build::at(odd.join("build"))
            .main_checkout(&started)
            .is_err()
    );
    let asked = started.0.borrow();
    assert_eq!(
        asked.as_slice(),
        ["git rev-parse --path-format=absolute --git-common-dir"]
    );
    Ok(())
}
