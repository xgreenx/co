//! An index of several languages: each reader's part, and what is told of one that is missing.

use crate::{
    CLIPPY,
    code::scip_of,
    compiled::{
        Outcome,
        Written as _,
    },
};
use co_callers::{
    Asked,
    Build,
    Compiler,
    Index,
    NoPart,
    Readers,
    Whose,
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
    sync::Mutex,
    time::Duration,
};
use tempfile::TempDir;

/// A program in which one function calls another.
const RUST: &str = "fn main() {\n    depart();\n}\n\nfn depart() {\n    drop(1);\n}\n";
/// A script beside it that does the same.
const PAGE: &str = "export function low() {\n  return 1\n}\n\nexport function top() {\n  return low()\n}\n";

/// What stands in for the indexer of scripts, beside the real git and cargo.
struct Machine {
    /// What each start of it writes; one that writes nothing ends well too.
    writes: Mutex<Vec<Option<Vec<u8>>>>,
    /// The settings that it was given.
    settings: Mutex<Vec<String>>,
    /// The programs that do not start.
    lacks: &'static [&'static str],
    /// How the indexer of scripts ends.
    ends: &'static str,
}

impl Machine {
    fn that_writes(writes: Vec<Option<Vec<u8>>>) -> Machine {
        Machine {
            writes: Mutex::new(writes),
            settings: Mutex::default(),
            lacks: &[],
            ends: "exit 0",
        }
    }

    fn without(lacks: &'static [&'static str]) -> Machine {
        Machine {
            lacks,
            ..Machine::that_writes(vec![Some(page())])
        }
    }
}

impl CommandRunner for Machine {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words = command.argv();
        if self.lacks.contains(&words[0].as_str()) {
            return Err(RunError::Spawn {
                program: words[0].clone(),
                source: ErrorKind::NotFound.into(),
            });
        }
        if words[0] != "scip-typescript" {
            return System::default().run(command);
        }
        let out = Path::new(&words[words.len() - 2]);
        // It stands beside the project's own, whose folder its paths begin at.
        let settings = out.with_file_name("code").join(&words[words.len() - 1]);
        let settings = fs::read_to_string(settings).expect("the settings");
        self.settings.lock().expect("them").push(settings);
        if let Some(scip) = self.writes.lock().expect("them").remove(0) {
            fs::write(out, scip).expect("written");
        }
        let end = ["sh", "-c", self.ends].map(str::to_owned);
        System::default().run(&Command::new(end, Duration::from_secs(10)))
    }
}

/// What the indexer of scripts writes of the page.
fn page() -> Vec<u8> {
    let names = [
        ("export function low", "page/`page.js`/", Some("")),
        (
            "export function low",
            "page/`page.js`/low().",
            Some("export function low"),
        ),
        (
            "export function top",
            "page/`page.js`/top().",
            Some("export function top"),
        ),
        ("  return low", "page/`page.js`/low().", None),
    ];
    scip_of("page/page.js", PAGE, &names)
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

    /// One of two languages, whose settings leave the page out.
    fn of_two() -> Outcome<Station> {
        Station::of(&[
            (
                "Cargo.toml",
                "[package]\nname = \"station\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("src/main.rs", RUST),
            ("page/page.js", PAGE),
            ("page/tool.mts", "export {}\n"),
            ("tsconfig.json", "{\"include\": [\"other\"]}\n"),
        ])
    }

    fn commit(&self) -> Outcome<Sha> {
        Ok(self.code.path().commit_all("a train").parse()?)
    }

    /// What all readers find in `commit`.
    fn read(&self, commit: &Sha, machine: &Machine) -> Result<Index, NoPart> {
        self.read_by(commit, machine, (&CLIPPY, crate::NOWHERE.as_ref()))
    }

    /// What the lints find in the scripts as they are now, by the programs in `typescript`, without the indexer of scripts.
    pub(crate) fn linted(&self, typescript: &Path) -> Result<Index, NoPart> {
        self.scripts(&Machine::without(&["scip-typescript"]), typescript)
    }

    /// The index of a page, written, with the lints by the programs in `typescript`.
    pub(crate) fn indexed(typescript: &Path) -> Outcome<String> {
        let page = Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)])?;
        let machine = Machine::that_writes(vec![Some(self::page())]);
        Ok(String::from_utf8(
            page.scripts(&machine, typescript)?.written()?,
        )?)
    }

    /// What is read of scripts, which needs no clippy.
    fn scripts(&self, machine: &Machine, typescript: &Path) -> Result<Index, NoPart> {
        let commit = self.commit().expect("a commit");
        self.read_by(&commit, machine, (crate::NOWHERE.as_ref(), typescript))
    }

    fn read_by(
        &self,
        commit: &Sha,
        machine: &Machine,
        (clippy, typescript): (&Path, &Path),
    ) -> Result<Index, NoPart> {
        let kept = self.kept.path().canonicalize().expect("a folder");
        let build = Build {
            clone: self.code.path(),
            folder: &kept,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy,
            compiler: Compiler::SERVES,
            typescript,
            whose: Whose::Ours,
        };
        Readers::of(build).index(commit, machine)
    }

    fn written(&self, machine: &Machine) -> Outcome<String> {
        let index = self.read(&self.commit()?, machine)?;
        Ok(String::from_utf8(index.written()?)?)
    }
}

