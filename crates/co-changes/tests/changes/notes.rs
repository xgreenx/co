//! The notes and the changelog: what each call prints, writes and refuses.

use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
};

use tempfile::TempDir;

use crate::{
    Ended,
    co_changes,
    write,
};

const VERSIONS: &str = "## 0.3.0\n\n**Changed**\n\n- One.\n";

/// A folder with a changelog and `notes`.
fn folder(notes: &[(&str, &str)]) -> TempDir {
    let folder = TempDir::new().expect("a folder");
    let log = format!("# Changes\n\n{VERSIONS}");
    write(folder.path(), "CHANGELOG.md", &log);
    for (name, text) in notes {
        write(folder.path(), &format!("changes/{name}"), text);
    }
    folder
}

fn ended(folder: &Path, words: &[&str]) -> Ended {
    co_changes(folder, words)
        .output()
        .expect("it starts")
        .into()
}

/// What the call without words prints for `notes`.
fn part(notes: &[(&str, &str)]) -> Ended {
    ended(folder(notes).path(), &[])
}

/// Break: take the notes in the order in which the folder lists them, or the sections in that of the notes.
#[test]
fn a_part_holds_the_notes_of_each_section() {
    let notes = [
        ("b.changed.md", "- B.\n  More of B.\n\n  And more.\n"),
        ("a.changed.md", "- A.\n"),
        ("c.do.md", "- C.\n"),
        ("d.may.md", "- D.\n- E.\n"),
        (".hidden", "no note"),
    ];
    let told = "**What you have to do**\n\n- C.\n\n**What you may add**\n\n- D.\n- E.\n\n\
                **Changed**\n\n- A.\n- B.\n  More of B.\n\n  And more.\n";
    assert_eq!(part(&notes), Ended::well(told));
}

/// Break: fail where the folder is missing, which git leaves out once a cut took its last note.
#[test]
fn without_a_note_the_part_is_empty() {
    assert_eq!(part(&[]), Ended::well("\n"));
}

#[test]
fn a_file_that_is_no_note_is_refused() {
    let name = "name it <what>.<section>.md, the section one of do, may, changed";
    let shape = "write list items, `- ` before each and two spaces before what follows";
    for (file, text, why) in [
        ("a.fixed.md", "- A.\n", name),
        ("a.md", "- A.\n", name),
        ("A.changed.md", "- A.\n", name),
        ("a.b.changed.md", "- A.\n", name),
        ("a.changed.md.orig", "- A.\n", name),
        ("a.changed.md", "", shape),
        ("a.changed.md", "A.\n", shape),
        ("a.changed.md", "\n- A.\n", shape),
        ("a.changed.md", "- A.\nB.\n", shape),
        ("a.changed.md", "- A.\n B.\n", shape),
        ("a.changed.md", "- A.\u{2028}B.\n", shape),
    ] {
        let wanted = Ended::told(1, &format!("changes/{file}: {why}"));
        assert_eq!(part(&[(file, text)]), wanted, "{file}: {text:?}");
    }
}

/// Break: follow a link, and a note stands outside the repository.
#[test]
fn a_link_and_a_folder_are_no_notes() {
    let folder = folder(&[("a.changed.md", "- A.\n")]);
    let changes = folder.path().join("changes");
    symlink(changes.join("a.changed.md"), changes.join("b.changed.md")).expect("a link");
    let refused = Ended::told(1, "changes/b.changed.md: it is no file of its own");
    assert_eq!(ended(folder.path(), &[]), refused);

    fs::remove_file(changes.join("b.changed.md")).expect("the link goes");
    fs::create_dir(changes.join("b.changed.md")).expect("a folder");
    assert_eq!(ended(folder.path(), &[]), refused);
}

/// Break: take a part of the changelog for one that no version has yet, and a change is told in two places.
#[test]
fn a_changelog_that_begins_with_no_version_is_refused() {
    let why = "CHANGELOG.md: its first part is no version, and a change without one is a file in changes/ (see README.md): \
               ## Not released yet";
    let folder = folder(&[("a.changed.md", "- A.\n")]);
    let log = format!("# Changes\n\n## Not released yet\n\n- Old.\n\n{VERSIONS}");
    write(folder.path(), "CHANGELOG.md", &log);
    for words in [&[][..], &["cut", "0.4.0"]] {
        assert_eq!(ended(folder.path(), words), Ended::told(1, why));
    }
    assert!(folder.path().join("changes/a.changed.md").exists());
}

#[test]
fn a_changelog_without_a_version_is_refused() {
    let folder = TempDir::new().expect("a folder");
    write(folder.path(), "CHANGELOG.md", "# Changes\n");
    let refused = Ended::told(1, "CHANGELOG.md has no version");
    assert_eq!(ended(folder.path(), &[]), refused);
}

