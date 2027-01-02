//! `co git commit` formats the files that the commit takes by the repository's own settings, and no other.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
};

use co_cli::{
    Company,
    cmd::shims::formatters::Formatters,
};
use co_core::{
    Build,
    Env,
    Home,
    SystemClock,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
};
use co_run::{
    Kept,
    ProgramFolders,
    ProgramRelease,
};

use crate::run::Case;

/// A `rustfmt` that takes the files after `--`: it writes each run of spaces as one, and
/// refuses one with `BROKEN`. It knows the one setting `max_width`. It notes its other words, and whether the settings stand in its folder.
const RUSTFMT: &str = r#"#!/bin/sh
if [ "$2" = --help=config ]; then
  printf '      max_width <unsigned integer> Default: 100\n          Maximum width of each line\n'
  exit
fi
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
  if cmp -s "$file" "$file.new"; then rm "$file.new"; else mv "$file.new" "$file"; fi
done
exit $code
"#;

/// A formatter that takes files among its words: it writes each run of spaces as one, and notes its other words with the
/// name of the folder where it starts.
const FORMATTER: &str = r#"#!/bin/sh
printf 'NAME' >> 'JOURNAL'
for word do
  if [ -f "$word" ]; then
    sed 's/  */ /g' "$word" > "$word.new" && mv "$word.new" "$word"
  else
    printf ' %s' "$word" >> 'JOURNAL'
  fi
done
echo " in $(basename "$PWD")" >> 'JOURNAL'
exit CODE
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

    /// Lays a [`FORMATTER`] at `path` below the home, which ends with `code`.
    fn has(&self, path: &str, name: &str, code: u8) {
        let journal = self.case.path("journal").display().to_string();
        let program = self.case.path(path);
        fs::create_dir_all(program.parent().expect("a folder")).expect("its folder");
        let text = FORMATTER
            .replace("JOURNAL", &journal)
            .replace("NAME", name)
            .replace("CODE", &code.to_string());
        program.script(&text).expect("a program");
    }

    /// Has the daemon's copy of the forge of `release` laid: where it lies.
    fn lays_forge(&self, release: &str) -> PathBuf {
        let release = ProgramRelease::leading(release).expect("a release");
        let copy = self.case.kept().lay(&Kept::ForgeOf(release));
        copy.expect("a copy")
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
        "rustfmt +nightly-2026-08-10 --config skip_children=true with settings\n"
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
            "rustfmt +nightly-2026-08-10 --config skip_children=true{edition} with settings\n"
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
/// is not made or the other file keeps its two spaces; format for `--no-verify` or a repository without settings.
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
    other.folder.run(&["rm", "-q", "rustfmt.toml"]);
    other.writes("b.rs", "b  file\n");
    assert_eq!(other.commits(&["-a"]), "");
    assert_eq!(other.committed("b.rs"), "b  file\n");
}

/// Breaks: ask for a line in our settings, and the repository's own are not followed; let a rustfmt that passes over a
/// setting lay the file out without it; or ask that of the toolchain that our settings name, too.
#[test]
fn a_repository_that_our_settings_name_nowhere_is_formatted_by_its_own() {
    let clone = Clone::open("");
    clone.writes("rustfmt.toml", "max_width = 90\n");
    clone.writes("b.rs", "b  file\n");
    let said = clone.commits(&["-a"]);
    assert_eq!(said, "co: formatted for this commit: b.rs\n");
    assert_eq!(clone.committed("b.rs"), "b file\n");
    let told = "rustfmt +stable --config skip_children=true with settings\n";
    assert_eq!(clone.case.journal(), told);

    clone.writes(
        "rustfmt.toml",
        "max_width = 90\nimports_layout = \"Vertical\"\n",
    );
    clone.writes("b.rs", "b  again\n");
    let said = clone.commits(&["-a"]);
    assert!(
        said.contains("does not know `imports_layout` of its `rustfmt.toml`"),
        "{said}"
    );
    assert_eq!(clone.committed("b.rs"), "b  again\n");
    assert_eq!(clone.case.journal(), told);

    let named = Clone::open("format = \"nightly-2026-08-10\"");
    named.writes("rustfmt.toml", "imports_layout = \"Vertical\"\n");
    named.writes("b.rs", "b  file\n");
    let said = named.commits(&["-a"]);
    assert_eq!(said, "co: formatted for this commit: b.rs\n");
}

