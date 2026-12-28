//! `co git commit` formats the Rust files that the commit takes, and no other.

use std::{
    fs,
    path::PathBuf,
};

use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
};

use crate::run::Case;

/// A `rustfmt` that takes the files after `--`: it writes each run of spaces as one, names the files it changed, and
/// refuses one with `BROKEN`. It notes its other words, and whether the settings stand in its folder.
const RUSTFMT: &str = r#"#!/bin/sh
printf 'rustfmt' >> 'JOURNAL'
while [ "$1" != -- ]; do printf ' %s' "$1" >> 'JOURNAL'; shift; done
shift
[ -f rustfmt.toml ] && printf ' with settings' >> 'JOURNAL'
echo >> 'JOURNAL'
code=0
for file do
  if grep -q BROKEN "$file"; then
    printf 'error: no Rust\n --> %s:1:1\n' "$file" >&2
    code=1
    continue
  fi
  sed 's/  */ /g' "$file" > "$file.new"
  if cmp -s "$file" "$file.new"; then rm "$file.new"; else mv "$file.new" "$file"; echo "$file"; fi
done
exit $code
"#;

/// A clone whose repository is formatted by a toolchain of its own, with two files in its one commit.
struct Clone {
    _company: Renamed,
    case: Case,
    folder: PathBuf,
}

impl Clone {
    fn open(setting: &str) -> Clone {
        let (company, case) = Case::scripted(setting);
        let folder = case.path("clone");
        let journal = case.path("journal").display().to_string();
        case.path("bin/rustfmt")
            .script(&RUSTFMT.replace("JOURNAL", &journal))
            .expect("a program");
        fs::create_dir(folder.join("src")).expect("a folder");
        let clone = Clone {
            _company: company,
            case,
            folder,
        };
        clone.writes("src/a.rs", "one\ntwo\nthree\nfour\nfive\n");
        clone.writes("b.rs", "b\n");
        clone.writes("rustfmt.toml", "");
        clone.folder.commit_all("one");
        clone
    }

    fn writes(&self, name: &str, text: &str) {
        fs::write(self.folder.join(name), text).expect("a write");
    }

    fn holds(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).expect("a file")
    }

    /// What the last commit holds of `name`.
    fn committed(&self, name: &str) -> String {
        let text = self.folder.git(&["show", &format!("HEAD:{name}")]);
        text.expect("a file of the commit")
    }

    /// `git commit <words>` in the folder `src`; what co says beside it.
    fn commits(&self, words: &[&str]) -> String {
        let mut command = self.case.co(&self.folder.join("src"), "ada");
        for name in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{name}_NAME"), "Ada")
                .env(format!("GIT_{name}_EMAIL"), "ada@example.com");
        }
        let ran = command
            .args(["git", "--", "commit", "-q", "-m", "a commit"])
            .args(words)
            .output()
            .expect("co runs");
        let said = String::from_utf8(ran.stderr).expect("text");
        assert!(ran.status.success(), "{words:?}: {said}");
        said
    }
}

/// Breaks: format what stands in the folder, and `b.rs`, which the commit leaves out, changes; leave the index as it was,
/// and the commit holds two spaces.
#[test]
fn a_commit_formats_what_it_takes_and_no_other_file() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    clone.writes("src/a.rs", "a  file\n");
    clone.writes("b.rs", "b  file\n");
    clone.writes("notes.md", "two  spaces\n");
    clone.folder.run(&["add", "src/a.rs", "notes.md"]);

    let said = clone.commits(&[]);

    assert_eq!(said, "co: formatted for this commit: src/a.rs\n");
    assert_eq!(clone.committed("src/a.rs"), "a file\n");
    assert_eq!(clone.holds("src/a.rs"), "a file\n");
    assert_eq!(clone.committed("notes.md"), "two  spaces\n");
    assert_eq!(clone.holds("b.rs"), "b  file\n");
    assert_eq!(
        clone.case.journal(),
        "rustfmt +nightly-2026-08-10 -l --config skip_children=true with settings\n"
    );

    assert_eq!(
        clone.commits(&["--", "../b.rs"]),
        "co: formatted for this commit: b.rs\n"
    );
    assert_eq!(clone.committed("b.rs"), "b file\n");

    clone.writes("src/a.rs", "all  of it\n");
    clone.commits(&["-a"]);
    assert_eq!(clone.committed("src/a.rs"), "all of it\n");
    assert_eq!(clone.folder.run(&["status", "--porcelain"]), "");
}