/// Breaks: keep the part of one language alone; or have the calls of the second part name the items of the first.
#[test]
fn a_repository_of_two_languages_has_the_parts_of_both() -> Outcome {
    let station = Station::of_two()?;
    let base = station.commit()?;
    let index = station.read(&base, &Machine::that_writes(vec![Some(page())]))?;
    station
        .code
        .path()
        .put("page/page.js", &PAGE.replace("return 1", "return 2"))?;
    station
        .code
        .path()
        .put("src/main.rs", &RUST.replace("drop(1)", "drop(2)"))?;
    let asked = Asked {
        clone: station.code.path(),
        base,
        head: station.commit()?,
    };
    let changed = index.reaches(&asked, None, &System::default())?.changed;
    let callers = |of: &str| -> Vec<&str> {
        let one = changed.iter().filter(|one| one.name.ends_with(of));
        let callers = one.flat_map(|one| &one.callers);
        callers.map(|caller| caller.step.name.as_str()).collect()
    };
    assert_eq!(callers("low"), ["page::page.js::top"], "{changed:?}");
    assert_eq!(callers("depart"), ["main"], "{changed:?}");
    Ok(())
}

/// Breaks: give no index where one language gives none; say nothing of it; or tell a missing program as the commit's fault,
/// which no later try would mend.
#[test]
fn without_the_indexer_of_scripts_the_rest_is_read_and_a_line_says_so() -> Outcome {
    let machine = Machine::without(&["scip-typescript"]);
    let index = Station::of_two()?.written(&machine)?;
    assert!(index.contains("depart"), "{index}");
    let said =
        "The JavaScript and TypeScript was not read: `scip-typescript` is not installed.";
    assert!(index.contains(said), "{index}");
    let scripts = Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)])?;
    let refused = scripts.read(&scripts.commit()?, &machine);
    assert!(
        matches!(refused, Err(NoPart::NotInstalled(_))),
        "{refused:?}"
    );
    Ok(())
}

/// Break: take a missing `node`, or a kill, for a fault of the scripts, which no later try would mend.
#[test]
fn an_indexer_that_did_not_run_is_no_fault_of_the_commit() -> Outcome {
    let scripts = Station::of(&[("package.json", "{}"), ("page/page.js", PAGE)])?;
    let commit = scripts.commit()?;
    let ended = |ends| {
        let machine = Machine {
            ends,
            ..Machine::that_writes(vec![None])
        };
        scripts.read(&commit, &machine)
    };
    let refused = ended("exit 127");
    assert!(
        matches!(&refused, Err(NoPart::NotInstalled(why)) if why == "`node` is not installed"),
        "{refused:?}"
    );
    let refused = ended("kill -9 $$");
    assert!(matches!(refused, Err(NoPart::ForNow(_))), "{refused:?}");
    Ok(())
}

/// Break: keep an index without the Rust code because cargo did not start this once.
#[test]
fn a_part_that_another_try_may_give_leaves_no_index() -> Outcome {
    let station = Station::of_two()?;
    let refused = station.read(&station.commit()?, &Machine::without(&["cargo"]));
    assert!(matches!(refused, Err(NoPart::ForNow(_))), "{refused:?}");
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
    let index = station.written(&Machine::that_writes(vec![Some(page())]))?;
    assert!(index.contains("page::page.js::low"), "{index}");
    assert!(
        index.contains("The Rust was not read: error[E0425]"),
        "{index}"
    );
    Ok(())
}

/// Breaks: read what the project's settings name alone; give up where they do not read, as those that take a package's; or
/// leave a file of ours in the checkout.
#[test]
fn every_script_is_read_whatever_the_project_s_settings_say() -> Outcome {
    let station = Station::of_two()?;
    let machine = Machine::that_writes(vec![None, Some(page())]);
    let index = station.written(&machine)?;
    assert!(index.contains("page::page.js::low"), "{index}");
    let files = r#""files":["page/page.js","page/tool.mts"],"include":[]}"#;
    let settings = machine.settings.lock().expect("them");
    assert_eq!(
        *settings,
        [
            format!(
                r#"{{"extends":"./tsconfig.json","compilerOptions":{{"allowJs":true}},{files}"#
            ),
            format!(
                r#"{{"compilerOptions":{{"allowJs":true,"jsx":"preserve","module":"esnext","moduleResolution":"bundler","target":"esnext"}},{files}"#
            ),
        ]
    );
    let code = station.kept.path().join("code");
    assert_eq!(code.run(&["status", "--porcelain"]), "");
    Ok(())
}

/// Break: write an index of nothing for a repository in another language.
#[test]
fn code_that_nobody_reads_is_told_so() -> Outcome {
    let station = Station::of(&[("main.go", "package main\n")])?;
    let refused = station.read(&station.commit()?, &Machine::without(&[]));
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
    let twice = Machine::that_writes(vec![Some(page()), Some(page())]);
    station.written(&twice)?;
    let code = station.kept.path().join("code");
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
    station.written(&twice)?;
    assert!(code.join("kept").exists());
    Ok(())
}
