//! The proof that a stranger comes from an empty folder to a merged change, which `scripts/stranger` goes with each
//! program: it passes for a stand-in that does its part, and names the step where one does not.

use std::{
    path::Path,
    process::Command,
};

#[test]
fn the_strangers_proof_tells_a_whole_way_from_a_broken_one() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // It starts `sandbox-exec`.
    let done = Command::new("python3")
        .args(["-I", "scripts/stranger/prove_test.py"])
        .current_dir(repository)
        .output()
        .expect("python3");
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{said}");
}
