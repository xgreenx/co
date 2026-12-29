//! What only the file system of macOS does to a walk.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::MetadataExt as _,
    path::PathBuf,
};

use rustix::fs::{
    CWD,
    CloneFlags,
    fclonefileat,
};

use super::{
    BOX,
    Desk,
    Outcome,
    calm,
};

/// A folder cloned in whole leaves the time of the one it comes into as it was. Break: go by the time alone.
#[test]
fn a_walk_finds_what_lies_in_a_folder_that_was_cloned_in() -> Outcome {
    let desk = Desk::open(BOX)?;
    let (work, from) = (desk.work(), desk.home.path().join("from"));
    fs::create_dir_all(work.join("a"))?;
    fs::create_dir_all(from.join(".box"))?;
    desk.walked(BOX, calm(10))?;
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

    assert_eq!(desk.walked(BOX, calm(20))?.0, [work.join("a/in/.box")]);
    Ok(())
}
