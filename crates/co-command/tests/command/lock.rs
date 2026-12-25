//! The lock of macOS that a member's commands start under, on a made-up home.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;

use co_command::lock::{LeftOpen, Lock, LockFolder, LockedPath, LockedPathError};
use co_core::Home as HomeFolder;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A home with a closed folder, two closed by the start of their name, a kept file, and one member who is locked.
struct Home {
    folder: PathBuf,
    lock: LockFolder,
    _kept: TempDir,
}

const TABLE: &str = r#"
on = true
who = { only = ["one"] }
places = ["~/keys/shut", "~/tool*"]
kept = ["~/settings.json"]
outside = ["/usr/bin/ssh"]
free_programs = ["/bin/ps"]
"#;

impl Home {
    fn open() -> Result<Home, Box<dyn Error>> {
        let kept = TempDir::new()?;
        let folder = kept.path().canonicalize()?;
        for own in ["keys/shut", "tool-a", "tool-b", "work"] {
            fs::create_dir_all(folder.join(own))?;
            fs::write(folder.join(own).join("word"), "made up")?;
        }
        fs::write(folder.join("settings.json"), "{}")?;
        let lock = LockFolder::of(&HomeFolder::at(&folder))?;
        lock.lay(&toml::from_str::<Lock>(TABLE)?)?;
        lock.sessions(["member"])?;
        Ok(Home {
            folder,
            lock,
            _kept: kept,
        })
    }

    /// What `line` prints in the home, started by the script for `session`, and whether it went well.
    #[cfg(target_os = "macos")]
    fn runs(&self, session: &str, line: &str) -> Result<(bool, String), Box<dyn Error>> {
        let done = Command::new(self.lock.script())
            .arg(line)
            .current_dir(&self.folder)
            .env("CLAUDE_CODE_HOST_SESSION_ID", session)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .output()?;
        let said = [done.stdout, done.stderr].concat();
        Ok((done.status.success(), String::from_utf8(said)?))
    }
}

/// Break: leave the places out of the profile, and each line prints the word.
#[test]
#[cfg(target_os = "macos")]
fn a_closed_place_is_not_reached_however_it_is_spelled() -> Outcome {
    let home = Home::open()?;
    for line in [
        "cat keys/shut/word",
        "a=keys; cat $a/s*/word",
        "cd keys/shut && cat word",
        "cat KEYS/SHUT/WORD",
        "ln -s keys/shut l; cat l/word",
        "ln keys/shut/word h && cat h",
        "grep -r made keys",
        "cat tool-a/word",
        "mv keys other && cat other/shut/word",
        "mv keys/shut keys/open && cat keys/open/word",
        "nohup sh -c 'cat tool-b/word' 2>&1",
    ] {
        let (_, said) = home.runs("member", line)?;
        assert!(!said.contains("made up"), "{line}: {said}");
    }
    assert_eq!(home.runs("member", "cat work/word")?, (true, "made up".to_owned()));
    Ok(())
}

/// Break: leave `kept` or the lock's folder out of the profile, and the line that writes there goes well.
#[test]
#[cfg(target_os = "macos")]
fn nothing_under_the_lock_takes_it_off() -> Outcome {
    let home = Home::open()?;
    for line in [
        "echo x >> settings.json",
        "echo x > .local/state/co/lock/off",
        "echo x > .local/state/co/lock/sessions",
        "rm .local/state/co/lock/sign",
        "mv .local/state/co/lock other",
        "mv .local other",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(!went, "{line}: {said}");
    }
    let script = home.lock.script();
    let again = format!(
        "CLAUDE_CODE_HOST_SESSION_ID=owner '{}' 'cat keys/shut/word'",
        script.display()
    );
    assert!(!home.runs("member", &again)?.0, "another id takes the lock off");
    Ok(())
}

/// Break: start each line under the lock whatever its session, and the owner's own is refused.
#[test]
#[cfg(target_os = "macos")]
fn a_session_that_is_not_locked_runs_as_without_the_lock() -> Outcome {
    let home = Home::open()?;
    for session in ["owner", ""] {
        assert_eq!(
            home.runs(session, "cat keys/shut/word")?,
            (true, "made up".to_owned()),
            "{session:?}"
        );
    }
    Ok(())
}