/// The commit runs with another folder as its `HOME`, and the rustfmt stands in the user's own alone. Break: hand the commit's `HOME`
/// on, and no formatter is found.
#[test]
fn a_commit_is_formatted_by_the_programs_of_the_user_s_own_home() {
    let clone = Clone::open("");
    let programs = clone.case.path(".cargo/bin");
    fs::create_dir_all(&programs).expect("a folder");
    fs::rename(clone.case.path("bin/rustfmt"), programs.join("rustfmt"))
        .expect("a program");
    clone.writes("b.rs", "b  file\n");
    let elsewhere = tempfile::tempdir().expect("a folder");
    let env = Env(BTreeMap::from([
        ("HOME".into(), elsewhere.path().into()),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ]));
    let company = Company::new(&env, Build::compiled(), SystemClock);
    let home = Home::at(clone.case.path(""));
    let folders = ProgramFolders::default();
    let toolchain = Some("nightly-2026-08-10");
    let formatters = Formatters::new(&company, &env, (&home, &folders), toolchain);
    let formatted = formatters.run(&clone.folder, &["b.rs".to_owned()]);
    assert_eq!(formatted.files, ["b.rs".to_owned()].into(), "{formatted:?}");
    assert_eq!(clone.holds("b.rs"), "b file\n");
}

/// Breaks: start the rustfmt of whatever toolchain rustup names for the folder; or say nothing of it.
#[test]
fn a_toolchain_that_is_none_of_rustup_s_own_formats_nothing() {
    let clone = Clone::open("");
    let named = clone.folder.join("tools/bin/cargo");
    clone
        .case
        .path(".cargo/bin/rustup")
        .script(&format!("#!/bin/sh\necho '{}'\n", named.display()))
        .expect("a rustup");
    clone.has("clone/tools/bin/cargo", "the clone's", 0);
    clone.writes("b.rs", "b  file\n");
    let said = clone.commits(&["-a"]);
    assert!(
        said.contains("keeps its format: rustup names ")
            && said.contains("tools/bin/cargo"),
        "{said}"
    );
    assert_eq!(clone.committed("b.rs"), "b  file\n");
    assert_eq!(clone.case.journal(), "", "no program was started");
}

/// Breaks: format Solidity wherever a `foundry.toml` stands, or where a workflow only names the command or writes with it;
/// take the workflow's release before the job's; take the forge on PATH for the release that the workflow
/// checks with; start the release's own forge, which the lock may refuse, in place of the daemon's copy; start forge outside the folder of its settings; or stop a commit where the release is not there.
#[test]
fn solidity_is_formatted_by_the_forge_that_checks_its_format() {
    let clone = Clone::open("");
    clone.has("bin/forge", "another forge", 0);
    // It notes the path by which it was started.
    clone.has(".foundry/versions/v1.8.5/forge", "'\"$0\"'", 0);
    let copy = clone.lays_forge("1.8.5");
    for folder in ["contracts/src", ".github/workflows"] {
        fs::create_dir_all(clone.folder.join(folder)).expect("a folder");
    }
    clone.writes("contracts/foundry.toml", "[fmt]\nline_length = 100\n");
    let commits = |workflow: &str, text: &str| {
        clone.writes(".github/workflows/ci.yml", workflow);
        clone.writes("contracts/src/A.sol", text);
        clone.folder.run(&["add", "."]);
        clone.commits(&[])
    };

    let runs = |command: &str| {
        format!("# forge fmt --check\njobs:\n  ci:\n    steps:\n      - run: {command}\n")
    };
    let release = "env:\n  FOUNDRY_VERSION: v1.8.5\n";
    for (at, command) in ["forge test", "forge fmt --raw -", "echo forge fmt --check"]
        .into_iter()
        .enumerate()
    {
        let text = format!("a  file, {at}\n");
        assert_eq!(commits(&(runs(command) + release), &text), "");
    }

    let checks = runs("\"cd contracts && FOUNDRY_PROFILE=ci forge fmt --check\"");
    let named = |release: &str| format!("{checks}env:\n  FOUNDRY_VERSION: {release}\n");
    let formatted = "co: formatted for this commit: contracts/src/A.sol\n";
    for release in ["v1.8.5", "\"1.8.5\""] {
        let text = format!("a  file of {release}\n");
        assert_eq!(commits(&named(release), &text), formatted);
        assert_eq!(
            clone.committed("contracts/src/A.sol"),
            text.replace("  ", " ")
        );
    }
    let once = format!("{} fmt in contracts\n", copy.display());
    assert_eq!(clone.case.journal(), once.repeat(2));
    clone.has(".foundry/versions/v1.8.6/forge", "no copy", 0);

    for (workflow, why) in [
        (checks.clone(), "names Foundry's release"),
        (named("stable"), "names Foundry's release"),
        (named("v1.8.5-rc1"), "names Foundry's release"),
        (named("v1.8"), "names Foundry's release"),
        (
            named("v1.7.1"),
            "forge of Foundry's release 1.7.1 is not installed",
        ),
        (named("v1.8.6"), "daemon"),
    ] {
        let said = commits(&workflow, &format!("no  format by\n{workflow}"));
        assert!(
            said.contains("keeps its format: ") && said.contains(why),
            "{said}"
        );
    }
    let near = format!(
        "{}    env:\n      FOUNDRY_VERSION: v1.8.5\nenv:\n  FOUNDRY_VERSION: v1.7.1\n",
        checks
    );
    assert_eq!(commits(&near, "the  nearest\n"), formatted);
    assert_eq!(clone.case.journal(), once.repeat(3));
}

