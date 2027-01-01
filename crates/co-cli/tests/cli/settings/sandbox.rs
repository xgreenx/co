//! Who a process in a sandbox is, and what the lock does for one outside: `co` takes a process in a sandbox for a locked one.

use super::*;

/// Breaks: take a sandboxed process for a terminal where no session names it; or for the lead whom its environment names.
#[cfg(target_os = "macos")]
#[test]
fn a_sandboxed_process_that_no_session_names_is_neither_a_terminal_nor_a_lead() -> Outcome
{
    let (home, installed) = shut_place()?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let hire = hired(
        "2026-12-17T09:00:00+00:00",
        "local_team-lead",
        "team-lead",
        "team-lead",
    );
    fs::write(staff.join("events.jsonl"), hire + "\n")?;
    let check = |mut co: Command, lead: bool| -> Result<_, Box<dyn Error>> {
        co.args(["lock", "check", "--paths"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks.path())
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove(HOST_SESSION);
        if lead {
            co.env(HOST_SESSION, "local_team-lead");
        }
        let ran = co.output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };
    for lead in [false, true] {
        let (code, said) = check(Command::new(installed.program()?), lead)?;
        assert!(
            code == Some(3) && said.contains("out leads out of it"),
            "{lead}, {code:?}: {said}"
        );

        let mut held = Command::new("/usr/bin/sandbox-exec");
        held.args(["-p", "(version 1)(allow default)"])
            .arg(installed.program()?);
        let (code, said) = check(held, lead)?;
        assert!(
            code == Some(1)
                && said.contains("ask a team lead to run it")
                && !said.contains("shut"),
            "{lead}, {code:?}: {said}"
        );
    }
    Ok(())
}

/// A home whose place `~/shut` a link leads out of, and a company whose lock closes that place.
fn shut_place() -> Result<(TempDir, Installed), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    symlink("/", shut.join("out"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    Ok((home, installed))
}

/// Breaks: take a store that is there and does not open for none; or refuse where none stands yet.
#[test]
fn a_store_that_does_not_open_leaves_nobody_a_terminal() -> Outcome {
    let (home, installed) = shut_place()?;
    let folder = tempfile::tempdir()?;
    let [unopened, missing] = ["round", "missing"].map(|name| folder.path().join(name));
    symlink("round", &unopened)?;
    let check = |tasks: &Path| -> Result<_, Box<dyn Error>> {
        let ran = installed
            .typed()?
            .args(["lock", "check", "--paths"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks)
            .output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };

    let (code, said) = check(&unopened)?;
    let refused = said.contains("cannot tell who runs as a member")
        && said.contains(&unopened.display().to_string())
        && !said.contains("shut");
    assert!(code == Some(1) && refused, "{code:?}: {said}");

    let (code, said) = check(&missing)?;
    assert!(
        code == Some(3) && said.contains("out leads out of it"),
        "{code:?}: {said}"
    );
    Ok(())
}

/// Breaks: count what the walk found in the members' work folders with the rest; look at none of it for a second name;
/// print a path to say how many; or call all well where no walk looked, where it was long ago, or where it looked for
/// other places.
#[test]
fn the_lock_s_check_counts_what_the_walk_found_at_any_depth() -> Outcome {
    let home = tempfile::tempdir()?;
    let folder = home.path().canonicalize()?;
    let installed = Installed::with(&settings("office"))?;
    let main = installed.0.path().canonicalize()?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/all/**/secret\", \"~/office-work/**/secret\"]\n";
    for (file, text) in [
        (main.join("build/shell.toml"), table),
        (folder.join("all/a/b/secret"), "made up"),
        (folder.join("office-work/one/clone/secret"), "made up"),
        (folder.join("office-work/two/clone/secret"), "made up"),
        (folder.join("tasks/kept"), ""),
    ] {
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, text)?;
    }
    Origin::git(&main, &["init", "--quiet"])?;
    let tasks = folder.join("tasks");
    let state = Home::at(&folder).state_dir(&StoreId::of(&tasks)?);
    fs::create_dir_all(&state)?;
    let (all, work) = ("~/all/**/secret", "~/office-work/**/secret");
    let walk = |places: &[&str], began: Timestamp| -> Outcome {
        let places = places.iter().map(|place| place.parse());
        let places: Vec<LockedPath> = places.collect::<Result<_, _>>()?;
        Ok(Walk::of(&places, &folder, &state, began)?.save(&state)?)
    };
    let check = || -> Result<(Option<i32>, String), Box<dyn Error>> {
        let mut co = installed.typed()?;
        co.args(["lock", "check", "--paths"])
            .env("HOME", &folder)
            .env("CO_STORE", &tasks);
        let ran = co.output()?;
        Ok((
            ran.status.code(),
            String::from_utf8([ran.stdout, ran.stderr].concat())?,
        ))
    };
    let unsought = |count: u32| {
        format!(
            "{count} of the places at any depth: no walk of the last two hours looked for them, so nobody knows what \
             reads there; the daemon walks each hour\n"
        )
    };
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(2)), "{said}");
    let now = Timestamp::now();
    walk(&[all, work], now - SignedDuration::from_hours(3))?;
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(2)), "{said}");
    walk(&[all], now)?;
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(1)), "{said}");

    walk(&[all, work], now)?;
    let count = format!(
        "3 closed at any depth, by the walk at {}; 2 of them in members' work folders\n",
        now.strftime("%H:%M UTC")
    );
    let (_, said) = check()?;
    let none = format!("{count}nothing in the closed places reads under the lock\n");
    assert!(said.starts_with(&none), "{said}");

    fs::hard_link(folder.join("all/a/b/secret"), folder.join("copy"))?;
    let (code, said) = check()?;
    assert!(
        code == Some(3)
            && said.contains("secret has a second name")
            && said.contains(&count),
        "{code:?}: {said}"
    );
    Ok(())
}

