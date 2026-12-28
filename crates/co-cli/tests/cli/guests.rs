//! The texts of a request from outside the company, read by this program in a fence, which `sandbox-exec` starts.

use std::{
    error::Error,
    iter,
    path::Path,
    time::Duration,
};

use co_lints::{
    Edited,
    Linted,
};
use co_watch::guests::{
    GuestTexts,
    READ,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The folder of the fence, which one reader after another has.
struct Kept(TempDir);

impl Kept {
    /// What a reader with `time` says of files that now have these texts.
    fn read(&self, time: Duration, files: &[(String, &str)]) -> Outcome<Linted> {
        let program = Path::new(env!("CARGO_BIN_EXE_co"));
        let words = vec!["free-functions".to_owned()];
        let reader = GuestTexts::reader(self.0.path(), (program, words), time)?;
        let files: Vec<Edited<'_>> = files
            .iter()
            .map(|(path, after)| Edited {
                path,
                before: Some("function f() {}\n"),
                after: Some(after),
            })
            .collect();
        let added = reader.added(&files, ["growing-function".parse()?].into())?;
        Ok(added.linted())
    }
}

/// A text that nests deep enough to end whoever parses it.
fn deep() -> String {
    let depth = 200_000;
    format!("const a = {}1{};", "(".repeat(depth), ")".repeat(depth))
}

/// One with a function that is large.
fn large() -> String {
    format!("function f() {{\n{}}}\n", "  go();\n".repeat(201))
}

/// Breaks: read the settings before the files, which the fence keeps closed; or end with a text that nests deep.
#[test]
fn this_program_reads_in_the_fence() -> Outcome {
    let kept = Kept(tempfile::tempdir()?);
    let (deep, large) = (deep(), large());
    let files = [
        ("deep.ts".to_owned(), &*deep),
        ("next.ts".to_owned(), &*large),
    ];
    let told = kept.read(READ, &files)?;
    let found: Vec<&str> = told.finds.iter().map(|one| one.file.as_str()).collect();
    assert_eq!(found, ["next.ts"], "{told}");
    let unread = told.unread().unwrap_or_default();
    assert!(
        unread.contains("- `deep.ts`: it nests too deep"),
        "{unread}"
    );
    Ok(())
}

/// Breaks: give each file that ends the reader a time of its own; or keep the next request from its turn.
#[test]
fn files_that_each_end_the_reader_end_with_its_time() -> Outcome {
    let kept = Kept(tempfile::tempdir()?);
    let (deep, large) = (deep(), large());
    let last = ("last.ts".to_owned(), &*large);
    let files: Vec<_> = (0..100)
        .map(|n| (format!("{n}.ts"), &*deep))
        .chain(iter::once(last.clone()))
        .collect();
    let told = kept.read(Duration::from_secs(2), &files)?;
    assert!(told.finds.is_empty(), "{told}");
    let unread = told.unread().unwrap_or_default();
    assert!(unread.contains(" and 96 more: "), "all 101: {unread}");

    let next = kept.read(READ, &[last])?;
    assert_eq!(next.finds.len(), 1, "{next}");
    Ok(())
}
