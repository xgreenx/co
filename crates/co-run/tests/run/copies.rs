//! The copies that a run goes over, as whoever starts it hands them over.

use std::{
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    num::NonZeroUsize,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
};

use co_core::{
    Build,
    Clock as _,
    Sha,
    SystemClock,
};
use co_fixtures::{
    TELLS_LEVEL,
    github::Repo as _,
    level_behind,
};
use co_run::{
    Copies,
    Lane,
    Lanes,
    Places,
    RunsError,
    State,
    What,
};
use co_sys::Behind;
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
        assert_eq!(self.runs.one(id)?.state, State::Ended(End::Passed));
        Ok(())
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
