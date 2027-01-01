//! An index of several languages: each reader's part, and what is told of one that is missing.

use crate::{
    CLIPPY,
    compiled::{
        Outcome,
        Written as _,
    },
    scriptlints::Place,
};
use co_callers::{
    Asked,
    Build,
    Compiler,
    Index,
    NoPart,
    Opened,
    Readers,
    STOP,
    USUAL,
    Whose,
    Why,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    time::Duration,
};
use tempfile::TempDir;

/// A program in which one function calls another.
const RUST: &str = "fn main() {\n    depart();\n}\n\nfn depart() {\n    drop(1);\n}\n";
/// A script beside it that does the same.
const PAGE: &str = "export function low() {\n  return 1\n}\n\nexport function top() {\n  return low()\n}\n";

/// What the script tells of the page.
pub(crate) const TOLD: &str = r#"{
  "symbols": ["scip-typescript npm . . page/`page.js`/", "scip-typescript npm . . page/`page.js`/low().",
    "scip-typescript npm . . page/`page.js`/top()."],
  "files": [{"file": "page/page.js", "names": [[1, 0, 0, 1, 8], [1, 16, 1, 1, 3], [5, 16, 2, 5, 7], [6, 9, 1]]}],
  "finds": [],
  "unread": [],
  "broken": []
}"#;

/// This machine without cargo.
struct NoCargo;

impl CommandRunner for NoCargo {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words = command.argv();
        if words[0] == "cargo" {
            return Err(RunError::Spawn {
                program: words[0].clone(),
                source: ErrorKind::NotFound.into(),
            });
        }
        System::default().run(command)
    }
}

/// A repository and the folder of its build.
pub(crate) struct Station {
    code: TempDir,
    kept: TempDir,
}

impl Station {
    pub(crate) fn of(files: &[(&str, &str)]) -> Outcome<Station> {
        let station = Station {
            code: tempfile::tempdir()?,
            kept: tempfile::tempdir()?,
        };
        let code = station.code.path();
        code.init("main");
        for (file, text) in files {
            code.put(file, text)?;
        }
        if code.join("Cargo.toml").exists() {
            code.lock()?;
        }
        Ok(station)
    }

