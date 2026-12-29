//! The copies that a run goes over, as whoever starts it hands them over.

use std::{
    fs,
    io::Write as _,
    num::NonZeroUsize,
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
    Lane,
    Lanes,
    Places,
    ProgramFolders,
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

/// Breaks: lay no program where the run of a commit looks for it; leave it there; or give one to a run over the lane's copy.
#[test]
fn a_run_of_a_commit_alone_finds_the_program_that_goes_with_it() -> Outcome {
    let queue = Machine::new();
    fs::write(
        queue.path("lanes.toml"),
        "programs = [\"sh\"]\n\n[repo.\"acme/tool\"]\ncopy = true\n",
    )?;
    let lanes = Lanes::of(&Build::at(queue.folder.path()))?;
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
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let id = place.id();
        let (mut turn, _log) = place.taken(&queue.runs)?;
        let (stop, news) = (
            FileStop(queue.folder.path().into()),
            Told(queue.folder.path().into()),
        );
        let places = Places {
            main: NonZeroUsize::MIN,
            away: NonZeroUsize::MIN,
        };
        assert!(turn.wait(places, &stop, &news, &SystemClock)?);
        turn.run(
            Starts::Copy(Box::new(copies)),
            &ProgramFolders::default(),
            &SystemClock,
        )?;
        assert_eq!(queue.runs.one(id)?.state, State::Ended(End::Passed));
        assert_eq!(fs::read_to_string(&said)?, says);
        let at = fs::read_to_string(queue.path("said.at"))?;
        assert!(!fs::exists(at.trim())?, "{at}");
        fs::remove_file(&said)?;
    }
    Ok(())
}

/// Break: start a run beside the builds that somebody waits for.
#[test]
fn a_run_goes_behind_the_build_that_somebody_waits_for() -> Outcome {
    let queue = Machine::new();
    fs::write(
        queue.path("lanes.toml"),
        "programs = [\"sh\"]\n\n[repo.\"acme/tool\"]\ncopy = true\n",
    )?;
    let lanes = Lanes::of(&Build::at(queue.folder.path()))?;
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
    let place = queue.runs.add(what, SystemClock.now().into())?;
    let id = place.id();
    let (mut turn, _log) = place.taken(&queue.runs)?;
    let (stop, news) = (
        FileStop(queue.folder.path().into()),
        Told(queue.folder.path().into()),
    );
    let places = Places {
        main: NonZeroUsize::MIN,
        away: NonZeroUsize::MIN,
    };
    assert!(turn.wait(places, &stop, &news, &SystemClock)?);
    turn.run(
        Starts::Copy(Box::new(copies)),
        &ProgramFolders::default(),
        &SystemClock,
    )?;
    assert_eq!(queue.runs.one(id)?.state, State::Ended(End::Passed));
    let level = level_behind(Behind::Awaited.words());
    assert_eq!(fs::read_to_string(&said)?.trim(), level);
    Ok(())
}
