//! How a file stands, told by two looks at it.

use std::{
    error::Error,
    fs,
};

use co_core::FileStamp;

/// Break: give a file's stamp while another write would still get the same time, and the second text looks like the
/// first one wherever the system's clock for files moves in steps, as on Linux.
#[test]
fn a_text_of_the_same_length_written_at_once_is_another_stamp()
-> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("plan.md");
    // Two writes may fall on both sides of a step of the clock; ten pairs in a row do not.
    for _ in 0..10 {
        fs::write(&file, "open")?;
        let open = FileStamp::of(&file)?;
        fs::write(&file, "done")?;
        assert_ne!(open, FileStamp::of(&file)?);
    }
    Ok(())
}
