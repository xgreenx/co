//! The copies that a run goes over, as whoever starts it hands them over.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    num::NonZeroUsize,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command as Process,
    slice,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Build,
    Clock as _,
    Sha,
    System,
    SystemClock,
};
use co_fixtures::{
    Program as _,
    TELLS_LEVEL,
    github::Repo as _,
    level_behind,
};
use co_run::{
    Copies,
    KeptBuild,
    Lane,
    Lanes,
    Line,
    Places,
    RunsError,
    State,
    What,
};
use co_sys::{
    Behind,
    FileLock,
};
use flate2::{
    Compression,
    write::GzEncoder,
};

use super::{
    End,
    FileStop,
    Machine,
    Starts,
    Told,
    away::Outcome,
};

impl Machine {
    /// One whose runs of `acme/tool` go over a copy, with its lanes.
    fn copying() -> Outcome<(Machine, Lanes)> {
        let machine = Machine::new();
        fs::write(
            machine.path("lanes.toml"),
            "programs = [\"sh\"]\n\n[repo.\"acme/tool\"]\ncopy = true\n",
        )?;
        let lanes = Lanes::of(&Build::at(machine.folder.path()))?;
        Ok((machine, lanes))
    }

    /// Has `what` run over one of `copies` to its end, which has to be a pass.
    fn passes(&self, what: What, copies: Copies) -> Outcome {
        assert_eq!(self.ends(what, copies)?, State::Ended(End::Passed));
        Ok(())
    }

    fn ends(&self, what: What, copies: Copies) -> Outcome<State> {
        let place = self.runs.add(what, SystemClock.now().into())?;
        let id = place.id();
        let (mut turn, _log) = place.taken(&self.runs)?;
        let (stop, news) = (
            FileStop(self.folder.path().into()),
            Told(self.folder.path().into()),
        );
        let places = Places {
            main: NonZeroUsize::MIN,
            away: NonZeroUsize::MIN,
        };
        assert!(turn.wait(places, &stop, &news, &SystemClock)?);
        turn.run(
            Starts::Copy(Box::new(copies)),
            &crate::without_copies(self.folder.path()),
            &SystemClock,
        )?;
        Ok(self.runs.one(id)?.state)
    }
}

/// Breaks: lay no program where the run of a commit looks for it; leave it there; or give one to a run over the lane's copy.
#[test]
fn a_run_of_a_commit_alone_finds_the_program_that_goes_with_it() -> Outcome {
    let (queue, lanes) = Machine::copying()?;
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(b"#!/bin/sh\necho carried\n")?;
    let packed: &'static [u8] = Vec::leak(packed.finish()?);
    let commit: Sha = queue.clone().commit_all("a change").parse()?;
    let said = queue.path("said");
    let script = format!(
        "${{CARRIED:-echo none}} >> '{0}'; echo \"${{CARRIED-}}\" > '{0}.at'",
        said.display()
    );
    for (of_commit, says) in [(true, "carried\n"), (false, "none\n")] {
        let what = What {
            repo: Some("acme/tool".parse()?),
            commit: Some(commit.clone()),
            of_commit,
            lane: Lane::Main,
            ..queue.what(&["sh", "-c", &script])
        };
        let copies = lanes
            .copies(&"acme/tool".parse()?, Lane::Main, &queue.runs)
            .ok_or("no copies")?
            .carrying("CARRIED", packed);
        queue.passes(what, copies)?;
        assert_eq!(fs::read_to_string(&said)?, says);
        let at = fs::read_to_string(queue.path("said.at"))?;
        assert!(!fs::exists(at.trim())?, "{at}");
        fs::remove_file(&said)?;
    }
    Ok(())
}

