//! The main branch of a company without a repository on GitHub.

use std::{
    error::Error,
    ffi::OsStr,
    fs,
    process::Command,
};

use co_cli::{
    Company,
    main_head::MainHead,
};
use co_command::git::GitShimError;
use co_core::{
    Build,
    Env,
    Home,
    Repo,
    SystemClock,
    company::{
        MAIN,
        REPOSITORY,
        places,
        remote,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::{
        Renamed,
        TRUNK,
    },
};
use co_github::{
    Git,
    GitReads as _,
    PinState,
};
use co_store::origin::NAMED;
use tempfile::TempDir;

/// The suite runs this again as a program of such a company, whose checkout has an `origin` that leads nowhere and another
/// main of it. Breaks: read or fetch origin's main there; or name an address on GitHub made of the company's local name.
#[test]
fn main_is_the_checkout_s_own_without_a_remote() -> Result<(), Box<dyn Error>> {
    if remote() {
        return Ok(Renamed::alone()?
            .passes(&["alone::main_is_the_checkout_s_own_without_a_remote"])?);
    }
    let folder = TempDir::new()?;
    let main = folder.path();
    main.init(TRUNK);
    main.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = main.head();
    main.run(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = main.head();
    main.run(&["remote", "add", "origin", "/nowhere"]);
    main.holds_origins(TRUNK, &first);
    main.run(&["switch", "-q", "-c", "work"]);
    main.run(&["commit", "-q", "--allow-empty", "-m", "unmerged"]);
    let unmerged = main.head();

    let env = Env::current();
    let head = MainHead::of(&env, main);
    assert_eq!(head.pin()?, second);
    assert_eq!(head.newest()?, second);
    let git = Git::new("git");
    assert_eq!(git.pin_state(main, &second.parse()?)?, PinState::Merged);
    assert_eq!(git.pin_state(main, &unmerged.parse()?)?, PinState::Unmerged);
    let refused = GitShimError::Settings {
        command: "config".to_owned(),
    };
    let refused = refused.to_string();
    assert!(refused.contains("`git clone ~/company`"), "{refused}");
    Ok(())
}

/// The suite runs this again as a program of such a company, whose checkout the settings name below the home that the user
/// database has. Break: look for it below `HOME`, which a session may set to another folder.
#[test]
fn a_change_of_the_company_s_own_checkout_is_known_whatever_home_is_set()
-> Result<(), Box<dyn Error>> {
    if remote() {
        let company = Renamed::alone()?;
        let checkout = company.at(".").canonicalize()?;
        let home = Home::of_user()?;
        let above = "../".repeat(home.path().components().count() - 1);
        let below = format!("{above}{}", checkout.strip_prefix("/")?.display());
        let file = company.at("bin/co.toml");
        let settings = fs::read_to_string(&file)?;
        let named = settings.replacen(
            "checkout = \"company\"",
            &format!("checkout = \"{below}\""),
            1,
        );
        assert_ne!(named, settings, "the sample names no checkout");
        fs::write(&file, named)?;
        checkout.init(TRUNK);
        checkout.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
        checkout.run(&["switch", "-q", "-c", "work"]);
        checkout.run(&["commit", "-q", "--allow-empty", "-m", "the change"]);
        return Ok(company.passes(&[
            "alone::a_change_of_the_company_s_own_checkout_is_known_whatever_home_is_set",
        ])?);
    }
    let own = places().first().ok_or("the company's own repository")?;
    let checkout = own.folder(&Home::of_user()?);
    let mut env = Env::current();
    env.0.insert("HOME".into(), "/nowhere".into());
    env.0.remove(OsStr::new("CO_STORE"));
    let company = Company::new(&env, Build::at(checkout.join("build")), SystemClock);

    let branch = company.branch_in(&checkout)?;

    assert_eq!(
        (branch.repo, branch.name.as_str()),
        (own.repo.clone(), "work")
    );

    let folder = TempDir::new()?;
    let clone = folder.path().join("clone");
    checkout.run(&["clone", "-q", ".", &clone.to_string_lossy()]);
    let main = places()
        .first()
        .ok_or("the company's own repository")?
        .main
        .as_str();
    checkout.run(&["switch", "-q", main]);
    checkout.run(&["commit", "-q", "--allow-empty", "-m", "main goes on"]);
    let moved = checkout.head();
    clone.run(&["fetch", "-q", "origin", main]);
    clone.run(&["switch", "-q", "-c", "shade", "FETCH_HEAD"]);
    clone.run(&["commit", "-q", "--allow-empty", "-m", "a shade"]);
    let branch = company.branch_in(&clone)?;
    assert_eq!(branch.repo, own.repo);
    assert_eq!(branch.base.as_str(), moved, "the clone's own main is older");
    assert_eq!(
        checkout.run(&["cat-file", "-t", branch.head.as_str()]),
        "commit"
    );
    Ok(())
}

/// The suite runs this again as a program of a company on GitHub whose main branch is called `trunk`, beside another branch
/// `main`. Break: fetch or read `main` at any step.
#[test]
fn main_is_the_branch_of_origin_that_the_settings_name() -> Result<(), Box<dyn Error>> {
    if *MAIN != *TRUNK {
        return Ok(Renamed::open()?
            .passes(&["alone::main_is_the_branch_of_origin_that_the_settings_name"])?);
    }
    let folder = TempDir::new()?;
    let (origin, clone) = (folder.path().join("origin"), folder.path().join("clone"));
    origin.init(TRUNK);
    origin.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let words = [&origin, &clone].map(|place| place.display().to_string());
    origin.run(&["clone", "-q", &words[0], &words[1]]);
    let merges = |subject: &str| {
        origin.run(&["commit", "-q", "--allow-empty", "-m", subject]);
        origin.head()
    };
    let second = merges("second");

    let git = Git::new("git");
    assert_eq!(git.pin_state(&clone, &second.parse()?)?, PinState::Merged);
    let third = merges("third");
    let address = format!("https://github.com/{REPOSITORY}.git");
    clone.run(&["remote", "set-url", "origin", &address]);
    let mut env = Env::current();
    env.0.insert(NAMED.into(), origin.clone().into());
    assert_eq!(MainHead::of(&env, &clone).newest()?, third);

    clone.run(&["remote", "set-url", "origin", &words[0]]);
    origin.run(&["switch", "-q", "-c", "main"]);
    let aside = merges("aside");
    clone.run(&["fetch", "-q", "origin", "main"]);
    assert_eq!(git.pin_state(&clone, &aside.parse()?)?, PinState::Unmerged);
    assert_eq!(REPOSITORY.parse::<Repo>()?.settled_branch(), Some(TRUNK));
    Ok(())
}

/// Breaks: take the checkout's own settings where they name a repository, or where origin's main still names one: nobody
/// may have reviewed them; or ask for an `origin` that the company has not.
#[test]
fn an_update_lays_missing_settings_from_the_company_s_own_main()
-> Result<(), Box<dyn Error>> {
    // Whether the checkout's own settings leave GitHub, and whether an `origin` is there.
    for (leaves, origin) in [(false, true), (true, true), (true, false)] {
        let company = Renamed::open()?;
        let (laid, held) = (company.at("bin/co.toml"), company.at("build/company.toml"));
        let checkout = company.at(".");
        checkout.init(TRUNK);
        let reviewed = fs::read_to_string(&laid)?;
        fs::write(&held, &reviewed)?;
        checkout.commit_all("reviewed");
        if origin {
            checkout.holds_origins(TRUNK, "HEAD");
        }
        if leaves {
            company.leaves_github()?;
        }
        let own = fs::read_to_string(&laid)? + "\n# its own\n";
        fs::write(&held, &own)?;
        checkout.commit_all("its own");
        fs::remove_file(&laid)?;
        company
            .at("bin/co")
            .copy_of(env!("CARGO_BIN_EXE_co").as_ref())?;

        let home = TempDir::new()?;
        let ran = Command::new(company.at("bin/co"))
            .args(["update", "try", "no-program"])
            .env("HOME", home.path())
            .output()?;

        let said = String::from_utf8_lossy(&ran.stderr);
        let now = fs::read_to_string(&laid).ok();
        let expected = match (leaves, origin) {
            (false, _) => Some(reviewed),
            (true, false) => Some(own),
            (true, true) => {
                assert!(said.contains("git remote remove origin"), "{said}");
                None
            }
        };
        assert_eq!(now, expected, "leaves {leaves}, origin {origin}: {said}");
    }
    Ok(())
}

/// A checkout whose `origin` was added later was never told of origin's default branch. Break: leave git's words alone, which
/// name a branch that origin may not have.
#[test]
fn an_update_that_does_not_know_origin_s_main_branch_says_how_to_ask()
-> Result<(), Box<dyn Error>> {
    let company = Renamed::open()?;
    let laid = company.at("bin/co.toml");
    let checkout = company.at(".");
    checkout.init(TRUNK);
    fs::write(company.at("build/company.toml"), fs::read_to_string(&laid)?)?;
    checkout.commit_all("reviewed");
    checkout.run(&["remote", "add", "origin", "https://github.com/ada/company"]);
    fs::remove_file(&laid)?;
    company
        .at("bin/co")
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())?;

    let home = TempDir::new()?;
    let ran = Command::new(company.at("bin/co"))
        .args(["update", "try", "no-program"])
        .env("HOME", home.path())
        .output()?;

    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("git remote set-head origin -a"), "{said}");
    assert!(!laid.exists());
    Ok(())
}

/// The ref of origin's main is gone while the checkout still has its `origin`. Break: take the checkout's own settings.
#[test]
fn an_update_takes_no_settings_of_its_own_beside_an_origin_without_its_main()
-> Result<(), Box<dyn Error>> {
    let company = Renamed::open()?;
    let (laid, held) = (company.at("bin/co.toml"), company.at("build/company.toml"));
    let checkout = company.at(".");
    checkout.init(TRUNK);
    fs::write(&held, fs::read_to_string(&laid)?)?;
    checkout.commit_all("reviewed");
    checkout.run(&["remote", "add", "origin", "https://github.com/ada/company"]);
    company.leaves_github()?;
    fs::write(&held, fs::read_to_string(&laid)? + "\n# unreviewed\n")?;
    checkout.commit_all("unreviewed");
    fs::remove_file(&laid)?;
    company
        .at("bin/co")
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())?;

    let home = TempDir::new()?;
    let ran = Command::new(company.at("bin/co"))
        .args(["update", "try", "no-program"])
        .env("HOME", home.path())
        .output()?;

    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(fs::read_to_string(&laid).ok(), None, "{said}");
    assert!(said.contains("git fetch origin"), "{said}");
    Ok(())
}