/// Breaks: start the Biome that the clone brings, or one of another release; say nothing where it does not read its
/// settings; format a file above which no settings stand, or one through a link; leave the lockfile out of the copies of
/// what is staged in part; or stop a commit where Biome is not there.
#[test]
fn scripts_are_formatted_by_the_biome_of_the_lockfile_that_no_clone_brings() {
    let clone = Clone::open("");
    fs::create_dir_all(clone.folder.join("web/src")).expect("a folder");
    clone.has("clone/web/node_modules/.bin/biome", "the clone's", 0);
    clone.writes(".gitignore", "node_modules\n");
    clone.writes("web/biome.json", "{}\n");
    let commits = |text: &str| {
        clone.writes("web/src/a.ts", text);
        clone.folder.run(&["add", "."]);
        clone.commits(&[])
    };
    let said = commits("a  one\n");
    assert!(said.contains("no `pnpm-lock.yaml` names"), "{said}");

    let locked = "packages:\n\n  '@biomejs/biome@2.6.11':\n    resolution: {}\n";
    clone.writes("pnpm-lock.yaml", locked);
    clone.has(".local/share/co-biome/2.5.8/biome", "another", 0);
    let said = commits("a  two\n");
    assert!(
        said.contains("co-biome/2.6.11/biome is not there"),
        "{said}"
    );
    assert_eq!(clone.committed("web/src/a.ts"), "a  two\n");
    assert_eq!(clone.case.journal(), "");

    clone.has(".local/share/co-biome/2.6.11/biome", "biome", 0);
    clone.writes("other.ts", "no  settings\n");
    let outside = clone.case.path("outside.ts");
    fs::write(&outside, "not  its own\n").expect("a file");
    symlink(&outside, clone.folder.join("web/src/link.ts")).expect("a link");
    let formatted = "co: formatted for this commit: web/src/a.ts\n";
    assert_eq!(commits("a  three\n"), formatted);
    assert_eq!(clone.committed("web/src/a.ts"), "a three\n");

    clone.writes("web/src/a.ts", "a  four\n");
    clone.folder.run(&["add", "."]);
    clone.writes("web/src/a.ts", "a  four\nmore  beside\n");
    assert_eq!(clone.commits(&[]), formatted);
    assert_eq!(clone.committed("web/src/a.ts"), "a four\n");
    assert_eq!(clone.holds("web/src/a.ts"), "a  four\nmore  beside\n");
    let told = ["lint", "format"].map(|verb| {
        format!("biome {verb} --write --no-errors-on-unmatched --files-ignore-unknown=true in web\n")
    });
    assert_eq!(clone.case.journal(), told.concat().repeat(2));
    assert_eq!(clone.committed("other.ts"), "no  settings\n");
    let left = fs::read_to_string(&outside).expect("the file");
    assert_eq!(left, "not  its own\n");

    let refuses =
        "#!/bin/sh\nprintf 'biome.json:2:1\\n  × Found an unknown key\\n' >&2\nexit 1\n";
    clone
        .case
        .path(".local/share/co-biome/2.6.11/biome")
        .script(refuses)
        .expect("a program");
    let said = commits("a  five\n");
    assert!(
        said.contains("keeps its format: × Found an unknown key"),
        "{said}"
    );
}