/// Breaks: let the C build scripts of a run of a commit ask Xcode for the oldest macOS; name another than its own rustc does; have
/// that rustc fetch a toolchain before the run begins; or name it to a run that takes its caller's environment.
#[test]
fn a_run_of_a_commit_builds_for_the_macos_that_its_rustc_names() -> Outcome {
    let (queue, lanes) = Machine::copying()?;
    let programs = queue.path("programs");
    fs::create_dir(&programs)?;
    let rustc = programs.join("rustc");
    let answers = "[ \"$RUSTUP_AUTO_INSTALL $*\" = '0 --print deployment-target' ] && echo MACOSX_DEPLOYMENT_TARGET=12.3";
    fs::write(&rustc, format!("#!/bin/sh\n{answers}\n"))?;
    fs::set_permissions(&rustc, Permissions::from_mode(0o755))?;
    let commit: Sha = queue.clone().commit_all("a change").parse()?;
    let said = queue.path("said");
    let script = format!(
        "echo \"${{MACOSX_DEPLOYMENT_TARGET-none}}\" > '{}'",
        said.display()
    );
    let named = if cfg!(target_os = "macos") {
        "12.3\n"
    } else {
        "none\n"
    };
    for (of_commit, says) in [(true, named), (false, "none\n")] {
        let what = What {
            repo: Some("acme/tool".parse()?),
            commit: Some(commit.clone()),
            of_commit,
            lane: Lane::Main,
            ..queue.what(&["sh", "-c", &script])
        };
        let mut copies = lanes
            .copies(&"acme/tool".parse()?, Lane::Main, &queue.runs)
            .ok_or("no copies")?;
        if of_commit {
            copies =
                copies.standing_alone(queue.path("home"), vec![programs.clone()], vec![]);
        }
        queue.passes(what, copies)?;
        assert_eq!(fs::read_to_string(&said)?, says);
    }
    Ok(())
}

/// Breaks: leave the copy of a commit's run that was cut off; take one from a run that goes on, or from the lane's other
/// runs; leave what a removal that was cut off had renamed; leave others for one that does not go; or leave one that is closed
/// itself, to a look or to a new name, or that has a closed folder in it.
#[test]
fn the_copy_of_a_commit_s_run_goes_once_its_run_is_gone() -> Outcome {
    let queue = Machine::new();
    let what = What {
        of_commit: true,
        lane: Lane::Main,
        ..queue.what(&["true"])
    };
    let laid = |name: &str| -> Outcome<PathBuf> {
        let output = queue.path("copies").join(name).join("target");
        fs::create_dir_all(&output)?;
        fs::write(output.join("built"), "")?;
        Ok(output)
    };
    let place = queue.runs.add(what, SystemClock.now().into())?;
    let (mut turn, _log) = place.taken(&queue.runs)?;
    let stop = FileStop(queue.folder.path().into());
    let news = Told(queue.folder.path().into());
    let places = Places {
        main: NonZeroUsize::MIN,
        away: NonZeroUsize::MIN,
    };
    assert!(turn.wait(places, &stop, &news, &SystemClock)?);
    let (used, others) = (laid("main-commit")?, laid("main")?);
    let (left, renamed) = (laid("short-commit")?, laid("left-1-short-commit")?);
    let folder = |output: &PathBuf| output.parent().map(PathBuf::from);
    let shut = [(laid("read-commit")?, 0o500), (left, 0o000)];
    let gone = Vec::from_iter(shut.iter().filter_map(|(output, _)| folder(output)));
    for (copy, (_, mode)) in gone.iter().zip(&shut) {
        fs::set_permissions(copy, Permissions::from_mode(*mode))?;
    }
    fs::set_permissions(&renamed, Permissions::from_mode(0o000))?;
    assert_eq!(queue.runs.clear_left_copies()?, gone);
    assert!(used.exists() && others.exists());
    assert!(!renamed.exists() && gone.iter().all(|copy| !copy.exists()));
    // Its process dies: nobody writes an end.
    drop(turn);
    let stays = queue.path("copies").join("left-1-away-commit");
    fs::write(queue.path("copies").join("away-commit"), "no folder")?;
    let refused = queue.runs.clear_left_copies();
    assert!(matches!(refused, Err(RunsError::Io { path, .. }) if path == stays));
    assert!(!used.exists() && others.exists());
    fs::remove_file(&stays)?;
    let names = fs::read_dir(queue.path("copies"))?.count();
    assert_eq!(names, 1, "only the lane's own copy stays");
    assert!(queue.runs.clear_left_copies()?.is_empty());
    Ok(())
}