/// Breaks: format the folder's file, and what is not staged is formatted too, or goes into the commit; leave the copies
/// without the settings, and rustfmt goes by its own.
#[test]
fn changes_that_are_not_staged_stay_so() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    let staged = "one\ntwo  words\nthree\nfour\nfive\n";
    let beside = "one\ntwo  words\nthree\nfour\nfive  words\n";
    clone.writes("src/a.rs", staged);
    clone.folder.run(&["add", "."]);
    clone.writes("src/a.rs", beside);

    let said = clone.commits(&[]);

    assert_eq!(said, "co: formatted for this commit: src/a.rs\n");
    assert_eq!(
        clone.committed("src/a.rs"),
        "one\ntwo words\nthree\nfour\nfive\n"
    );
    assert_eq!(clone.holds("src/a.rs"), beside);
    assert_eq!(clone.folder.run(&["diff", "--cached", "--name-only"]), "");
    assert!(clone.case.journal().ends_with(" with settings\n"));
}

/// Breaks: leave the edition to `rustfmt.toml`, and `cargo fmt` lays the file out in another way; go by the manifest
/// nearest to the folder of the commit; read the workspace's edition for a crate that names its own, or none for one that
/// takes the workspace's; or leave the copies of what is staged in part without the manifests.
#[test]
fn a_file_is_formatted_by_the_edition_of_its_crate() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    clone.writes("rustfmt.toml", "edition = \"2024\"\n");
    clone.writes(
        "Cargo.toml",
        "[workspace]\nmembers = [\"*\"]\n[workspace.package]\nedition = \"2021\"\n",
    );
    for (folder, package) in [
        ("own", "edition = \"2018\""),
        ("shared", "edition.workspace = true"),
        ("bare", ""),
    ] {
        fs::create_dir_all(clone.folder.join(folder).join("src")).expect("a folder");
        let manifest = format!("[package]\nname = \"{folder}\"\n{package}\n");
        clone.writes(&format!("{folder}/Cargo.toml"), &manifest);
        clone.writes(&format!("{folder}/src/lib.rs"), "one  line\n");
    }
    clone.writes("b.rs", "b  file\n");
    clone.folder.run(&["add", "."]);

    clone.commits(&[]);

    let told = |edition: &str| {
        format!(
            "rustfmt +nightly-2026-08-10 -l --config skip_children=true{edition} with settings\n"
        )
    };
    let each = ["", " --edition 2015", " --edition 2018", " --edition 2021"].map(told);
    assert_eq!(clone.case.journal(), each.concat());

    clone.writes("own/src/lib.rs", "one  line\ntwo\nthree\nfour\n");
    clone.folder.run(&["add", "."]);
    clone.writes("own/src/lib.rs", "one  line\ntwo\nthree\nfour  words\n");
    clone.commits(&[]);
    assert_eq!(
        clone.case.journal(),
        each.concat() + &told(" --edition 2018")
    );
}

/// Breaks: read the last commit's own files as none of the amended one; end at the file that does not read, and the commit
/// is not made or the other file keeps its two spaces; format for `--no-verify` or a repository without the setting.
#[test]
fn an_amended_commit_is_formatted_and_no_fault_stops_one() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    clone.writes("src/a.rs", "a  file\n");
    assert_eq!(clone.commits(&["-a", "--no-verify"]), "");
    assert_eq!(clone.committed("src/a.rs"), "a  file\n");
    clone.commits(&["--amend"]);
    assert_eq!(clone.committed("src/a.rs"), "a file\n");

    clone.writes("src/a.rs", "BROKEN  file\n");
    clone.writes("b.rs", "b  file\n");
    let said = clone.commits(&["-a"]);
    assert!(
        said.contains("formatted for this commit: b.rs; a file"),
        "{said}"
    );
    assert!(
        said.contains("keeps its format: error: no Rust --> "),
        "{said}"
    );
    assert_eq!(clone.committed("src/a.rs"), "BROKEN  file\n");
    assert_eq!(clone.committed("b.rs"), "b file\n");

    let other = Clone::open("");
    other.writes("b.rs", "b  file\n");
    assert_eq!(other.commits(&["-a"]), "");
    assert_eq!(other.committed("b.rs"), "b  file\n");
}
