//! What only macOS does.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::MetadataExt as _,
    path::PathBuf,
    process::Command,
};

use co_cli::cmd::hook::closed::Places;
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustix::fs::{
    CWD,
    CloneFlags,
    fclonefileat,
};

use super::{
    Desk,
    Outcome,
};

/// Break: ask only when a folder was made, which a copy sets back.
#[test]
fn a_copy_that_keeps_its_times_is_new_to_the_list() -> Outcome {
    let desk = Desk::open(r#"{"permissions":{"deny":["Read(~/work/**/.box/**)"]}}"#)?;
    let home = desk.home.path();
    let tree = home.join("tree");
    fs::create_dir_all(home.join("work/old"))?;
    fs::create_dir_all(tree.join("many"))?;
    for name in 0..=5_000 {
        fs::write(tree.join("many").join(name.to_string()), "")?;
    }
    fs::create_dir_all(tree.join("1/2/3/.box"))?;
    desk.listed(Timestamp::now())?;
    let (tree, work) = (tree.display().to_string(), home.join("work"));
    let copies = [
        (
            "cp",
            [
                "-pR".to_owned(),
                tree.clone(),
                work.join("kept").display().to_string(),
            ],
        ),
        (
            "rsync",
            [
                "-a".to_owned(),
                format!("{tree}/"),
                work.join("synced").display().to_string(),
            ],
        ),
    ];
    for (program, args) in copies {
        assert!(Command::new(program).args(args).status()?.success());
    }
    for line in ["grep -r key ~/work/kept", "grep -r key ~/work/synced"] {
        assert!(desk.refuses(line)?, "runs: {line}");
    }
    assert!(!desk.refuses("grep -r key ~/work/old")?);
    Ok(())
}

/// A folder cloned in whole leaves the time of the one it comes into as it was. Break: go by the time alone.
#[test]
fn a_walk_finds_what_lies_in_a_folder_that_was_cloned_in() -> Outcome {
    let desk = Desk::open(r#"{"permissions":{"deny":["Read(~/work/**/.box/**)"]}}"#)?;
    let (work, from) = (desk.home.path().join("work"), desk.home.path().join("from"));
    fs::create_dir_all(work.join("a"))?;
    fs::create_dir_all(from.join(".box"))?;
    let calm = |seconds| Timestamp::now() + SignedDuration::from_secs(seconds);
    let state = desk.listed(calm(10))?;
    let changed = |folder: PathBuf| {
        fs::metadata(folder).map(|stands| (stands.ctime(), stands.ctime_nsec()))
    };
    let before = changed(work.join("a"))?;
    fclonefileat(
        File::open(from)?,
        CWD,
        work.join("a/in"),
        CloneFlags::empty(),
    )?;
    assert_eq!(changed(work.join("a"))?, before);

    desk.listed(calm(20))?;
    let places = Places::read(&state, calm(20)).ok_or("no list")?;
    assert_eq!(
        places.below(&work, ".box"),
        Some(vec![work.join("a/in/.box")])
    );
    Ok(())
}