/// Breaks, each in turn: let every member look; let none; name a place to a member as the lock is laid or switched on, or to
/// a lead who did not ask for the paths.
#[test]
fn the_look_names_places_to_a_lead_and_a_count_to_the_others() -> Outcome {
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    symlink("/", shut.join("out"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\nkept = [\"~/kept\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    fs::create_dir(home.path().join("kept"))?;
    fs::write(home.path().join("kept/word"), "made up")?;
    fs::hard_link(home.path().join("kept/word"), home.path().join("copy"))?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let roles = ["developer", "team-lead", "manager"];
    let hires = roles.map(|role| {
        hired(
            "2026-12-17T09:00:00+00:00",
            &format!("local_{role}"),
            role,
            role,
        )
    });
    fs::write(staff.join("events.jsonl"), hires.join("\n") + "\n")?;
    let co =
        |who: &str, args: &[&str]| -> Result<(Option<i32>, String), Box<dyn Error>> {
            let ran = Command::new(installed.program()?)
                .args(args)
                .env("HOME", home.path())
                .env("CO_STORE", tasks.path())
                .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{who}"))
                .output()?;
            let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
            Ok((ran.status.code(), said))
        };
    let named = |said: &str| said.contains("out leads out of it");
    let lay = ["settings", "lay", "--lock"];

    for lead in ["team-lead", "manager"] {
        let (code, said) = co(lead, &["lock", "check", "--paths"])?;
        assert!(
            code == Some(3) && named(&said) && said.contains("kept/word: has a name"),
            "{lead}, {code:?}: {said}"
        );
        let (code, said) = co(lead, &["lock", "check"])?;
        assert!(
            code == Some(3)
                && said.contains("1 way into closed places")
                && said.contains("have a name outside those places: 1\n")
                && !said.contains(&*home.path().to_string_lossy()),
            "{lead}, {code:?}: {said}"
        );
        assert_eq!(co(lead, &["lock", "off", "--paths"])?.0, Some(1), "{lead}");
        assert!(
            named(&co(lead, &["lock", "on"])?.1) && named(&co(lead, &lay)?.1),
            "{lead}"
        );
    }
    for other in ["developer", "nobody"] {
        let (code, said) = co(other, &["lock", "check"])?;
        let refused =
            said.contains("ask a team lead to run it") && !said.contains("shut");
        assert!(code == Some(1) && refused, "{other}, {code:?}: {said}");
        for args in [&["lock", "on"][..], &lay] {
            let said = co(other, args)?.1;
            let counted =
                said.contains("1 way into closed places") && !said.contains("shut");
            assert!(counted, "{other}, {args:?}: {said}");
        }
    }
    Ok(())
}

/// The place holds a folder that nobody may list, so whatever goes through it fails. Breaks: lay the lock without its
/// switch, compare nothing in `settings check` or go through the places there, call a place without a rule nothing wrong, pass
/// over rules that do not read, leave out a place that is not there, or refuse a session that nobody knows once all is laid.
#[test]
fn the_lock_of_the_table_is_laid_compared_and_switched_in_the_home_alone() -> Outcome {
    let checkout = Checkout::open()?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\", \"~/gone\"]\n";
    fs::write(checkout.0.path().join("build/shell.toml"), table)?;
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join("shut"))?;
    let installed = Installed::with(&settings("office"))?;
    let co = |args: &[&str],
              root: Option<&Path>|
     -> Result<(String, String), Box<dyn Error>> {
        let ran = installed
            .typed()?
            .args(args)
            .args(root)
            .env("HOME", home.path())
            .output()?;
        Ok((
            String::from_utf8(ran.stdout)?,
            String::from_utf8(ran.stderr)?,
        ))
    };
    let root = Some(checkout.0.path());
    let parts = home.path().canonicalize()?.join(".local/state/co/lock");
    let differs = "it is not as co lays it";
    assert_eq!(
        co(&["settings", "check"], root)?.0.matches(differs).count(),
        5
    );

    let (script, open) = co(&["settings", "lay", "--lock"], root)?;

    assert_eq!(
        script,
        format!("{}\n", parts.join("run").display()),
        "{open}"
    );
    assert_eq!(
        open,
        "co settings lay: ~/gone is not there\nco settings lay: a list of sessions is missing, so a member may not be under the lock meant for it: co's daemon writes it within a minute\n"
    );
    let said = co(&["settings", "check"], root)?.0;
    assert!(
        said.contains("- .claude/settings.json: ~/shut is in `places` of the lock")
            && said.contains("\"Read(~/shut/**)\"")
            && !said.contains(differs)
            && said.contains("the lock: ~/gone is not there"),
        "{said}"
    );
    let rules = checkout.0.path().join(".claude/settings.json");
    let bare = fs::read_to_string(&rules)?;
    let unlisted = r#"{"permissions": {"deny": "Read(~/shut/**)"},"#;
    fs::write(&rules, bare.replacen('{', unlisted, 1))?;
    let said = co(&["settings", "check"], root)?.0;
    assert!(
        said.contains("- .claude/settings.json: invalid type: string"),
        "{said}"
    );
    let ruled = r#"{"permissions": {"deny": ["Read(~/shut/**)", "Read(~/gone)"]},"#;
    fs::write(&rules, bare.replacen('{', ruled, 1))?;
    symlink("/", home.path().join("shut/out"))?;
    let run = |args: &[&str], root: Option<&Path>| {
        let mut run = installed.typed()?;
        run.args(args).args(root).env("HOME", home.path());
        Ok::<_, Box<dyn Error>>(run.output()?)
    };
    let laid = run(&["settings", "lay", "--lock"], root)?;
    let said = String::from_utf8(laid.stderr)?;
    assert!(
        laid.status.code() == Some(1) && said.contains("leads out of it"),
        "{said}"
    );
    // No main checkout tells whose this session is.
    let laid = installed
        .typed()?
        .args(["settings", "lay", "--lock"])
        .args(root)
        .env("HOME", home.path())
        .env(HOST_SESSION, "local_somebody")
        .output()?;
    let said = String::from_utf8(laid.stderr)?;
    assert!(
        laid.status.code() == Some(1)
            && said.contains("1 way into closed places")
            && !said.contains("leads out of it")
            && !said.contains("\nco: "),
        "{said}"
    );
    let nobodys = home.path().join("shut/nobodys");
    fs::create_dir(&nobodys)?;
    fs::set_permissions(&nobodys, fs::Permissions::from_mode(0o000))?;
    let said = co(&["settings", "check"], root)?.0;
    fs::set_permissions(&nobodys, fs::Permissions::from_mode(0o700))?;
    assert!(
        said.contains("the lock: ~/gone is not there")
            && !said.contains("~/shut")
            && !said.contains("the lock is not checked"),
        "{said}"
    );
    let profile = fs::read_to_string(parts.join("profile.sb"))?;
    assert!(
        profile.contains("/shut\")") && profile.contains("/gone\")"),
        "{profile}"
    );
    for (turn, off) in [("off", true), ("on", false)] {
        co(&["lock", turn], None)?;
        assert_eq!(parts.join("off").exists(), off, "co lock {turn}");
        assert_eq!(
            co(&["settings", "check"], root)?.0.contains("switched off"),
            off
        );
    }
    fs::remove_dir_all(home.path().join("shut"))?;
    let gone = "~/shut stood there and is gone";
    let checked = run(&["settings", "check"], root)?;
    assert!(String::from_utf8(checked.stdout)?.contains(gone));
    let laid = run(&["settings", "lay", "--lock"], root)?;
    assert!(
        laid.status.code() == Some(1) && String::from_utf8(laid.stderr)?.contains(gone)
    );
    Ok(())
}

/// Breaks: go through the places without a word of a second name or of a link that leads out; leave the lock off where one
/// is found; or go through them with nothing said where none is.
#[test]
fn what_the_lock_leaves_open_is_printed_by_its_check_and_as_it_is_switched_on() -> Outcome
{
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    fs::write(shut.join("word"), "made up")?;
    let installed = Installed::with(&settings("office"))?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    fs::write(build.join("shell.toml"), table)?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let co = |act: &str| -> Result<(Option<i32>, String), Box<dyn Error>> {
        let ran = installed
            .typed()?
            .arg("lock")
            .args(act.split(' '))
            .env("HOME", home.path())
            .output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };
    let (code, said) = co("check")?;
    let none = "nothing in the closed places reads under the lock\n";
    assert!(said.starts_with(none), "{said}");
    // The jobs of the Mac that the tests run on are counted too.
    assert!(cfg!(target_os = "macos") || code == Some(0), "{said}");

    fs::hard_link(shut.join("word"), home.path().join("copy"))?;
    symlink("/", shut.join("out"))?;
    let found = |said: &str| {
        said.contains("word has a second name") && said.contains("out leads out of it")
    };
    let (code, said) = co("check --paths")?;
    assert!(code == Some(3) && found(&said), "{code:?}: {said}");
    co("off")?;
    let (code, said) = co("on")?;
    assert!(code == Some(0) && found(&said), "{code:?}: {said}");
    assert!(!home.path().join(".local/state/co/lock/off").exists());
    Ok(())
}

/// The lay that changes the lock names each member with a command from before, by its first word, and what the app started
/// apart from it; the next one, which changes nothing, tells of what began before that change alone. Breaks: tell of every
/// child of a session as a command; tell of one that began after; print a value; leave out the member's name; or take the
/// time of the last lay for that of the last change.
#[test]
fn a_lay_names_the_members_whose_commands_began_before_it() -> Outcome {
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join("shut"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    // This table opens nothing for a program, so what starts them is not read.
    fs::write(build.join("harness.toml"), "no table")?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let hires = ["cook", "waiter"].map(|name| {
        hired(
            "2026-12-17T09:00:00+00:00",
            &format!("local_{name}"),
            name,
            "developer",
        )
    });
    fs::write(staff.join("events.jsonl"), hires.join("\n") + "\n")?;
    let sessions = home.path().join(".claude/sessions");
    fs::create_dir_all(&sessions)?;

    // A session starts each line it reads as a program of its own: a command with Claude Code's settings, a helper without.
    let seat = |name: &str| -> Result<Seated, Box<dyn Error>> {
        let mut claude = Command::new("/bin/bash")
            .args([
                "-c",
                "while read -r line; do /bin/bash -c \"$line\" & done; wait",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let pid = Pid(i32::try_from(claude.id())?);
        let record = SessionRecord {
            pid: Some(pid.0),
            proc_start: Some(pid.read().ok_or("no process")?.start().started),
            host_session_id: Some(format!("local_{name}")),
            ..SessionRecord::default()
        };
        fs::write(
            sessions.join(format!("{}.json", pid.0)),
            serde_json::to_string(&record)?,
        )?;
        let lines = claude.stdin.take().ok_or("no input")?;
        let told = BufReader::new(claude.stdout.take().ok_or("no output")?);
        Ok(Seated {
            claude,
            lines,
            told,
        })
    };
    let (mut cook, waiter) = (seat("cook")?, seat("waiter")?);
    let command = |own: &str| {
        format!(
            "source /nowhere/shell-snapshots/a.sh 2>/dev/null; eval '{own}; echo runs; sleep 60; :'"
        )
    };
    let helper = "echo runs; sleep 61; :";
    let secret = command("KEY=made-up");
    for line in [helper, &secret] {
        cook.starts(line)?;
    }
    let lay = |who: Option<&str>| -> Result<String, Box<dyn Error>> {
        let mut co = installed.typed()?;
        co.args(["settings", "lay", "--lock"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks.path());
        if let Some(who) = who {
            co.env(HOST_SESSION, who);
        }
        Ok(String::from_utf8(co.output()?.stderr)?)
    };

    let first = lay(None)?;
    assert!(first.contains("- cook: `KEY` since 20"), "{first}");
    assert!(first.contains("a plugin started (bash)"), "{first}");
    assert!(
        !first.contains("waiter") && !first.contains("made-up"),
        "{first}"
    );
    let counted = lay(Some("local_waiter"))?;
    assert!(
        counted.contains("commands of 1 members") && !counted.contains("KEY"),
        "{counted}"
    );

    // A start is told in full seconds, and on Linux up to two too early: `later` waits until one reads as after the lock.
    let laid = Timestamp::now().as_second();
    loop {
        let mut probe = Command::new("/bin/sleep").arg("0.1").spawn()?;
        let read = Pid(i32::try_from(probe.id())?).read();
        probe.wait()?;
        if read.ok_or("no process")?.since > laid {
            break;
        }
    }
    let later = command("later");
    cook.starts(&later)?;
    let same = lay(None)?;
    assert!(
        same.contains("`KEY`") && !same.contains("`later`"),
        "{same}"
    );
    fs::write(build.join("shell.toml"), table.replace("~/shut", "~/else"))?;
    let changed = lay(None)?;
    assert!(
        changed.contains("`KEY`") && changed.contains("`later`"),
        "{changed}"
    );
    drop((cook, waiter));
    let none = lay(None)?;
    assert!(
        !none.contains("began before") && !none.contains("older too"),
        "{none}"
    );
    Ok(())
}

/// What stands for a session's claude, and where it reads what to start.
struct Seated {
    claude: Child,
    lines: ChildStdin,
    /// Where each of them says that it runs.
    told: BufReader<ChildStdout>,
}

impl Seated {
    /// Starts `line`, which runs once this returns.
    fn starts(&mut self, line: &str) -> Outcome {
        writeln!(self.lines, "{line}")?;
        let mut said = String::new();
        self.told.read_line(&mut said)?;
        assert_eq!(said, "runs\n", "{line}");
        Ok(())
    }
}

impl Drop for Seated {
    fn drop(&mut self) {
        // It leads a group of its own, which holds all it started.
        killpg(
            unistd::Pid::from_raw(self.claude.id().cast_signed()),
            Signal::SIGKILL,
        )
        .ok();
        drop(self.claude.wait());
    }
}