/// Break: start a run beside the builds that somebody waits for, over a copy or in its clone.
#[test]
fn a_run_goes_behind_the_build_that_somebody_waits_for() -> Outcome {
    let (queue, lanes) = Machine::copying()?;
    queue.clone().commit_all("a change");
    let said = queue.path("said");
    let script = format!("{TELLS_LEVEL} > '{}'", said.display());
    let what = What {
        repo: Some("acme/tool".parse()?),
        ..queue.what(&["sh", "-c", &script])
    };
    let copies = lanes
        .copies(&"acme/tool".parse()?, Lane::Main, &queue.runs)
        .ok_or("no copies")?;
    queue.passes(what, copies)?;
    let level = level_behind(Behind::Awaited.words());
    assert_eq!(fs::read_to_string(&said)?.trim(), level);
    fs::remove_file(&said)?;
    let in_the_clone = queue.add(queue.what(&["sh", "-c", &script]));
    assert_eq!(queue.ended(in_the_clone), State::Ended(End::Passed));
    assert_eq!(fs::read_to_string(&said)?.trim(), level, "in the clone");
    Ok(())
}

/// Break: let a run beside the first of its lane take as much of the processor as that one.
#[test]
fn a_run_beside_the_first_of_its_lane_goes_behind_it() -> Outcome {
    let queue = Machine::new();
    let said = queue.path("said");
    let script = format!("{TELLS_LEVEL} > '{}'", said.display());
    let first = queue.add_of_two(queue.apart("first"));
    queue.started("first");
    let beside = queue.add_of_two(What {
        command: ["sh", "-c", &script].map(str::to_owned).into(),
        ..queue.apart("beside")
    });
    let ended_beside = queue.ended(beside);
    // It has to end before anything here fails: the test ends only once each of its runs has.
    queue.go("first");
    assert_eq!(queue.ended(first), State::Ended(End::Passed));
    assert_eq!(ended_beside, State::Ended(End::Passed));
    let behind = [Behind::Awaited.words(), &["nice", "-n", "10"]].concat();
    assert_eq!(fs::read_to_string(&said)?.trim(), level_behind(&behind));
    Ok(())
}

/// Runs of commits of one repository, each for a line of work, that tell what they find and leave something in every place.
struct OfLines {
    queue: Machine,
    lanes: Lanes,
}

impl OfLines {
    /// What each run does: tells which file it reads, what the build output, the packages and the settings above it hold, and
    /// the time of a file; then it leaves a word of its own in each.
    const SCRIPT: &str = r#"cd "$(dirname "$0")" 2>/dev/null; at=../../..
        echo "$(cat code), $(cat $at/target/built 2>/dev/null), $(cat $at/cargo/registry/crate 2>/dev/null), $(ls $at/cargo/config.toml $at/Cargo.toml $at/files/.cargo 2>/dev/null | wc -l | tr -d ' '), $(ls -l same | cut -c1-10)" >> "$1"
        ls -i same >> "$1.same"
        mkdir -p $at/target $at/cargo/registry $at/files/.cargo
        cat code >> $at/target/built; cat code > $at/cargo/registry/crate
        echo left > $at/cargo/config.toml; echo left > $at/Cargo.toml; echo left > $at/files/.cargo/config.toml
        echo changed > code; echo more > more"#;

    fn new() -> Outcome<OfLines> {
        let (queue, lanes) = Machine::copying()?;
        Ok(OfLines { queue, lanes })
    }

    /// A commit whose file `code` holds `code`.
    fn commit(&self, code: &str) -> Outcome<Sha> {
        let clone = self.queue.clone();
        fs::write(clone.join("same"), "same")?;
        fs::write(clone.join("code"), code)?;
        Ok(clone.commit_all(code).trim().parse()?)
    }