#[test]
fn a_cut_writes_the_part_under_its_number_and_deletes_the_notes() {
    let folder = folder(&[("a.changed.md", "- A.\n"), ("b.do.md", "- B.\n")]);
    assert_eq!(ended(folder.path(), &["cut", "0.4.0"]), Ended::well(""));
    let log = fs::read_to_string(folder.path().join("CHANGELOG.md")).expect("the log");
    let part = "**What you have to do**\n\n- B.\n\n**Changed**\n\n- A.\n";
    assert_eq!(log, format!("# Changes\n\n## 0.4.0\n\n{part}\n{VERSIONS}"));
    let left = fs::read_dir(folder.path().join("changes")).expect("the folder");
    assert_eq!(left.count(), 0);

    let nothing = Ended::told(1, "nothing has changed since the last version");
    assert_eq!(ended(folder.path(), &["cut", "0.4.1"]), nothing);
}

/// Break: delete the notes, or write the changelog, before the number is judged.
#[test]
fn a_cut_that_is_refused_changes_nothing() {
    let folder = folder(&[("a.changed.md", "- A.\n")]);
    let log = || fs::read_to_string(folder.path().join("CHANGELOG.md")).expect("the log");
    let before = log();
    for (version, why) in [
        ("0.3.0", "CHANGELOG.md has a part 0.3.0 already"),
        ("0.4", "no version: 0.4"),
        ("0.4.0.1", "no version: 0.4.0.1"),
        ("0.4.+1", "no version: 0.4.+1"),
        ("0.4.", "no version: 0.4."),
    ] {
        assert_eq!(ended(folder.path(), &["cut", version]), Ended::told(1, why));
        assert_eq!(log(), before);
        assert!(folder.path().join("changes/a.changed.md").exists());
    }
}

const LINK: &str = "https://example.com/CHANGELOG.md";

#[test]
fn the_text_of_a_release_is_its_part_unchanged() {
    let folder = folder(&[("a.changed.md", "- Open.\n")]);
    let log = fs::read_to_string(folder.path().join("CHANGELOG.md")).expect("the log");
    let log = format!("{log}\n## 0.2.0\n\n**Changed**\n\n- Old.\n");
    write(folder.path(), "CHANGELOG.md", &log);
    let told = "\n**Changed**\n\n- One.\n\n";
    assert_eq!(ended(folder.path(), &["text", LINK]), Ended::well(told));
}

/// Break: cut at the last line that fits, and an item ends in its middle.
#[test]
fn a_part_too_long_for_a_release_ends_after_an_item_with_the_link() {
    let first = "**What you have to do**\n\n- C.\n\n**What you may add**\n\n- D.\n\n**Changed**\n\n";
    let item = format!("- {}\n  More of it.\n", "é".repeat(500));
    let log = format!(
        "# Changes\n\n## 0.4.0\n\n{first}{}\n{VERSIONS}",
        item.repeat(200)
    );
    let folder = TempDir::new().expect("a folder");
    write(folder.path(), "CHANGELOG.md", &log);

    let fit = (120_000 - 1 - first.len()) / item.len();
    let more =
        format!("\n**There is more:** [CHANGELOG.md]({LINK}) tells every change.\n");
    let told = format!("\n{first}{}{more}", item.repeat(fit));
    assert_eq!(ended(folder.path(), &["text", LINK]), Ended::well(&told));
}

/// Break: cut right before the item, and the heading of its section stands over the link with nothing below it.
#[test]
fn a_section_whose_first_item_does_not_fit_leaves_no_heading() {
    let folder = TempDir::new().expect("a folder");
    let long = "x".repeat(120_000);
    let log = format!(
        "# Changes\n\n## 0.4.0\n\n**What you may add**\n\n- D.\n\n**Changed**\n\n- {long}\n\n{VERSIONS}"
    );
    write(folder.path(), "CHANGELOG.md", &log);
    let told = format!(
        "\n**What you may add**\n\n- D.\n\n**There is more:** [CHANGELOG.md]({LINK}) tells every change.\n"
    );
    assert_eq!(ended(folder.path(), &["text", LINK]), Ended::well(&told));
}

#[test]
fn a_call_that_is_none_prints_the_usage() {
    let folder = folder(&[]);
    for words in [
        ["cut"].as_slice(),
        &["drop"],
        &["number", "now"],
        &["check", "HEAD"],
    ] {
        let ended = ended(folder.path(), words);
        assert_eq!((ended.code, ended.out.as_str()), (Some(2), ""));
        assert!(
            ended.err.contains("co-changes cut <x.y.z>"),
            "{}",
            ended.err
        );
    }
}
