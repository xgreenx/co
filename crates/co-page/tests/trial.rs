//! A trial for CI: what the samples program answers after a test build.

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn the_samples_program_after_a_test_build() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let program = root.join("target/debug/examples/samples");
    let sample = root.join("web/tests/answers/page.notes.ts");
    let check = || match Command::new(&program).arg("--check").current_dir(&root).output() {
        Ok(out) => format!(
            "{:?} out={} err={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(error) => format!("did not start: {error}"),
    };
    let unchanged = check();
    let text = fs::read_to_string(&sample).expect("the sample");
    fs::write(&sample, format!("{text}\n")).expect("a changed sample");
    let changed = check();
    fs::write(&sample, text).expect("the sample back");
    panic!("TRIAL there={} unchanged: {unchanged}\nTRIAL changed: {changed}", program.exists());
}
