//! The notes in `changes/`: each has the name and the shape that the changelog takes.

use std::error::Error;

use co_changes::Checkout;

#[test]
fn every_note_of_this_repository_reads() -> Result<(), Box<dyn Error>> {
    Checkout::at(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).part()?;
    Ok(())
}