/// Break: leave the look at `off` out of the script, and the first line is refused.
#[test]
#[cfg(target_os = "macos")]
fn one_switch_takes_the_lock_off_and_puts_it_back() -> Outcome {
    let home = Home::open()?;
    home.lock.switch(false)?;
    assert!(home.runs("member", "cat keys/shut/word")?.0, "it is off");
    home.lock.switch(true)?;
    home.lock.switch(true)?;
    assert!(!home.runs("member", "cat keys/shut/word")?.0, "it is on again");
    Ok(())
}

/// Break: leave the look at the parts out of the script, and the line runs without the lock or says nothing of it.
#[test]
#[cfg(target_os = "macos")]
fn a_missing_part_refuses_a_locked_session_alone() -> Outcome {
    for part in ["profile.sb", "sign"] {
        let home = Home::open()?;
        fs::remove_file(home.folder.join(".local/state/co/lock").join(part))?;
        let (went, said) = home.runs("member", "echo ran")?;
        assert!(!went && said.contains(part) && !said.contains("ran\n"), "{said}");
        assert_eq!(home.runs("owner", "echo ran")?, (true, "ran\n".to_owned()));
    }
    Ok(())
}

/// Break: leave `outside` out of the profile and `ssh` starts; leave `free_programs` out and `ps` does not.
#[test]
#[cfg(target_os = "macos")]
fn a_program_that_leaves_the_lock_does_not_start_and_a_free_one_does() -> Outcome {
    let home = Home::open()?;
    let (went, said) = home.runs("member", "ssh -V")?;
    assert!(!went && said.contains("not permitted"), "{said}");
    let (went, said) = home.runs("member", "/bin/ps -p $$ -o pid=")?;
    assert!(went, "{said}");
    Ok(())
}

#[test]
fn a_path_the_lock_would_misread_is_refused() {
    let read = |text: &str| text.parse::<LockedPath>();
    for loose in ["~/", "/", "~/*", "~/a/../b", "~/a//b", "~/a*b", "~/a/"] {
        assert_eq!(read(loose), Err(LockedPathError::Loose(loose.to_owned())));
    }
    assert_eq!(read("a"), Err(LockedPathError::Relative("a".to_owned())));
    assert_eq!(read("~/a\")"), Err(LockedPathError::Misread("~/a\")".to_owned())));
    assert!(read("/Applications/A Browser.app").is_ok() && read("~/tool*").is_ok());
}

/// Break: count no names, and the place whose file reads by its second name is locked as if that closed it.
#[test]
fn a_place_that_is_not_there_or_has_a_second_name_is_left_open_and_told() -> Outcome {
    let home = Home::open()?;
    fs::hard_link(home.folder.join("tool-b/word"), home.folder.join("work/second"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/gone".parse()?);

    let (stands, open) = lock.standing(&home.folder)?;

    assert_eq!(stands.places, ["~/keys/shut".parse()?]);
    let tool = LeftOpen::SecondName {
        place: "~/tool*".parse()?,
        file: home.folder.join("tool-b/word"),
    };
    assert_eq!(open, [tool, LeftOpen::Missing("~/gone".parse()?)]);
    Ok(())
}

/// Break: compare the texts alone, or lay with the switch left as it is.
#[test]
fn a_part_that_is_changed_missing_or_can_t_be_run_is_named_and_a_lay_mends_it() -> Outcome {
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    assert!(home.lock.unlike(&lock)?.is_empty());
    let parts = home.folder.join(".local/state/co/lock");
    fs::write(parts.join("profile.sb"), "(version 1)")?;
    fs::remove_file(parts.join("sign"))?;
    fs::set_permissions(parts.join("run"), fs::Permissions::from_mode(0o600))?;
    assert_eq!(
        home.lock.unlike(&lock)?,
        ["profile.sb", "sign", "run"].map(|part| parts.join(part))
    );

    lock.on = false;
    home.lock.lay(&lock)?;

    assert!(home.lock.unlike(&lock)?.is_empty());
    assert!(parts.join("off").exists(), "the table says it is off");
    Ok(())
}

#[test]
fn a_member_is_locked_by_name_or_with_all_but_some() -> Outcome {
    let all = TABLE.replace("only", "all-but");
    let (only, but): (Lock, Lock) = (toml::from_str(TABLE)?, toml::from_str(&all)?);
    assert!(only.who.holds("one") && !only.who.holds("two"));
    assert!(!but.who.holds("one") && but.who.holds("two"));
    Ok(())
}