    /// One of two languages.
    fn of_two() -> Outcome<Station> {
        Station::of(&[
            (
                "Cargo.toml",
                "[package]\nname = \"station\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("src/main.rs", RUST),
            ("page/page.js", PAGE),
            ("page/tool.mts", "export {}\n"),
            ("tsconfig.json", "{}\n"),
        ])
    }

    /// The folder of the code.
    pub(crate) fn code(&self) -> &Path {
        self.code.path()
    }

    pub(crate) fn commit(&self) -> Outcome<Sha> {
        Ok(self.code.path().commit_all("a train").parse()?)
    }

    /// A commit that holds what is there now in each of `times` folders, which git keeps once.
    fn repeated(&self, times: usize) -> Outcome<Sha> {
        let code = self.code.path();
        let git = |args: &[&str], input: String| -> Outcome<String> {
            let command = Command::git(args, Duration::from_secs(60));
            let done = System::default().run(&command.cwd(code).input(input))?;
            Ok(String::from_utf8(done.checked()?.stdout)?.trim().to_owned())
        };
        let once = git(
            &["rev-parse", &format!("{}^{{tree}}", self.commit()?)],
            String::new(),
        )?;
        let folders = (0..times).map(|nth| format!("040000 tree {once}\t{nth}\n"));
        let tree = git(&["mktree"], folders.collect())?;
        let commit = git(&["commit-tree", "-m", "many trains", &tree], String::new())?;
        Ok(commit.parse()?)
    }

    /// What all readers find in `commit`, with the programs in `typescript`.
    fn read(&self, commit: &Sha, typescript: &Path) -> Result<Index, NoPart> {
        self.build(&CLIPPY, typescript, |readers| {
            readers.index(commit, &System::default())
        })
    }

    /// What is read of scripts alone as they are now, which needs no clippy.
    pub(crate) fn scripts(&self, typescript: &Path) -> Result<Index, NoPart> {
        self.scripts_at(&self.commit().expect("a commit"), typescript)
    }

    pub(crate) fn scripts_at(
        &self,
        commit: &Sha,
        typescript: &Path,
    ) -> Result<Index, NoPart> {
        self.build(crate::NOWHERE.as_ref(), typescript, |readers| {
            readers.index(commit, &System::default())
        })
    }

    fn build<T>(
        &self,
        clippy: &Path,
        typescript: &Path,
        with: impl FnOnce(Readers<'_>) -> T,
    ) -> T {
        let kept = self.kept.path().canonicalize().expect("a folder");
        let build = Build {
            clone: self.code.path(),
            folder: &kept,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript,
            whose: Whose::Ours,
            opened: Opened::default(),
        };
        with(Readers::of(build, self.kept.path()))
    }

    fn written(&self, typescript: &Path) -> Outcome<String> {
        let index = self.read(&self.commit()?, typescript)?;
        Ok(String::from_utf8(index.written()?)?)
    }

    /// Who calls what the change of `edits` changes, from the index that `reads` makes before it: the callers of each function.
    fn callers(
        &self,
        edits: &[(&str, &str)],
        reads: impl FnOnce(&Sha) -> Result<Index, NoPart>,
    ) -> Outcome<Vec<String>> {
        let base = self.commit()?;
        let index = reads(&base)?;
        for (file, text) in edits {
            self.code.path().put(file, text)?;
        }
        let asked = Asked {
            clone: self.code.path(),
            base,
            head: self.commit()?,
        };
        let changed = index.reaches(&asked, None, &System::default())?.changed;
        let callers = changed.iter().flat_map(|one| {
            let callers = one.callers.iter();
            callers.map(|caller| format!("{} <- {}", one.name, caller.step.name))
        });
        Ok(callers.collect())
    }
}

/// Breaks: keep the part of one language alone; or have the calls of the second part name the items of the first.
#[test]
fn a_repository_of_two_languages_has_the_parts_of_both() -> Outcome {
    let station = Station::of_two()?;
    let place = Place::that_writes(TOLD)?;
    let edits = [
        ("page/page.js", PAGE.replace("return 1", "return 2")),
        ("src/main.rs", RUST.replace("drop(1)", "drop(2)")),
    ];
    let edits = edits.each_ref().map(|(file, text)| (*file, text.as_str()));
    let callers = station.callers(&edits, |base| station.read(base, place.path()))?;
    assert_eq!(
        callers,
        ["depart <- main", "page::page.js::low <- page::page.js::top"]
    );
    Ok(())
}

/// Breaks: read the lines or the numbers of the names that the script tells one too far; or take a name for its declaration.
#[test]
fn a_call_that_the_script_tells_is_in_the_index() -> Outcome {
    let of_page = || Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)]);
    let station = of_page()?;
    let place = Place::that_writes(TOLD)?;
    let edit = PAGE.replace("return 1", "return 2");
    let callers = station.callers(&[("page/page.js", &edit)], |base| {
        station.scripts_at(base, place.path())
    })?;
    assert_eq!(callers, ["page::page.js::low <- page::page.js::top"]);
    let few = TOLD.replace("[6, 9, 1]", "[6, 9, 3]");
    let refused = of_page()?.scripts(Place::that_writes(&few)?.path());
    assert!(matches!(refused, Err(NoPart::InCommit(_))), "{refused:?}");
    Ok(())
}

/// Breaks: give no index where one language gives none; say nothing of it; or tell a missing program as the commit's fault,
/// which no later try would mend.
#[test]
fn without_the_compiler_of_scripts_the_rest_is_read_and_a_line_says_so() -> Outcome {
    let index = Station::of_two()?.written(crate::NOWHERE.as_ref())?;
    assert!(index.contains("depart"), "{index}");
    let said = "The JavaScript and TypeScript was not read: /nowhere/node is not there; `npm install --prefix";
    assert!(index.contains(said), "{index}");
    let scripts = Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)])?;
    let refused = scripts.scripts(crate::NOWHERE.as_ref());
    assert!(
        matches!(refused, Err(NoPart::NotInstalled { .. })),
        "{refused:?}"
    );
    Ok(())
}