    /// What the run of `commit` for `line` says of what it found.
    fn finds(&self, commit: &Sha, line: Option<Line>) -> Outcome<String> {
        let said = self.queue.path("said");
        let words = ["sh", "-c", OfLines::SCRIPT, "sh", &said.to_string_lossy()];
        let what = What {
            repo: Some("acme/tool".parse()?),
            commit: Some(commit.clone()),
            of_commit: true,
            line,
            lane: Lane::Short,
            ..self.queue.what(&words)
        };
        let copies = self
            .lanes
            .copies(&"acme/tool".parse()?, Lane::Short, &self.queue.runs)
            .ok_or("no copies")?;
        self.queue.passes(what, copies)?;
        let all = fs::read_to_string(&said)?;
        Ok(all.lines().last().ok_or("it said nothing")?.to_owned())
    }

    /// The lanes of a company whose disk is always short.
    fn short_of_room(&self) -> Outcome<Lanes> {
        let file = self.queue.path("lanes.toml");
        let settings = fs::read_to_string(&file)?;
        let room = "[copies.room]\nleast_gb = 1000000\n";
        fs::write(&file, format!("{settings}\n{room}"))?;
        Ok(Lanes::of(&Build::at(self.queue.folder.path()))?)
    }

    fn kept(&self, line: &str) -> PathBuf {
        let rests = "copies/kept-commit/short/acme/tool";
        self.queue.path(rests).join(line)
    }
}

/// Breaks: empty the folder before a run or after it; begin a request's from nothing where main has one; hand a request what
/// another compiled; leave settings, files or changes of the run before; or write a file again that is the same.
#[test]
fn a_run_of_a_commit_finds_what_the_one_before_on_the_same_work_compiled() -> Outcome {
    let runs = OfLines::new()?;
    let (first, second) = (runs.commit("one ")?, runs.commit("two ")?);
    let (main, request) = (Some(Line::Main), Some(Line::Request(7)));
    let rest = "0, -rw-r--r--";
    assert_eq!(runs.finds(&first, main)?, format!("one , , , {rest}"));
    let found = runs.finds(&second, request)?;
    assert_eq!(found, format!("two , one , one , {rest}"));
    // The older commit after the newer one.
    let found = runs.finds(&first, request)?;
    assert_eq!(found, format!("one , one two , two , {rest}"));
    let found = runs.finds(&second, Some(Line::Request(8)))?;
    assert_eq!(
        found,
        format!("two , one , one , {rest}"),
        "of main's alone"
    );
    let found = runs.finds(&second, Some(Line::Other))?;
    assert_eq!(found, format!("two , one , one , {rest}"));
    let found = runs.finds(&second, None)?;
    assert_eq!(found, format!("two , , , {rest}"));
    let found = runs.finds(&first, main)?;
    assert_eq!(
        found,
        format!("one , one , one , {rest}"),
        "nothing of a request's"
    );
    let same = fs::read_to_string(runs.queue.path("said.same"))?;
    let same: Vec<&str> = same.lines().collect();
    assert_eq!(same[1], same[2], "the file is the one of the run before");
    let rest = ["trunk", "r7", "r8", "other"].map(|line| runs.kept(line).exists());
    assert_eq!(rest, [true, true, true, false]);
    Ok(())
}