/// Breaks: let the one that does not start, or that a signal ends, take the others' work out of the commit; keep to itself
/// why the first of them gave nothing; or commit what it wrote half.
#[test]
fn a_formatter_without_an_end_keeps_no_other_s_work_back() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    clone.writes("foundry.toml", "");
    clone.writes("biome.json", "{}\n");
    clone.writes("pnpm-lock.yaml", "  '@biomejs/biome@2.6.11':\n");
    fs::create_dir_all(clone.folder.join(".github/workflows")).expect("a folder");
    clone.writes(
        ".github/workflows/ci.yml",
        "env:\n  FOUNDRY_VERSION: v1.8.5\njobs:\n  ci:\n    steps:\n      - run: forge fmt --check\n",
    );
    let forge = clone.case.path(".foundry/versions/v1.8.5/forge");
    fs::create_dir_all(forge.parent().expect("a folder")).expect("its folder");
    fs::write(forge, "#!/no/such/program\n").expect("a file");
    clone.lays_forge("1.8.5");
    let half = "#!/bin/sh\nfor file do :; done\n[ \"$1\" = lint ] && exit\nprintf ha > \"$file\"\nkill -9 $$\n";
    let biome = clone.case.path(".local/share/co-biome/2.6.11/biome");
    fs::create_dir_all(biome.parent().expect("a folder")).expect("its folder");
    biome.script(half).expect("a program");
    clone.writes("b.rs", "b  file\n");
    clone.writes("c.sol", "c  file\n");
    clone.writes("d.ts", "d  file\n");
    clone.folder.run(&["add", "."]);

    let said = clone.commits(&[]);

    assert!(
        said.starts_with(
            "co: formatted for this commit: b.rs; a file of this commit keeps"
        ),
        "{said}"
    );
    // Of several reasons the first is said.
    assert!(
        said.contains("kept/foundry/1.8.5/forge did not start"),
        "{said}"
    );
    assert_eq!(clone.committed("b.rs"), "b file\n");
    assert_eq!(clone.committed("c.sol"), "c  file\n");
    assert_eq!(clone.committed("d.ts"), "d  file\n");
    assert_eq!(clone.folder.run(&["status", "--porcelain"]), "");
}

/// Break: store the copy of a file that is staged in part as it stands, and the commit holds the form of the folder.
#[test]
fn a_file_staged_in_part_goes_through_its_filters() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    clone.writes(".gitattributes", "*.rs text eol=crlf\n");
    clone.writes("b.rs", "b  file\r\nmore\r\n");
    clone.folder.run(&["add", "."]);
    let beside = "b  file\r\nmore  beside\r\n";
    clone.writes("b.rs", beside);

    clone.commits(&[]);

    assert_eq!(clone.committed("b.rs"), "b file\nmore\n");
    assert_eq!(clone.holds("b.rs"), beside);
    assert_eq!(clone.folder.run(&["diff", "--cached", "--name-only"]), "");
}

/// Breaks: format all that the end of a merge takes, and it changes files that the other side alone wrote, staged in part or
/// not; or format nothing there.
#[test]
fn the_end_of_a_merge_formats_only_what_no_side_brought() {
    let clone = Clone::open("format = \"nightly-2026-08-10\"");
    let main = clone.folder.run(&["rev-parse", "--abbrev-ref", "HEAD"]);
    clone.folder.run(&["checkout", "-q", "-b", "other"]);
    clone.writes("theirs.rs", "their  file\n");
    clone.writes("parted.rs", "their  file\n");
    clone.writes("b.rs", "b of theirs\n");
    clone.folder.commit_all("theirs");
    clone.folder.run(&["checkout", "-q", main.trim()]);
    clone.writes("b.rs", "b of ours\n");
    clone.folder.commit_all("ours");
    let merge = ["merge", "-q", "--no-commit", "other"];
    assert!(clone.folder.git(&merge).is_err(), "both changed b.rs");
    clone.writes("b.rs", "b  of both\n");
    clone.folder.run(&["add", "b.rs"]);
    clone.writes("parted.rs", "their  file\nmore\n");

    let said = clone.commits(&[]);

    assert_eq!(said, "co: formatted for this commit: b.rs\n");
    assert_eq!(clone.committed("b.rs"), "b of both\n");
    assert_eq!(clone.committed("theirs.rs"), "their  file\n");
    assert_eq!(clone.committed("parted.rs"), "their  file\n");
}