/// Breaks: throw the scripts away because cargo did not start this once; or keep them as if no other try gave the Rust.
#[test]
fn a_part_that_another_try_may_give_leaves_the_others() -> Outcome {
    let station = Station::of_two()?;
    let commit = station.commit()?;
    let place = Place::that_writes(TOLD)?;
    let index = station.build(&CLIPPY, place.path(), |readers| {
        readers.index(&commit, &NoCargo)
    })?;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("page::page.js::low"), "{index}");
    assert!(index.contains("The Rust was not read: "), "{index}");
    assert!(index.contains(r#""later":true"#), "{index}");
    Ok(())
}

/// Break: tell of Rust that does not compile nothing beside the scripts.
#[test]
fn rust_that_does_not_compile_leaves_the_scripts() -> Outcome {
    let station = Station::of_two()?;
    station
        .code
        .path()
        .put("src/main.rs", "fn main() {\n    arrive();\n}\n")?;
    let index = station.written(Place::that_writes(TOLD)?.path())?;
    assert!(index.contains("page::page.js::low"), "{index}");
    assert!(
        index.contains("The code of the top folder was not read: error[E0425]"),
        "{index}"
    );
    Ok(())
}

/// Break: keep the scripts alone for a commit whose Rust a stop cut off.
#[test]
fn a_part_that_a_stop_cut_off_leaves_no_index() -> Outcome {
    let station = Station::of_two()?;
    let place = Place::that_writes(TOLD)?;
    station
        .code
        .path()
        .put("src/main.rs", "fn main() {\n    arrive();\n}\n")?;
    let commit = station.commit()?;
    let stop = station.kept.path().canonicalize()?.with_extension(STOP);
    fs::write(&stop, "")?;
    let refused = station.read(&commit, place.path());
    fs::remove_file(&stop)?;
    assert!(matches!(refused, Err(NoPart::ForNow(_))), "{refused:?}");
    Ok(())
}

/// Break: keep a part that was read while a stop came, which may lack what the stop cut off.
#[test]
fn a_part_that_ended_after_a_stop_leaves_no_index() -> Outcome {
    let station = Station::of(&[("package.json", "{}\n"), ("page/page.js", PAGE)])?;
    let place = Place::that_writes(TOLD)?;
    let commit = station.commit()?;
    station.scripts_at(&commit, place.path())?;
    let stop = station.kept.path().canonicalize()?.with_extension(STOP);
    fs::write(&stop, "")?;
    let refused = station.scripts_at(&commit, place.path());
    fs::remove_file(&stop)?;
    assert!(matches!(refused, Err(NoPart::ForNow(_))), "{refused:?}");
    Ok(())
}

/// Break: write an index of nothing for a repository in another language.
#[test]
fn code_that_nobody_reads_is_told_so() -> Outcome {
    let station = Station::of(&[("main.go", "package main\n")])?;
    let refused = station.scripts(crate::NOWHERE.as_ref());
    let Err(NoPart::InCommit(why)) = refused else {
        return Err(format!("{refused:?}").into());
    };
    assert_eq!(why, "this repository holds no code that can be read here");
    Ok(())
}

/// Breaks: fail for ever at the locks that a killed git left in the checkout; or make it anew, whose times have cargo compile
/// all of it again.
#[test]
fn a_checkout_that_was_cut_off_goes_on() -> Outcome {
    let station = Station::of_two()?;
    let place = Place::that_writes(TOLD)?;
    station.written(place.path())?;
    let code = station.kept.path().join("checkout");
    for left in [
        ".git/config.lock",
        ".git/index.lock",
        ".git/HEAD.lock",
        "kept",
    ] {
        fs::write(code.join(left), "")?;
    }
    station
        .code
        .path()
        .put("src/main.rs", &RUST.replace("drop(1)", "drop(2)"))?;
    station.written(place.path())?;
    assert!(code.join("kept").exists());
    Ok(())
}

/// Breaks: hold the paths of a commit however many they are; write its files to the disk however much they take; or take such
/// a commit for one that another try may read.
#[test]
fn a_commit_that_takes_too_much_is_not_read() -> Outcome {
    let large = "/".repeat(1 << 20);
    let long = format!("{}.js", "a".repeat(200));
    let script = ("package.json", "{}");
    let rust = (
        "Cargo.toml",
        "[package]\nname = \"station\"\nversion = \"0.1.0\"\n",
    );
    let paths = "the paths of the commit take more than 16 MB";
    let files = "the files of the commit take more than 2048 MB";
    let place = Place::that_writes(TOLD)?;
    for (first, second, times, why) in [
        (script, (long.as_str(), PAGE), 80_000, paths),
        (script, ("a.js", large.as_str()), 2_048, files),
        // A small file takes a block of the disk.
        (script, ("a.js", PAGE), 270_000, files),
        (rust, ("src/main.rs", large.as_str()), 2_048, files),
    ] {
        let station = Station::of(&[first, second])?;
        let refused = station.scripts_at(&station.repeated(times)?, place.path());
        assert!(
            matches!(&refused, Err(NoPart::InCommit(said)) if said == why),
            "{why}: {refused:?}"
        );
        assert!(!station.kept.path().join("checkout").exists(), "{why}");
    }
    Ok(())
}

/// Break: hold all lines of a change however much they are.
#[test]
fn a_change_of_too_many_lines_is_not_followed() -> Outcome {
    let station = Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)])?;
    let base = station.commit()?;
    let index = station.scripts_at(&base, Place::that_writes(TOLD)?.path())?;
    station.code().put("page/large.txt", &"/".repeat(1 << 20))?;
    let asked = Asked {
        clone: station.code(),
        base,
        head: station.repeated(64)?,
    };
    let refused = index.reaches(&asked, None, &System::default());
    let why = "the lines that the change touches take more than 64 MB";
    assert_eq!(
        refused.err().map(|refused| refused.to_string()).as_deref(),
        Some(why)
    );
    Ok(())
}