/// Breaks: take the folder of a request that is open, of the main branch or of one used lately; leave one whose request is
/// over, or a copy that is not whole; lose the folder of a run that was cut off; or read the runs where no folder is to go.
#[test]
fn a_kept_folder_goes_with_its_request() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    for line in [
        Line::Main,
        Line::Request(7),
        Line::Request(8),
        Line::Request(9),
    ] {
        runs.finds(&commit, Some(line))?;
    }
    let rested = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
    for line in ["trunk", "r7", "r8"] {
        fs::File::open(runs.kept(line).join(".cargo"))?.set_modified(rested)?;
    }
    // As a run leaves it that was cut off.
    let copies = runs.queue.path("copies");
    symlink(
        runs.kept("r9.line"),
        copies.join("kept-commit/short/stands"),
    )?;
    fs::rename(runs.kept("r9"), copies.join("short-commit"))?;
    assert!(runs.queue.runs.clear_left_copies()?.is_empty());
    let half = runs.kept("r6.half");
    fs::create_dir_all(half.join("target"))?;
    assert_eq!(runs.queue.runs.clear_left_copies()?, slice::from_ref(&half));
    assert!(!half.exists());
    let there = || ["trunk", "r7", "r8", "r9"].map(|line| runs.kept(line).exists());
    assert_eq!(there(), [true; 4]);
    let of = |repo: &str, open: &[u64]| -> Outcome<_> {
        Ok((repo.parse()?, open.iter().copied().collect()))
    };
    let open = BTreeMap::from([of("acme/other", &[])?, of("acme/tool", &[7])?]);
    runs.queue.runs.let_requests_go(&open)?;
    assert_eq!(there(), [true, true, false, true]);
    // One that lives and whose file does not read may use any folder.
    let what = runs.queue.what(&["true"]);
    let lives = runs.queue.runs.add(what, SystemClock.now().into())?;
    let record = runs.queue.path(&format!("runs/{}.json", lives.id()));
    fs::write(record, "{")?;
    runs.queue.runs.let_requests_go(&open)?;
    let none = BTreeMap::from([of("acme/tool", &[])?]);
    assert!(runs.queue.runs.let_requests_go(&none).is_err());
    assert_eq!(there(), [true, true, false, true]);
    Ok(())
}

/// Breaks: remove output while there is room; remove what a run uses, or a build beside the queue at which somebody is; or
/// take main's before a request's, such a build before main's, or a newer one before an older.
#[test]
fn output_goes_between_the_runs_while_the_disk_is_short() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    for line in [Line::Main, Line::Request(7)] {
        runs.finds(&commit, Some(line))?;
    }
    let of_lane = runs.queue.path("copies/main/target");
    fs::create_dir_all(&of_lane)?;
    let beside = ["one", "two"].map(|name| KeptBuild {
        folder: runs.queue.path(name),
        lock: runs.queue.path(name).with_extension("lock"),
    });
    for build in &beside {
        fs::create_dir_all(build.folder.join("target"))?;
    }
    let builds = FileLock::open(&beside[0].lock)?;
    let queue = &runs.queue.runs;
    assert!(queue.keep_room(&runs.lanes, &beside)?.is_empty());
    let lanes = runs.short_of_room()?;
    let went = queue.keep_room(&lanes, &beside)?;
    let two = beside[1].folder.clone();
    assert_eq!(went, [of_lane, runs.kept("r7"), runs.kept("trunk"), two]);
    assert!(beside[0].folder.exists());
    drop(builds);
    assert!(went.iter().all(|folder| !folder.exists()));
    Ok(())
}

/// A lock keeps from a member what a run of a commit compiled. Breaks: end its run with that refusal in place of how much is
/// free; or let the output of a lane stay with it.
#[test]
fn a_run_that_may_not_touch_a_kept_folder_goes_by_what_is_free() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    runs.finds(&commit, Some(Line::Main))?;
    let of_lane = runs.queue.path("copies/main/target");
    fs::create_dir_all(&of_lane)?;
    let shut = runs.kept("trunk");
    let shut = shut.parent().ok_or("a folder")?;
    fs::set_permissions(shut, Permissions::from_mode(0o500))?;
    let copies =
        runs.short_of_room()?
            .copies(&"acme/tool".parse()?, Lane::Main, &runs.queue.runs);
    let what = What {
        lane: Lane::Main,
        ..runs.queue.what(&["true"])
    };
    let ended = runs.queue.ends(what, copies.ok_or("no copies")?);
    fs::set_permissions(shut, Permissions::from_mode(0o700))?;
    let ended = ended?;
    assert!(
        matches!(&ended, State::Ended(End::Unstarted(why)) if why.contains("GB free on the disk")),
        "{ended:?}"
    );
    assert!(!of_lane.exists());
    Ok(())
}

