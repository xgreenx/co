//! The copies that a run goes over, as whoever starts it hands them over.

use std::{
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    num::NonZeroUsize,
    os::unix::fs::PermissionsExt as _,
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