/// Breaks: leave out what tells where code is started, or a file that goes; or take a text, the settings of a build or the
/// version of a dependency for code.
#[test]
fn a_change_of_what_is_read_is_told_from_one_of_texts() -> Outcome {
    let station = Station::of(&[("src/old.rs", RUST), ("README.md", "a station\n")])?;
    let code = station.code().to_owned();
    let mut from = station.commit()?;
    for (file, reads) in [
        ("src/main.rs", true),
        ("page/page.tsx", true),
        ("chain/src/Fare.sol", true),
        ("page/index.html", true),
        ("page/wrangler.jsonc", true),
        ("callers.toml", true),
        ("README.md", false),
        ("Cargo.toml", false),
        ("Cargo.lock", false),
        ("package.json", false),
        ("docs/callers.toml", false),
        ("src/fares.sql", false),
    ] {
        code.put(file, "# changed\n")?;
        let to = station.commit()?;
        let git = System::default();
        let read = |lacks| Readers::any_reads(&code, (&from, &to), lacks, &git);
        assert_eq!(read(false)?, reads, "{file}");
        let may_mend = !["README.md", "src/fares.sql"].contains(&file);
        assert_eq!(read(true)?, may_mend, "{file}");
        from = to;
    }
    fs::remove_file(code.join("src/old.rs"))?;
    let to = station.commit()?;
    let git = System::default();
    assert!(
        Readers::any_reads(&code, (&from, &to), false, &git)?,
        "one goes"
    );
    assert!(
        !Readers::any_reads(&code, (&to, &to), true, &git)?,
        "nothing"
    );
    Ok(())
}

/// Git's answer for a commit of a hundred thousand folders, each a project of its own that holds a library alone.
struct ManyFolders;

impl CommandRunner for ManyFolders {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let paths =
            (0..100_000).map(|one| format!("p{one}/lib/A.sol\0p{one}/remappings.txt\0"));
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: paths.collect::<String>().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Break: hold each contract against each folder with settings, and this takes many minutes, past the limit of a test.
#[test]
fn the_folder_of_a_contract_is_looked_up() -> Outcome {
    let commit = "a".repeat(40).parse()?;
    let nothing = Readers::nothing_at(Path::new("/"), &commit, &ManyFolders);
    assert_eq!(nothing, Some(Why::NoCode));
    Ok(())
}
