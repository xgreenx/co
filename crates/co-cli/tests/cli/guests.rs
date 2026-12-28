//! The texts of a request from outside the company, read by this program in a fence, which `sandbox-exec` starts.

use std::{
    error::Error,
    iter,
    path::Path,
    time::Duration,
};

use co_lints::{
    Added,
    Edited,
    Reader,
};
use co_watch::guests::{
    GuestTexts,
    READ,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The reader whose fence has the folder `kept`.
fn reader(kept: &Path, time: Duration) -> Outcome<Reader> {
    let program = Path::new(env!("CARGO_BIN_EXE_co"));
    let words = vec!["free-functions".to_owned()];
    Ok(GuestTexts::reader(kept, (program, words), time)?)
}

/// What `reader` says of files that now have these texts.
fn read(reader: &Reader, files: &[(String, &str)]) -> Outcome<Added> {
    let files: Vec<Edited<'_>> = files
        .iter()
        .map(|(path, after)| Edited {
            path,
            before: Some("function f() {}\n"),
            after: Some(after),
        })
        .collect();
    Ok(reader.added(&files, ["growing-function".parse()?].into())?)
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
    let kept = tempfile::tempdir()?;
    let (deep, large) = (deep(), large());
    let files = [
        ("deep.ts".to_owned(), &*deep),
        ("next.ts".to_owned(), &*large),
    ];
    let told = read(&reader(kept.path(), READ)?, &files)?
        .linted()
        .to_string();
    assert!(told.contains("- next.ts:1: `f`"), "{told}");
    assert!(told.contains("`deep.ts`: it nests too deep"), "{told}");
    Ok(())
}

/// Breaks: give each file that ends the reader a time of its own; or keep the next request from its turn.
#[test]
fn files_that_each_end_the_reader_end_with_its_time() -> Outcome {
    let kept = tempfile::tempdir()?;
    let (deep, large) = (deep(), large());
    let last = ("last.ts".to_owned(), &*large);
    let files: Vec<_> = (0..100)
        .map(|n| (format!("{n}.ts"), &*deep))
        .chain(iter::once(last.clone()))
        .collect();
    let told = read(&reader(kept.path(), Duration::from_secs(2))?, &files)?.linted();
    assert!(told.finds.is_empty(), "{told}");
    let unread = told.unread().unwrap_or_default();
    assert!(unread.contains("`last.ts`"), "{unread}");

    let next = read(&reader(kept.path(), READ)?, &[last])?.linted();
    assert_eq!(next.finds.len(), 1, "{next}");
    Ok(())
}