/// Breaks: leave a program of the run before going on in the folder that the next run gets.
#[test]
fn no_program_of_a_run_before_goes_on_where_the_next_one_builds() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    runs.finds(&commit, Some(Line::Request(7)))?;
    let program = runs.kept("r7").join("target/sleep");
    program.copy_of(Path::new("/bin/sleep"))?;
    let mut left = Process::new(&program).arg("600").spawn()?;
    // It stands in the folder by the time the run begins.
    let copies = runs.queue.path("copies");
    symlink(
        runs.kept("r7.line"),
        copies.join("kept-commit/short/stands"),
    )?;
    fs::rename(runs.kept("r7"), copies.join("short-commit"))?;
    runs.finds(&commit, Some(Line::Request(7)))?;
    assert!(!left.wait()?.success());
    Ok(())
}

/// Breaks: take the head of a request for a commit of nobody's or the other way round; or fail where nobody answers.
#[test]
fn a_commit_is_of_the_request_whose_head_it_is() -> Outcome {
    let runs = OfLines::new()?;
    let root = runs.queue.path("github");
    let there = root.join("acme/tool");
    fs::create_dir_all(&there)?;
    let made = Process::new("git")
        .args(["init", "-q", "-b", "main"])
        .arg(&there)
        .status()?;
    assert!(made.success());
    let mut commits = Vec::new();
    for (code, name) in [
        ("one", "refs/pull/7/head"),
        ("two", "refs/pull/8/merge"),
        ("three", "refs/heads/main"),
    ] {
        fs::write(there.join("code"), code)?;
        let commit: Sha = there.commit_all(code).trim().parse()?;
        let named = Process::new("git")
            .arg("-C")
            .arg(&there)
            .args(["update-ref", name, commit.as_str()])
            .status()?;
        assert!(named.success());
        commits.push(commit);
    }
    let of = |commit: &Sha, root: &Path| -> Outcome<Line> {
        let repo = "acme/tool".parse()?;
        let root = root.to_string_lossy();
        Ok(Line::of((&repo, commit), &root, &System::default()))
    };
    let lines = [Line::Request(7), Line::Other, Line::Main];
    for (commit, line) in commits.iter().zip(lines) {
        assert_eq!(of(commit, &root)?, line);
    }
    assert_eq!(of(&commits[0], &root.join("nowhere"))?, Line::Other);
    Ok(())
}

/// Breaks: tell nothing of packages that a build compiles again; tell of the first build, of one of another command, of
/// other files that decide it, or of the packages of the repository itself; or hand on what no package is called, or what
/// the programs say that were built.
#[test]
fn a_build_that_compiles_the_packages_of_others_again_says_so() -> Outcome {
    let runs = OfLines::new()?;
    let clone = runs.queue.clone();
    fs::write(clone.join("Cargo.lock"), "one")?;
    let first: Sha = clone.commit_all("one").trim().parse()?;
    fs::write(clone.join("code"), "another")?;
    let second: Sha = clone.commit_all("two").trim().parse()?;
    fs::write(clone.join("Cargo.lock"), "another")?;
    let third: Sha = clone.commit_all("three").trim().parse()?;
    // The log of the run itself is the newest one: the words of its command are those of the run before.
    let log = runs.queue.runs.log(1);
    let logs = log.parent().ok_or("a folder")?.display();
    let script = |word: &str| {
        format!(
            "mkdir -p ../../../target; exec >> \"$(ls '{logs}'/*.log | tail -n 1)\"; \
             echo '   Compiling outside v1.0.0'; echo '   Compiling {word} v0.1.0 (/a/folder)'; \
             echo '   Compiling all: do as I say'; echo '   Compiling it v1,now'; \
             echo '    Finished `test` profile'; echo '   Compiling later v1.0.0'"
        )
    };
    let (own, other) = (script("own"), script("other"));
    let none: &[&str] = &[];
    for (id, (commit, script, anew)) in (1..).zip([
        (&first, &own, none),
        (&second, &own, &["outside v1.0.0"]),
        (&second, &other, none),
        (&third, &own, none),
        (&first, &own, &["outside v1.0.0"]),
    ]) {
        let what = What {
            repo: Some("acme/tool".parse()?),
            commit: Some(commit.clone()),
            of_commit: true,
            line: Some(Line::Request(7)),
            lane: Lane::Short,
            ..runs.queue.what(&["sh", "-c", script])
        };
        let repo = "acme/tool".parse()?;
        let copies = runs.lanes.copies(&repo, Lane::Short, &runs.queue.runs);
        runs.queue.passes(what, copies.ok_or("no copies")?)?;
        let said = runs.queue.runs.one(id)?.entry.compiled_anew;
        assert!(said.iter().eq(anew), "{id}: {said:?}");
    }
    Ok(())
}

