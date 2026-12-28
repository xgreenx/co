//! The main branch of a company without a repository on GitHub.

use std::{
    error::Error,
    fs,
    process::Command,
};

use co_cli::main_head::MainHead;
use co_command::git::GitShimError;
use co_core::{
    Env,
    company::remote,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
};
use co_github::{
    Git,
    GitReads as _,
    PinState,
};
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
    main.init("main");
    main.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = main.head();
    main.run(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = main.head();
    main.run(&["remote", "add", "origin", "/nowhere"]);
    main.run(&["update-ref", "refs/remotes/origin/main", &first]);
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
        checkout.init("main");
        let reviewed = fs::read_to_string(&laid)?;
        fs::write(&held, &reviewed)?;
        checkout.commit_all("reviewed");
        if origin {
            checkout.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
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

/// The ref of origin's main is gone while the checkout still has its `origin`. Break: take the checkout's own settings.
#[test]
fn an_update_takes_no_settings_of_its_own_beside_an_origin_without_its_main()
-> Result<(), Box<dyn Error>> {
    let company = Renamed::open()?;
    let (laid, held) = (company.at("bin/co.toml"), company.at("build/company.toml"));
    let checkout = company.at(".");
    checkout.init("main");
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
