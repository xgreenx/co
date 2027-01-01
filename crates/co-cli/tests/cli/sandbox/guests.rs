//! The texts of a request from outside the company, read by this program in a fence, which `sandbox-exec` starts.

use std::{
    error::Error,
    iter,
    path::Path,
    time::Duration,
};

use co_lints::{
    Bounds,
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
        let words = ["free-functions"];
        self.read_by((env!("CARGO_BIN_EXE_co"), &words), time, files)
    }

    /// The same by another `program` with its words.
    fn read_by(
        &self,
        (program, words): (&str, &[&str]),
        time: Duration,
        files: &[(String, &str)],
    ) -> Outcome<Linted> {
        let words = words.iter().map(|&word| word.to_owned()).collect();
        let program = (Path::new(program), words);
        let reader = GuestTexts::reader(self.0.path(), program, time)?;
        let files: Vec<Edited<'_>> = files
            .iter()
            .map(|(path, after)| Edited {
                path,
                before: Some("function f() {}\n"),
                after: Some(after),
                below: &[],
            })
            .collect();
        let added = reader.added(
            &files,
            ["growing-function".parse()?].into(),
            Bounds::default(),
        )?;
        Ok(added.linted())
    }
}

/// A text that nests deep, which takes a while.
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
    assert_eq!(told.unread(), None, "{told}");
    Ok(())
}

/// Breaks: fail with a reader that ends by a signal at each file, which has the request read again and again; or keep the next
/// one from its turn.
#[test]
fn files_that_each_end_the_reader_are_unread_and_the_next_request_is_served() -> Outcome {
    let kept = Kept(tempfile::tempdir()?);
    let files: Vec<_> = (0..50).map(|n| (format!("{n}.ts"), "f();\n")).collect();
    let ends = ("/bin/bash", &["-c", "kill -ABRT $$"][..]);
    let told = kept.read_by(ends, READ, &files)?;
    let unread = told.unread().unwrap_or_default();
    assert!(
        unread.contains(" and 45 more: it nests too deep"),
        "{unread}"
    );

    let large = large();
    let next = kept.read(READ, &[("next.ts".to_owned(), &*large)])?;
    assert_eq!(next.finds.len(), 1, "{next}");
    Ok(())
}

/// A reader that takes more than one second of each slow file, then ends by a signal, and fails once only others are left.
const SLOW: &str = r#"read -r left
[[ $left == *slow* ]] || { echo "the slow files left it time" >&2; exit 3; }
while ((SECONDS < 2)); do :; done
kill -ABRT $$"#;

/// Break: give each file a time of its own.
#[test]
fn files_that_take_long_share_the_time_of_their_request() -> Outcome {
    let kept = Kept(tempfile::tempdir()?);
    let large = large();
    let last = ("last.ts".to_owned(), &*large);
    let files: Vec<_> = (0..5)
        .map(|n| (format!("{n}.slow.ts"), "f();\n"))
        .chain(iter::once(last.clone()))
        .collect();
    let slow = ("/bin/bash", &["-c", SLOW][..]);
    let told = kept.read_by(slow, Duration::from_secs(4), &files)?;
    let unread = told.unread().unwrap_or_default();
    assert!(unread.contains(" and 1 more: "), "all 6: {unread}");

    let next = kept.read(READ, &[last])?;
    assert_eq!(next.finds.len(), 1, "{next}");
    Ok(())
}