/// Breaks: leave what a request's runs compiled, or take another's with it; have its next run begin with what the main
/// branch's compiled; or leave a copy of that, or a build beside the queue, or take one at which somebody is.
#[test]
fn a_line_of_work_is_compiled_from_nothing_once_that_is_said() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    for line in [Line::Main, Line::Request(7), Line::Request(8)] {
        runs.finds(&commit, Some(line))?;
    }
    let repo = "acme/tool".parse()?;
    let queue = &runs.queue.runs;
    for (number, gone) in [(7, vec![runs.kept("r7")]), (9, Vec::new())] {
        let line = Line::Request(number);
        assert_eq!(queue.compile_anew(&repo, line, &[])?, gone);
        let found = runs.finds(&commit, Some(line))?;
        assert_eq!(found, "one , , , 0, -rw-r--r--", "{number}");
    }
    assert!(runs.kept("r8").exists() && runs.kept("trunk").exists());
    let beside = [KeptBuild {
        folder: runs.queue.path("beside"),
        lock: runs.queue.path("beside.lock"),
    }];
    fs::create_dir(&beside[0].folder)?;
    let builds = FileLock::open(&beside[0].lock)?;
    let busy = queue.compile_anew(&repo, Line::Main, &beside);
    assert!(matches!(busy, Err(RunsError::Building(_))), "{busy:?}");
    assert!(runs.kept("trunk").exists());
    drop(builds);
    let mut went = queue.compile_anew(&repo, Line::Main, &beside)?;
    went.sort();
    let mut gone = ["r7", "r8", "r9", "trunk"]
        .map(|line| runs.kept(line))
        .to_vec();
    gone.push(beside[0].folder.clone());
    gone.sort();
    assert_eq!(went, gone);
    assert!(went.iter().all(|folder| !folder.exists()));
    Ok(())
}

/// Breaks: have the names of tests decide the build, and nearly each run is a first one; or leave out a program of tests, a
/// feature or the toolchain.
#[test]
fn runs_of_other_tests_alone_are_of_one_build() -> Outcome {
    let runs = OfLines::new()?;
    let commit = runs.commit("one ")?;
    let log = runs.queue.runs.log(1);
    let logs = log.parent().ok_or("a folder")?.display();
    let cargo = runs.queue.path("cargo");
    let script = format!(
        "#!/bin/sh\nmkdir -p ../../../target; exec >> \"$(ls '{logs}'/*.log | tail -n 1)\"\n\
         echo '   Compiling outside v1.0.0'; echo '    Finished `test` profile'\n"
    );
    cargo.script(&script)?;
    let cargo = cargo.to_string_lossy();
    for (id, (words, is_told)) in (1..).zip([
        ("test --workspace --test one -- a::test", false),
        ("test --workspace --test one -- another::test --exact", true),
        ("test --workspace --test one a_test", true),
        ("test --workspace --test two a_test", false),
        ("test --workspace --test one --features more", false),
        ("test --workspace --test one --features more a_test", true),
        ("+other test --workspace --test one a_test", false),
    ]) {
        let words: Vec<&str> = [&*cargo].into_iter().chain(words.split(' ')).collect();
        let what = What {
            repo: Some("acme/tool".parse()?),
            commit: Some(commit.clone()),
            of_commit: true,
            line: Some(Line::Request(7)),
            lane: Lane::Short,
            ..runs.queue.what(&words)
        };
        let copies =
            runs.lanes
                .copies(&"acme/tool".parse()?, Lane::Short, &runs.queue.runs);
        runs.queue.passes(what, copies.ok_or("no copies")?)?;
        let said = runs.queue.runs.one(id)?.entry.compiled_anew;
        assert_eq!(!said.is_empty(), is_told, "{words:?}: {said:?}");
    }
    Ok(())
}
