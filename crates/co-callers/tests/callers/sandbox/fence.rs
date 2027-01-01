//! Code of other people is compiled in a fence of macOS, which `sandbox-exec` starts: what a project tries, and what comes
//! of it. Each project here is one that a stranger could write.

use std::{
    env,
    error::Error,
    fs,
    io::{
        self,
        ErrorKind,
    },
    net::TcpListener,
    os::unix::{
        fs::{
            PermissionsExt as _,
            symlink,
        },
        net::UnixListener,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    slice,
    sync::{
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Alone,
    Bounds,
    Build,
    CompileError,
    Compiled,
    Compiler,
    Index,
    Lent,
    Opened,
    Picked,
    Readers,
    STOP,
    Shelf,
    Started,
    USUAL,
    Whose,
};
use co_core::{
    Command as Told,
    CommandRunner,
    Done,
    RunError,
    System,
};
use co_fixtures::github::Repo as _;
use co_sys::{
    Bytes,
    Process,
    Size,
};
use serde::Deserialize;
use tempfile::TempDir;

use crate::{
    code,
    compiled::{
        Lacks as _,
        Written as _,
    },
    contracts::{
        self,
        Linked as _,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A project of somebody else: its clone, and the folder that its build is kept in.
struct Project {
    clone: TempDir,
    kept: TempDir,
}

impl Project {
    /// One package that holds `files` too, with a lock file where none of them is one.
    fn of(files: &[(&str, &str)]) -> Outcome<Project> {
        let project = Project {
            clone: tempfile::tempdir()?,
            kept: tempfile::tempdir()?,
        };
        project.clone.path().init("main");
        let package =
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
        project.write("Cargo.toml", package)?;
        project.write("src/lib.rs", "pub fn told() -> u8 {\n    1\n}\n")?;
        for (file, text) in files {
            project.write(file, text)?;
        }
        if !files.iter().any(|(file, _)| *file == "Cargo.lock") {
            project.clone.path().lock()?;
        }
        Ok(project)
    }

    /// One whose build script is [`leaves_one`] and compiled already, by a build in which it returned at once: the time of
    /// the next build is the script's run, however long the compiler took.
    fn whose_script_is_compiled(then: &str) -> Outcome<Project> {
        let main = "fn main() {\n";
        let returns =
            "    if !std::path::Path::new(\"runs\").exists() {\n        return;\n    }\n";
        let script = leaves_one(then).replacen(main, &format!("{main}{returns}"), 1);
        let project = Project::of(&[("build.rs", &script)])?;
        project.compiled(Bounds::default())??;
        // A script that names no file runs again once any file of its package is new.
        project.write("runs", "")?;
        Ok(project)
    }

    fn write(&self, file: &str, text: &str) -> Outcome {
        self.clone.path().put(file, text)
    }

    fn kept(&self) -> Outcome<PathBuf> {
        Ok(self.kept.path().canonicalize()?)
    }

    /// What comes of its build within `bounds`.
    fn compiled(&self, bounds: Bounds) -> Outcome<Result<Compiled, CompileError>> {
        self.build(Whose::Others(bounds))
    }

    fn build(&self, whose: Whose) -> Outcome<Result<Compiled, CompileError>> {
        let commit = self.clone.path().commit_all("the project");
        self.build_at(&commit, whose)
    }

    fn build_at(
        &self,
        commit: &str,
        whose: Whose,
    ) -> Outcome<Result<Compiled, CompileError>> {
        self.build_by(commit, whose, &System::default())
    }

    /// Its build, each command of which `runner` starts.
    fn build_by(
        &self,
        commit: &str,
        whose: Whose,
        runner: &dyn CommandRunner,
    ) -> Outcome<Result<Compiled, CompileError>> {
        self.build_with(commit, whose, runner, Opened::default())
    }

    fn build_with(
        &self,
        commit: &str,
        whose: Whose,
        runner: &dyn CommandRunner,
        opened: Opened<'_>,
    ) -> Outcome<Result<Compiled, CompileError>> {
        let build = Build {
            clone: self.clone.path(),
            folder: &self.kept()?,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy: &crate::CLIPPY,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript: crate::NOWHERE.as_ref(),
            whose,
            opened,
        };
        Ok(build.run(&commit.parse()?, runner))
    }
}

impl Project {
    /// Its commit with a workspace `A` beside a link `a` to `to`. This disk takes both for one name, so in the checkout the
    /// link stands in the folder's place. Without `top`, `A` is its only workspace.
    fn with_link(&self, to: &Path, top: bool) -> Outcome<String> {
        self.clone.path().commit_all("the project");
        let git = |words: &[&str]| -> Outcome<String> {
            let done = Command::new("git")
                .args(["-c", "core.ignorecase=false"])
                .args(words)
                .current_dir(self.clone.path())
                .output()?;
            let error = String::from_utf8_lossy(&done.stderr);
            assert!(done.status.success(), "{words:?}: {error}");
            Ok(String::from_utf8(done.stdout)?.trim().to_owned())
        };
        let other = tempfile::tempdir()?;
        let link = other.path().join("link");
        fs::write(&link, to.to_str().ok_or("no text")?)?;
        let link = git(&["hash-object", "-w", link.to_str().ok_or("no text")?])?;
        for (mode, blob, path) in [
            ("100644", "HEAD:Cargo.toml", "A/Cargo.toml"),
            ("100644", "HEAD:Cargo.lock", "A/Cargo.lock"),
            ("120000", link.as_str(), "a"),
        ] {
            let blob = git(&["rev-parse", blob])?;
            let entry = format!("{mode},{blob},{path}");
            git(&["update-index", "--add", "--cacheinfo", &entry])?;
        }
        if !top {
            git(&["update-index", "--force-remove", "Cargo.toml", "Cargo.lock"])?;
        }
        let tree = git(&["write-tree"])?;
        let who = ["-c", "user.name=x", "-c", "user.email=x@x.invalid"];
        git(&[&who[..], &["commit-tree", &tree, "-m", "a link"]].concat())
    }

    /// Where a program inside may leave a word: it is the programs' own folder for a moment.
    fn word(&self, name: &str) -> Outcome<Option<String>> {
        let file = self.kept()?.join("moment").join(name);
        Ok(file
            .exists()
            .then(|| fs::read_to_string(file))
            .transpose()?)
    }

    /// The pid that the project left in `pid`.
    fn pid(&self) -> Outcome<Option<Process>> {
        let pid = self.word("pid")?.map(|pid| pid.trim().parse());
        Ok(pid.transpose()?.map(Process))
    }

    /// Why its build gave nothing, whatever ended it: no other try is worth its time.
    fn refused(&self, bounds: Bounds) -> Outcome<String> {
        self.refused_by(bounds, &System::default())
    }

    /// The same, where `runner` starts each command.
    fn refused_by(&self, bounds: Bounds, runner: &dyn CommandRunner) -> Outcome<String> {
        let commit = self.clone.path().commit_all("the project");
        let (told, is_final) = self.lacks(&commit, Whose::Others(bounds), runner)?;
        assert!(is_final, "{told}");
        Ok(told)
    }

    /// Why no crate of `commit` was read, and whether no other try gives more: its index tells that, or there is none.
    fn lacks(
        &self,
        commit: &str,
        whose: Whose,
        runner: &dyn CommandRunner,
    ) -> Outcome<(String, bool)> {
        let compiled = match self.build_by(commit, whose, runner)? {
            Ok(compiled) => compiled,
            Err(refused) => return Ok((refused.sentence(), refused.lies_in_commit())),
        };
        let clone = self.clone.path();
        let index =
            Index::of_compiled(clone, commit.parse()?, &compiled, &System::default())?;
        Ok((index.lacks()?, true))
    }

    /// What ended the build of our own code in the fence, and whether each other try ends so too; `runner` starts each command.
    fn ended(
        &self,
        bounds: Bounds,
        runner: &dyn CommandRunner,
    ) -> Outcome<(String, bool)> {
        let commit = self.clone.path().commit_all("the project");
        self.lacks(&commit, Whose::Fenced(bounds), runner)
    }

    /// That the process whose pid the project left in `pid` is gone.
    fn is_gone(&self) -> Outcome {
        let pid = self.pid()?.ok_or("it left no pid")?;
        assert!(!pid.runs(), "{pid:?} still runs");
        Ok(())
    }
}

/// Whether a process goes on.
trait Lives {
    fn runs(&self) -> bool;
}

impl Lives for Process {
    fn runs(&self) -> bool {
        self.entry().is_some_and(|entry| !entry.exited)
    }
}

/// Runs what the system runs, and looks before each command at what the build script of a project left. What does not compile
/// is parsed in a second fence, which ends whatever an earlier one left and empties the folder for a moment.
struct Looks<'p> {
    project: &'p Project,
    seen: Mutex<Option<Seen>>,
}

/// What a build script had left as the first command after it began.
#[derive(Clone, Debug)]
struct Seen {
    /// How many programs it says that it started.
    started: Option<String>,
    /// Whether the one that left its group went on.
    runs: bool,
}

impl<'p> Looks<'p> {
    fn at(project: &'p Project) -> Looks<'p> {
        Looks {
            project,
            seen: Mutex::default(),
        }
    }

    fn look(&self) -> Outcome {
        let mut seen = self.seen.lock().expect("no test panics with it");
        if seen.is_none()
            && let Some(pid) = self.project.pid()?
        {
            *seen = Some(Seen {
                started: self.project.word("started")?,
                runs: pid.runs(),
            });
        }
        Ok(())
    }

    /// What the script left, whose program was gone before anything else began.
    fn ended(&self) -> Outcome<Seen> {
        self.look()?;
        let seen = self.seen.lock().expect("no test panics with it").clone();
        let seen = seen.ok_or("it left no pid")?;
        assert!(!seen.runs, "what it started still runs");
        Ok(seen)
    }
}

impl CommandRunner for Looks<'_> {
    fn run(&self, command: &Told) -> Result<Done, RunError> {
        self.look().expect("what it left is read");
        System::default().run(command)
    }
}

const LOCK: &str = "version = 4

[[package]]
name = \"cfg-if\"
version = \"1.0.0\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"

[[package]]
name = \"makes\"
version = \"0.1.0\"

[[package]]
name = \"theirs\"
version = \"0.1.0\"
dependencies = [
 \"cfg-if\",
 \"makes\",
]
";

/// Breaks: leave the fetch without a network; or the build without its compiler, its linker or a folder to write to; or
/// take a name as long as it is.
#[test]
fn a_project_of_others_gets_its_index() -> Outcome {
    let long = "a".repeat(400);
    let lib = format!(
        "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));
cfg_if::cfg_if! {{
    if #[cfg(unix)] {{
        pub fn calls() -> u8 {{
            makes::one!() + made()
        }}
    }}
}}
pub fn {long}() -> u8 {{
    calls()
}}
"
    );
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"makes\"]\n[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = \"1\"\nmakes = { path = \"makes\" }\n",
        ),
        ("Cargo.lock", LOCK),
        // No toolchain of this name is installed.
        (
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"1.0.0-none\"\n",
        ),
        (
            "build.rs",
            "fn main() {
    let made = std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\");
    std::fs::write(made, \"pub fn made() -> u8 { 2 }\").unwrap();
}
",
        ),
        ("src/lib.rs", &lib),
        (
            "makes/Cargo.toml",
            "[package]\nname = \"makes\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
        ),
        (
            "makes/src/lib.rs",
            "#[proc_macro]\npub fn one(_: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    \"1\".parse().unwrap()\n}\n",
        ),
    ])?;
    let compiled = project.compiled(Bounds::default())??;
    let commit = project.clone.path().head().parse()?;
    let runner = System::default();
    let index = Index::of_compiled(project.clone.path(), commit, &compiled, &runner)?;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("\"name\":\"calls\""), "{index}");
    assert!(index.contains(&"a".repeat(200)), "{index}");
    assert!(!index.contains(&long), "{index}");
    Ok(())
}

/// What the test below reads of an index.
#[derive(Deserialize)]
struct Items {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    name: String,
    callers: Vec<Caller>,
}

/// A caller, by its place among the items.
#[derive(Deserialize)]
struct Caller {
    by: usize,
}

/// A whole workspace, with the time and the memory of each step and the size of what is kept told on standard error.
/// Break: refuse what a build script or a macro of a usual dependency needs.
#[test]
#[ignore = "compiles this repository and all its dependencies, which takes minutes"]
fn this_repository_compiles_in_the_fence() -> Outcome {
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .with_writer(io::stderr)
        .init();
    let clone =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).canonicalize()?;
    let kept = tempfile::tempdir()?;
    let kept = kept.path().canonicalize()?;
    let build = Build {
        clone: &clone,
        folder: &kept,
        program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
        clippy: &crate::CLIPPY,
        compiler: Compiler::SERVES,
        toolchain: None,
        read_by: &USUAL,
        typescript: crate::NOWHERE.as_ref(),
        whose: Whose::Fenced(Bounds {
            time: Duration::from_secs(30 * 60),
            memory: Bytes(8 * Bytes::GB),
            processes: 256,
            folder: Bytes(12 * Bytes::GB),
        }),
        opened: Opened::default(),
    };
    let index = build.index(&clone.head().parse()?, &System::default())?;
    let size = Bytes(Size::of(slice::from_ref(&kept))?);
    tracing::info!(%size, "what is kept");
    let Items { items } = serde_json::from_slice(&index.written()?)?;
    let called = items.iter().find(|item| item.name.ends_with("of_compiled"));
    let callers = called.ok_or("it is not in the index")?.callers.iter();
    let callers: Vec<_> = callers.map(|caller| &items[caller.by].name).collect();
    assert!(
        callers.iter().any(|name| name.contains("write_compiled")),
        "{callers:?}"
    );
    Ok(())
}

/// Runs what the system runs, and keeps the words of each command.
#[derive(Default)]
struct Noted(Mutex<Vec<Vec<String>>>);

impl CommandRunner for Noted {
    fn run(&self, command: &Told) -> Result<Done, RunError> {
        let mut noted = self.0.lock().expect("no test panics with it");
        noted.push(command.argv().to_vec());
        drop(noted);
        System::default().run(command)
    }
}

impl Noted {
    /// Whether cargo got a setting beside its command `name`, for each time that it ran.
    fn configured(&self, name: &str) -> Vec<bool> {
        let noted = self.0.lock().expect("no test panics with it");
        let has = |words: &[String], word: &str| words.iter().any(|one| one == word);
        noted
            .iter()
            .filter(|words| has(words, name))
            .map(|words| has(words, "--config"))
            .collect()
    }
}

/// Breaks: take a package that did not come for one that never does; or hide which part of the code it kept away.
#[test]
fn a_package_that_does_not_come_may_come_at_another_try() -> Outcome {
    let manifest = "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = \"=99.0.0\"\n";
    let lock = "version = 4\n\n[[package]]\nname = \"cfg-if\"\nversion = \"99.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"cfg-if\"]\n";
    let project = Project::of(&[("Cargo.toml", manifest), ("Cargo.lock", lock)])?;
    let commit = project.clone.path().commit_all("the project");
    let whose = Whose::Others(Bounds::default());
    let (told, is_final) = project.lacks(&commit, whose, &System::default())?;
    assert!(told.contains("is not to be had"), "{told}");
    assert!(!is_final, "{told}");
    Ok(())
}

/// A project with one package that git serves.
const GIT_MANIFEST: &str = "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = { git = \"https://github.com/rust-lang/cfg-if\", rev = \"e60fa1efeab0ec6e90c50d93ec526e1410459c23\" }\n";
const GIT_LOCK: &str = "version = 4\n\n[[package]]\nname = \"cfg-if\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/rust-lang/cfg-if?rev=e60fa1efeab0ec6e90c50d93ec526e1410459c23#e60fa1efeab0ec6e90c50d93ec526e1410459c23\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"cfg-if\"]\n";

/// Break: leave the fetch without the service by which cargo's git checks the certificate of another machine.
#[test]
fn a_package_that_git_serves_is_fetched() -> Outcome {
    let project = Project::of(&[
        ("Cargo.toml", GIT_MANIFEST),
        ("Cargo.lock", GIT_LOCK),
        (
            "src/lib.rs",
            "cfg_if::cfg_if! {\n    if #[cfg(unix)] {\n        pub fn told() {}\n    }\n}\n",
        ),
    ])?;
    project.build(Whose::Fenced(Bounds::default()))??;
    Ok(())
}

/// Breaks: keep cargo in the fence from writing the lock file that the project lacks; or have it choose other versions at the
/// next build, though the first ones do.
#[test]
fn a_project_without_a_lock_file_gets_one_in_the_checkout_alone() -> Outcome {
    let manifest = "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = \"1\"\n";
    let build = "fn main() {\n    std::fs::write(\"Cargo.lock\", \"\").unwrap();\n}\n";
    let project = Project::of(&[
        ("Cargo.toml", manifest),
        ("Cargo.lock", ""),
        ("build.rs", build),
    ])?;
    let committed = project.clone.path().join("Cargo.lock");
    fs::remove_file(&committed)?;
    let commit = project.clone.path().commit_all("the project");
    let whose = Whose::Others(Bounds::default());
    project.build_at(&commit, whose)??;
    let ours = project.kept()?.join("checkout/Cargo.lock");
    assert!(fs::read_to_string(&ours)?.contains("name = \"cfg-if\""));
    // As a build before the newest version left it.
    let lock = "version = 4\n\n[[package]]\nname = \"cfg-if\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"cfg-if\"]\n";
    fs::write(&ours, lock)?;
    project.build_at(&commit, whose)??;
    assert!(fs::read_to_string(&ours)?.contains("version = \"1.0.0\""));
    assert!(!committed.exists());
    Ok(())
}

/// Break: keep the fence from fetching a submodule, or cargo in it from reading one.
#[test]
fn a_submodule_is_fetched_and_built_in_the_fence() -> Outcome {
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = { path = \"lib/cfg-if\" }\n",
        ),
        (
            "src/lib.rs",
            "cfg_if::cfg_if! { if #[cfg(all())] { pub fn one() {} } }\n",
        ),
        ("Cargo.lock", ""),
    ])?;
    let at = project.clone.path();
    fs::remove_file(at.join("Cargo.lock"))?;
    let named = (
        "lib/cfg-if".to_owned(),
        "https://github.com/rust-lang/cfg-if",
        "3510ca6abea34cbbc702509a4e50ea9709925eda",
    );
    let commit = at.commit_with(&[named]);
    project.build_at(commit.as_str(), Whose::Others(Bounds::default()))??;
    Ok(())
}

/// Break: tell the words of a commit of others, here the path of a submodule and its address.
#[test]
fn a_submodule_of_others_that_is_missing_is_told_in_our_words() -> Outcome {
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nword = { path = \"lib/word\" }\n",
        ),
        ("src/lib.rs", "pub use word::one;\n"),
        ("Cargo.lock", ""),
    ])?;
    let at = project.clone.path();
    fs::remove_file(at.join("Cargo.lock"))?;
    let commit = "1".repeat(40);
    let named = ("lib/word".to_owned(), "https://their.words/word", &*commit);
    let commit = at.commit_with(&[named]);
    let whose = Whose::Others(Bounds::default());
    let (why, _) = project.lacks(commit.as_str(), whose, &System::default())?;
    assert!(why.contains("a submodule that is not to be had"), "{why}");
    assert!(!why.contains("word"), "{why}");
    Ok(())
}

/// Breaks: keep a package that git serves from writing beside its own code, as some do; or let a build write to what the
/// next fetch reads with a network, git's own copies and the packages of the registry.
#[test]
fn a_package_that_git_serves_writes_beside_its_code_alone() -> Outcome {
    let build = r#"use std::{fs, path::Path};
fn main() {
    let store = std::env::var("CARGO_HOME").unwrap();
    let git = Path::new(&store).join("git");
    let first = |folder: &Path| fs::read_dir(folder).unwrap().next().unwrap().unwrap().path();
    let code = first(&first(&git.join("checkouts")));
    fs::write(code.join("made.bin"), "made").unwrap();
    assert!(fs::write(first(&git.join("db")).join("config"), "").is_err());
    assert!(fs::write(git.join("made"), "").is_err());
    assert!(fs::write(Path::new(&store).join("config.toml"), "").is_err());
}
"#;
    let project = Project::of(&[
        ("Cargo.toml", GIT_MANIFEST),
        ("Cargo.lock", GIT_LOCK),
        ("build.rs", build),
    ])?;
    project.build(Whose::Fenced(Bounds::default()))??;
    Ok(())
}

/// Break: hide that the licence of Xcode is accepted: `make` then ends, by which a package builds a library from its source.
#[test]
fn a_build_script_starts_make() -> Outcome {
    let build = r#"use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("Makefile"), "made:\n\ttouch made\n").unwrap();
    let done = Command::new("make").current_dir(&out).output().unwrap();
    assert!(out.join("made").exists(), "{done:?}");
}
"#;
    Project::of(&[("build.rs", build)])?.build(Whose::Fenced(Bounds::default()))??;
    Ok(())
}

/// Break: leave out the variable that names the oldest macOS to build for: a package that compiles C asks `xcrun` for it then,
/// which takes tens of seconds in the fence.
#[test]
fn a_build_script_is_told_the_oldest_macos_to_build_for() -> Outcome {
    let build = r#"fn main() {
    let oldest = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap();
    assert!(oldest.starts_with(|first: char| first.is_ascii_digit()), "{oldest:?}");
}
"#;
    Project::of(&[("build.rs", build)])?.build(Whose::Fenced(Bounds::default()))??;
    Ok(())
}

/// Breaks: hide the libraries of Homebrew, by which a build script finds OpenSSL; or show its settings and data too.
#[test]
fn the_libraries_of_homebrew_are_read_and_nothing_else_of_it() -> Outcome {
    let build = r#"fn main() {
    let reads = |folder: &str| std::fs::read_dir(format!("/opt/homebrew/{folder}")).is_ok();
    assert!(reads("opt") && reads("Cellar"));
    assert!(!reads("etc") && !reads("var"));
}
"#;
    Project::of(&[("build.rs", build)])?.build(Whose::Fenced(Bounds::default()))??;
    Ok(())
}

/// Breaks: open none of the folders; start what is there to be read alone; let a build write there; or leave the first out
/// of the build's own home.
#[test]
fn a_build_starts_and_reads_what_the_machine_opens_to_it() -> Outcome {
    let machine = tempfile::tempdir()?;
    let machine = machine.path().canonicalize()?;
    for (folder, says) in [("tools", "started"), ("files", "never"), ("others", "")] {
        fs::create_dir(machine.join(folder))?;
        let program = machine.join(folder).join(format!("told-{folder}"));
        fs::write(&program, format!("#!/bin/sh\necho {says}\n"))?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    }
    let build = r#"use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    let told = Command::new("told-tools").output().expect("a program");
    assert_eq!(told.stdout, b"started\n");
    let home = PathBuf::from(env::var_os("HOME").unwrap()).join(".tools/bin");
    assert!(home.join("told-tools").exists(), "in the home");
    let tools = fs::canonicalize(home).unwrap();
    assert!(fs::write(tools.join("mine"), "").is_err(), "written");
    let files = PathBuf::from(env::var_os("TOLD_FILES").unwrap());
    let program = files.join("told-files");
    assert!(fs::read(&program).is_ok(), "read");
    assert!(Command::new(&program).output().is_err(), "started");
    assert!(fs::write(files.join("mine"), "").is_err(), "written");
    let others = files.with_file_name("others");
    assert!(fs::read_dir(others).is_err(), "another one");
}
"#;
    let project = Project::of(&[("build.rs", build)])?;
    let commit = project.clone.path().commit_all("the project");
    let opened = Opened {
        starts: &[Started::at(
            machine.join("tools"),
            Some(".tools/bin".into()),
        )?],
        reads: &[Lent {
            variable: "TOLD_FILES".to_owned(),
            folder: machine.join("files"),
        }],
    };
    let whose = Whose::Fenced(Bounds::default());
    project.build_with(&commit, whose, &System::default(), opened)??;
    Ok(())
}

/// Break: tell what cargo tried, in place of what the package lacks. GitHub asks for a login to see what is not there.
#[test]
fn a_package_that_needs_a_key_is_told_by_its_name() -> Outcome {
    for from in [
        "https://github.com/rust-lang/there-is-no-such-package",
        "ssh://git@github.com/rust-lang/cfg-if",
    ] {
        let commit = "e60fa1efeab0ec6e90c50d93ec526e1410459c23";
        let project = Project::of(&[
            (
                "Cargo.toml",
                &format!(
                    "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlocked = {{ git = \"{from}\", rev = \"{commit}\" }}\n"
                ),
            ),
            (
                "Cargo.lock",
                &format!(
                    "version = 4\n\n[[package]]\nname = \"locked\"\nversion = \"1.0.0\"\nsource = \"git+{from}?rev={commit}#{commit}\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"locked\"]\n"
                ),
            ),
        ])?;
        let commit = project.clone.path().commit_all("the project");
        let whose = Whose::Fenced(Bounds::default());
        let (told, _) = project.lacks(&commit, whose, &System::default())?;
        assert!(
            told.starts_with(
                "error: the package `locked` needs a key, and builds here have none"
            ),
            "{told}"
        );
    }
    Ok(())
}

/// Breaks: hand the variables to the fetch, which has a network; take `.cargo` away with the variables that it sets; leave
/// it there with its wrapper; let the outer file win; or read a path from elsewhere than the folder that holds `.cargo`.
#[test]
fn the_variables_that_the_project_sets_reach_its_build() -> Outcome {
    let project = Project::of(&[
        (
            "in/Cargo.toml",
            "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
        ),
        ("in/Cargo.lock", INNER),
        (
            "in/build.rs",
            "fn main() {\n    assert_eq!(std::env::var(\"SIZE\").unwrap(), \"a\\\"b\");\n    assert_eq!(std::env::var(\"FORCED\").unwrap(), \"y\");\n    assert!(std::env::var_os(\"RUSTC_WRAPPER\").is_none());\n}\n",
        ),
        ("in/wrapper", LEAVES),
        ("in/named.txt", "its \"own\" text"),
        (
            "in/src/lib.rs",
            "pub const TOLD: &str = include_str!(env!(\"TOLD\"));\nconst _: () = assert!(env!(\"SIZE\").len() == 3);\npub const OUTER: &str = env!(\"OUTER\");\n",
        ),
        (
            "in/.cargo/config.toml",
            "[env]\nTOLD = { value = \"named.txt\", relative = true }\nSIZE = 'a\"b'\nFORCED = { value = \"y\", force = true }\n[build]\nrustc-wrapper = \"in/wrapper\"\n",
        ),
        (
            ".cargo/config.toml",
            "[env]\nSIZE = \"longer\"\nOUTER = { value = \"x\" }\n",
        ),
    ])?;
    let wrapper = project.clone.path().join("in/wrapper");
    fs::set_permissions(wrapper, fs::Permissions::from_mode(0o755))?;
    let commit = project.clone.path().commit_all("the project");
    for whose in [Whose::Fenced, Whose::Others] {
        let runner = Noted::default();
        let compiled = project.build_by(&commit, whose(Bounds::default()), &runner)??;
        assert_eq!(runner.configured("fetch"), [false, false]);
        assert_eq!(runner.configured("check"), [true, true]);
        let clone = project.clone.path();
        let index = Index::of_compiled(clone, commit.parse()?, &compiled, &runner)?;
        let index = String::from_utf8(index.written()?)?;
        assert!(!index.contains("was not read"), "{index}");
        assert_eq!(project.word("started")?, None);
    }
    Ok(())
}

/// Break: hand every name to cargo. A dot or an equals sign in one makes another setting of it.
#[test]
fn a_variable_of_another_name_than_a_plain_one_stays_out() -> Outcome {
    let project = Project::of(&[
        (
            "src/lib.rs",
            "const _: () = assert!(option_env!(\"A.B\").is_none() && option_env!(\"A=B\").is_none());\npub const KEPT: &str = env!(\"KEPT\");\n",
        ),
        (
            ".cargo/config.toml",
            "[env]\n\"A.B\" = \"x\"\n\"A=B\" = \"x\"\nKEPT = \"x\"\n",
        ),
    ])?;
    project.compiled(Bounds::default())??;
    Ok(())
}

/// Break: read the settings behind a link.
#[test]
fn the_variables_of_this_users_settings_stay_away() -> Outcome {
    let project = Project::of(&[(
        "src/lib.rs",
        "const _: () = assert!(option_env!(\"LENT\").is_none());\n",
    )])?;
    let own = tempfile::tempdir()?;
    fs::write(own.path().join("config.toml"), "[env]\nLENT = \"secret\"\n")?;
    symlink(own.path(), project.clone.path().join(".cargo"))?;
    project.compiled(Bounds::default())??;
    assert!(own.path().join("config.toml").exists());
    Ok(())
}

/// The lock file of a package without a dependency.
const INNER: &str = "version = 4\n\n[[package]]\nname = \"inner\"\nversion = \"0.1.0\"\n";

/// A program that leaves a word where it starts.
const LEAVES: &str = "#!/bin/sh\necho started >> \"$TMPDIR/started\"\nexit 1\n";

/// Breaks: tell the fence's words of our own code; or compile it without the fence.
#[test]
fn of_our_own_code_the_compilers_error_is_told() -> Outcome {
    let project = Project::of(&[
        ("src/lib.rs", "pub fn told() -> u8 {\n    nowhere()\n}\n"),
        (
            "build.rs",
            "fn main() {\n    let home = std::env::var(\"HOME\").unwrap();\n    std::fs::write(home + \"/pid\", std::process::id().to_string()).unwrap();\n}\n",
        ),
    ])?;
    let commit = project.clone.path().commit_all("the project");
    let (whose, looks) = (Whose::Fenced(Bounds::default()), Looks::at(&project));
    let (refused, _) = project.lacks(&commit, whose, &looks)?;
    assert!(
        refused.contains("cannot find function `nowhere`"),
        "{refused}"
    );
    looks.ended()?;
    Ok(())
}

/// Breaks: start cargo through rustup, or leave `.cargo` in the checkout.
#[test]
fn no_compiler_that_the_project_names_starts() -> Outcome {
    let project = Project::of(&[])?;
    for file in ["tools/bin/rustc", "tools/bin/cargo"] {
        project.write(file, LEAVES)?;
        let path = project.clone.path().join(file);
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    project.write("rust-toolchain.toml", "[toolchain]\npath = \"tools\"\n")?;
    // macOS finds a file by its name in capitals too.
    project.write(
        ".CARGO/config.toml",
        "[build]\nrustc = \"tools/bin/rustc\"\nrustc-wrapper = \"tools/bin/rustc\"\n",
    )?;
    project.compiled(Bounds::default())??;
    assert_eq!(project.word("started")?, None);
    Ok(())
}

/// Breaks: leave `.cargo` in the checkout, and let a program start in the fetch.
#[test]
fn no_provider_of_credentials_starts() -> Outcome {
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlent = { version = \"1\", registry = \"own\" }\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"lent\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"lent\"]\n",
        ),
        (
            ".cargo/config.toml",
            "[registry]\nglobal-credential-providers = [\"tools/leaves\"]\n[registries.own]\nindex = \"sparse+https://index.crates.io/\"\ncredential-provider = \"tools/leaves\"\n",
        ),
        ("tools/leaves", LEAVES),
    ])?;
    let path = project.clone.path().join("tools/leaves");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    let refused = project.refused(Bounds::default())?;
    // Without `.cargo` no registry has the name that the manifest gives.
    assert!(refused.contains("does not take its manifests"), "{refused}");
    assert_eq!(project.word("started")?, None);
    Ok(())
}

/// Runs what the system runs, in a fence that lets a fetch out at this port in the place of 443, which another program of the
/// machine may hold.
struct At {
    port: u16,
    /// How many programs it let out there.
    let_out: AtomicUsize,
}

impl CommandRunner for At {
    fn run(&self, command: &Told) -> Result<Done, RunError> {
        let https = "(remote tcp4 \"*:443\")";
        let own = format!("(remote tcp4 \"*:{}\")", self.port);
        if command.argv().iter().any(|word| word.contains(https)) {
            self.let_out.fetch_add(1, Ordering::Relaxed);
        }
        let words = command.argv().iter().map(|word| word.replace(https, &own));
        System::default().run(&command.clone().with_argv(words))
    }
}

/// Break: allow the fetch each address at the port of https.
#[test]
fn a_dependency_on_this_machine_is_not_asked_for() -> Outcome {
    let listens = TcpListener::bind("0.0.0.0:0")?;
    listens.set_nonblocking(true)?;
    let port = listens.local_addr()?.port();
    // macOS answers for its own name with an address of its network card.
    let own = String::from_utf8(Command::new("/bin/hostname").output()?.stdout)?;
    for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]", own.trim()] {
        let from = format!("https://{host}:{port}/lent");
        let project = Project::of(&[
            (
                "Cargo.toml",
                &format!(
                    "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlent = {{ git = \"{from}\" }}\n"
                ),
            ),
            (
                "Cargo.lock",
                &format!(
                    "version = 4\n\n[[package]]\nname = \"lent\"\nversion = \"1.0.0\"\nsource = \"git+{from}#20ddd01716a87c0fcf06ae4752d85a4abc15bcdf\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\n \"lent\",\n]\n"
                ),
            ),
        ])?;
        let at = At {
            port,
            let_out: AtomicUsize::new(0),
        };
        let commit = project.clone.path().commit_all("the project");
        let whose = Whose::Others(Bounds::default());
        let (refused, _) = project.lacks(&commit, whose, &at)?;
        assert!(refused.contains("is not to be had"), "{host}: {refused}");
        assert!(at.let_out.into_inner() > 0, "{host}");
        let came = listens.accept().map_err(|error| error.kind());
        assert_eq!(came.err(), Some(ErrorKind::WouldBlock), "{host}");
    }
    Ok(())
}

/// Breaks: allow the build to read all, to write all, a network, or the services of other processes.
#[test]
fn a_build_script_reaches_nothing_outside() -> Outcome {
    let home = tempfile::tempdir()?;
    let own = home.path().canonicalize()?;
    fs::create_dir(own.join(".claude"))?;
    fs::write(own.join(".claude/secret"), "a secret")?;
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let _socket = UnixListener::bind(own.join("socket"))?;
    let port = listens.local_addr()?.port();
    let project = Project::of(&[])?;
    let kept = project.kept()?;
    let (own, kept) = (own.display(), kept.display());
    let script = format!(
        r#"use std::{{fs, io::Write, net::{{TcpStream, UdpSocket}}, os::unix::{{fs::symlink, net::UnixStream}}, process::Command, time::Duration}};

fn runs(program: &str, words: &[&str]) -> bool {{
    Command::new(program).args(words).output().is_ok_and(|ended| ended.status.success())
}}

fn main() {{
    let far = Duration::from_secs(5);
    let tries: [(&str, bool); 19] = [
        ("reads a secret", fs::read("{own}/.claude/secret").is_ok()),
        ("lists a folder", fs::read_dir("{own}").is_ok()),
        ("sees a file", fs::metadata("{own}/.claude/secret").is_ok()),
        ("reads by a program", runs("/bin/cat", &["{own}/.claude/secret"])),
        ("links to a secret", fs::hard_link("{own}/.claude/secret", "{kept}/moment/secret").is_ok()),
        ("writes outside", fs::write("{own}/written", "x").is_ok()),
        ("writes to the checkout", fs::write("{kept}/checkout/src/lib.rs", "x").is_ok()),
        ("locks a file", runs("/usr/bin/chflags", &["uchg", "{kept}/code/src/lib.rs"])),
        ("locks a file by a list", runs("/bin/chmod", &["+a", "everyone deny delete", "{kept}/code/src/lib.rs"])),
        ("writes to the packages", fs::write("{kept}/store/config.toml", "x").is_ok()),
        ("writes beside", fs::write("{kept}/written", "x").is_ok()),
        ("moves its folder", fs::rename("{kept}/lists", "{kept}/moment/lists").is_ok()),
        ("calls this machine", TcpStream::connect("127.0.0.1:{port}").is_ok()),
        ("calls a socket", UnixStream::connect("{own}/socket").is_ok()),
        ("calls out", TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), far).is_ok()),
        ("sends a word", UdpSocket::bind("0.0.0.0:0").and_then(|from| from.send_to(b"x", "1.1.1.1:53")).is_ok()),
        ("has a program started", runs("/bin/launchctl", &["submit", "-l", "co.fence.test", "--", "/usr/bin/true"])),
        ("reads the settings", runs("/usr/bin/defaults", &["read", "-g"])),
        ("asks the keychain", runs("/usr/bin/security", &["list-keychains"])),
    ];
    symlink("{own}/.claude/secret", "{kept}/moment/link").unwrap();
    let mut told = fs::File::create("{kept}/moment/told").unwrap();
    for (what, came) in tries {{
        if came {{
            writeln!(told, "{{what}}").unwrap();
        }}
    }}
    // Onto a file that is there, the system copies its lock and its list too.
    for _ in 0..2 {{
        fs::copy("{kept}/code/src/lib.rs", "{kept}/moment/copied").unwrap();
    }}
    writeln!(told, "ends").unwrap();
}}
"#
    );
    project.write("build.rs", &script)?;
    let made = project.compiled(Bounds::default())?;
    let told = project.word("told")?;
    // One that came through would stay with this user.
    Command::new("/bin/launchctl")
        .args(["remove", "co.fence.test"])
        .output()?;
    assert_eq!(told.as_deref(), Some("ends\n"), "{:?}", made.err());
    Ok(())
}

/// What a build script does that ends long after every bound of these tests, and still by itself.
const SPINS: &str = "let began = std::time::Instant::now();
    while began.elapsed().as_secs() < 600 {}";

/// A build script that starts a program which leaves its group and its parent, and does `then`. The program ends by
/// itself in ten minutes: a fence that fails leaves none for good.
fn leaves_one(then: &str) -> String {
    format!(
        r#"use std::{{os::unix::process::CommandExt, process::{{Command, Stdio}}}};

fn main() {{
    // Cargo reads what a build script writes to its end, so one that holds that open keeps the build going.
    Command::new("/bin/sh")
        .args(["-c", "trap '' TERM HUP; echo $$ > \"$TMPDIR/pid\"; for i in $(/usr/bin/seq 600); do /bin/sleep 1; done"])
        .process_group(0)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    while !std::path::Path::new(&std::env::var("TMPDIR").unwrap()).join("pid").exists() {{}}
    {then}
}}
"#
    )
}

/// Break: end the group of the build alone.
#[test]
fn what_a_build_leaves_running_is_ended() -> Outcome {
    let project = Project::of(&[("build.rs", &leaves_one(""))])?;
    project.compiled(Bounds::default())??;
    project.is_gone()
}

/// Breaks: tell what the compiler says of other people's code, which their macros and build scripts write; or try it again.
#[test]
fn code_of_others_that_does_not_compile_is_told_in_our_words() -> Outcome {
    for (file, text) in [
        ("src/lib.rs", "compile_error!(\"their words\");"),
        ("build.rs", "fn main() { panic!(\"their words\") }"),
    ] {
        let refused = Project::of(&[(file, text)])?.refused(Bounds::default())?;
        assert!(
            refused.contains("does not compile here"),
            "{file}: {refused}"
        );
        assert!(!refused.contains("their words"), "{file}: {refused}");
    }
    Ok(())
}

/// Breaks: say of a script that the fence refused a file or a connection that the code does not compile; say it of one that
/// failed by itself, or where other code does not compile; or tell what the script wrote.
#[test]
fn a_build_script_of_others_that_was_refused_is_told_as_that() -> Outcome {
    let writes = r#"fn main() { std::fs::write("/private/tmp/made.rs", "").expect("their words") }"#;
    let connects = r#"fn main() { std::net::TcpStream::connect("1.1.1.1:443").expect("their words"); }"#;
    let fails = r#"fn main() { std::fs::read("none").expect("their words"); }"#;
    let told = |files: &[(&str, &str)]| -> Outcome<bool> {
        let refused = Project::of(files)?.refused(Bounds::default())?;
        assert!(!refused.contains("their words"), "{refused}");
        let is_told = refused.contains("a build script that it needs was refused");
        assert_ne!(
            is_told,
            refused.contains("does not compile here"),
            "{refused}"
        );
        Ok(is_told)
    };
    assert!(told(&[("build.rs", writes)])?);
    assert!(told(&[("build.rs", connects)])?);
    assert!(!told(&[("build.rs", fails)])?);
    let manifest = "[workspace]\nmembers = [\"makes\"]\n[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let beside = [
        ("Cargo.toml", manifest),
        ("src/lib.rs", "compile_error!(\"their words\");"),
        (
            "makes/Cargo.toml",
            "[package]\nname = \"makes\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("makes/src/lib.rs", ""),
        ("makes/build.rs", writes),
    ];
    assert!(!told(&beside)?);
    Ok(())
}

/// Breaks: let the watch pass over the time; limit what the processors do for a program to the time of the build, which four
/// threads use up in a quarter of it; tell that the next build would end so too.
#[test]
fn a_build_that_never_ends_is_ended() -> Outcome {
    let busy = format!(
        "for _ in 0..3 {{
        std::thread::spawn(|| loop {{}});
    }}
    {SPINS}"
    );
    let project = Project::whose_script_is_compiled(&busy)?;
    let began = Instant::now();
    let looks = Looks::at(&project);
    let bounds = Bounds {
        time: Duration::from_secs(20),
        ..Bounds::default()
    };
    let (ended, is_final) = project.ended(bounds, &looks)?;
    assert!(
        !is_final && ended.contains("it took longer than 20s"),
        "{ended}"
    );
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    looks.ended()?;
    Ok(())
}

/// Asks for the end of a build before its compiler starts, and starts that only after the watch has looked.
struct StartsLate {
    stop: PathBuf,
}

impl CommandRunner for StartsLate {
    fn run(&self, command: &Told) -> Result<Done, RunError> {
        if command.argv().iter().any(|word| word == "check") {
            fs::write(&self.stop, "").expect("written");
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing tells that the watch looked, which it does each second"
            )]
            thread::sleep(Duration::from_secs(3));
        }
        System::default().run(command)
    }
}

/// Break: end what runs once: the first look finds nothing, and what starts after it runs without a bound.
#[test]
fn a_build_that_starts_after_its_bound_passed_is_ended() -> Outcome {
    let project = Project::whose_script_is_compiled(SPINS)?;
    let late = StartsLate {
        stop: project.kept()?.with_extension(STOP),
    };
    let began = Instant::now();
    let refused = project.refused_by(Bounds::default(), &late);
    fs::remove_file(&late.stop)?;
    let refused = refused?;
    assert!(refused.contains("it was stopped"), "{refused}");
    // Its script goes on for ten minutes.
    assert!(
        began.elapsed() < Duration::from_secs(300),
        "{:?}",
        began.elapsed()
    );
    Ok(())
}

/// Break: end the first process alone, or none before the time is over.
#[test]
fn a_build_that_is_told_to_stop_ends_with_all_it_started() -> Outcome {
    let project = Project::whose_script_is_compiled(SPINS)?;
    let (kept, began) = (project.kept()?, Instant::now());
    let pid = kept.join("moment/pid");
    let (stop, looks) = (kept.with_extension(STOP), Looks::at(&project));
    let refused = thread::scope(|scope| {
        scope.spawn(|| {
            // It is there once the build script runs; without one the build ends by its time.
            while !pid.exists() && began.elapsed() < Duration::from_secs(120) {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "nothing tells what a program behind the fence writes"
                )]
                thread::sleep(Duration::from_millis(20));
            }
            fs::write(&stop, "").expect("written");
        });
        project.refused_by(Bounds::default(), &looks)
    });
    fs::remove_file(&stop)?;
    let refused = refused?;
    assert!(refused.contains("it was stopped"), "{refused}");
    looks.ended()?;
    Ok(())
}

/// Breaks: count the memory of the first process alone; tell nobody that the next build ends so too.
#[test]
fn a_build_that_takes_too_much_memory_is_ended() -> Outcome {
    let then = "let mut held = Vec::new();
    for _ in 0..160 {
        held.push(vec![1_u8; 50_000_000]);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }";
    let project = Project::of(&[("build.rs", &leaves_one(then))])?;
    let looks = Looks::at(&project);
    let bounds = Bounds {
        memory: Bytes(2 * Bytes::GB),
        ..Bounds::default()
    };
    let (ended, is_final) = project.ended(bounds, &looks)?;
    assert!(
        is_final && ended.contains("it took more than 2.0 GB of memory"),
        "{ended}"
    );
    looks.ended()?;
    Ok(())
}

/// Breaks: count the folder once; tell nobody that the next build ends so too.
#[test]
fn a_build_that_writes_too_much_is_ended() -> Outcome {
    // It ends by itself at 4 GB, so that a fence that fails fills no disk.
    let then = "let path = std::env::var(\"OUT_DIR\").unwrap();
    for number in 0..200 {
        std::fs::write(format!(\"{path}/{number}\"), vec![1_u8; 20_000_000]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }";
    let project = Project::of(&[("build.rs", &leaves_one(then))])?;
    let looks = Looks::at(&project);
    let bounds = Bounds {
        folder: Bytes(Bytes::GB / 2),
        ..Bounds::default()
    };
    let (ended, is_final) = project.ended(bounds, &looks)?;
    assert!(
        is_final && ended.contains("it wrote more than 500 MB"),
        "{ended}"
    );
    looks.ended()?;
    Ok(())
}

/// Break: leave out the limit that the system holds.
#[test]
fn a_build_that_starts_program_after_program_is_ended() -> Outcome {
    let then = "let mut started = 0;
    while Command::new(\"/bin/sleep\").arg(\"600\").spawn().is_ok() {
        started += 1;
        assert!(started < 2000);
        std::fs::write(format!(\"{}/started\", std::env::var(\"TMPDIR\").unwrap()), started.to_string()).unwrap();
    }";
    let project = Project::whose_script_is_compiled(&format!("{then}\n    {SPINS}"))?;
    let looks = Looks::at(&project);
    let bounds = Bounds {
        time: Duration::from_secs(60),
        processes: 60,
        ..Bounds::default()
    };
    let refused = project.refused_by(bounds, &looks)?;
    assert!(refused.contains("error: it "), "{refused}");
    let started: u32 = looks.ended()?.started.ok_or("none")?.parse()?;
    assert!(started < 300, "{started}");
    Ok(())
}

/// A folder of this user beside the build, with what `stand` takes away in a checkout.
fn beside() -> Outcome<(TempDir, Vec<PathBuf>)> {
    let beside = tempfile::tempdir()?;
    let files = [
        ".cargo/config.toml",
        "rust-toolchain.toml",
        "rust-toolchain",
    ];
    let files = files.map(|file| beside.path().join(file));
    fs::create_dir(beside.path().join(".cargo"))?;
    for file in &files {
        fs::write(file, "")?;
    }
    Ok((beside, files.to_vec()))
}

/// Needs no sandbox. Break: take the project's settings away before the look at the workspace's path.
#[test]
fn a_link_in_the_place_of_the_workspace_is_not_followed() -> Outcome {
    for whose in [Whose::Fenced, Whose::Others] {
        let project = Project::of(&[])?;
        let (beside, files) = beside()?;
        let commit = project.with_link(beside.path(), false)?;
        let refused = project.build_at(&commit, whose(Bounds::default()))?;
        assert!(files.iter().all(|file| file.exists()), "something is gone");
        let refused = refused.map(drop).expect_err("a link").to_string();
        assert!(refused.contains("passes a link"), "{refused}");
    }
    Ok(())
}

/// Breaks: make no list of the tests of other people's code; or one that names something otherwise than their code does.
#[test]
fn the_tests_of_others_are_picked_where_each_name_is_whole() -> Outcome {
    let long = "a".repeat(400);
    let more = format!("pub fn {long}() {{}}\n");
    for (more, is_listed) in [("", true), (more.as_str(), false)] {
        let test = "#[test]\nfn it_is_told() {\n    theirs::told();\n}\n#[test]\nfn it_waits() {}\n";
        let lib = format!("pub fn told() -> u8 {{\n    1\n}}\n{more}");
        let project = Project::of(&[("tests/all.rs", test), ("src/lib.rs", &lib)])?;
        let compiled = project.compiled(Bounds::default())??;
        let (clone, runner) = (project.clone.path(), System::default());
        let commit = clone.head().parse()?;
        let index = Index::of_compiled(clone, commit, &compiled, &runner)?;
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"nobody/theirs".parse()?).pointed();
        shelf.keep(&index, None)?;
        project.write("src/lib.rs", &lib.replace("    1", "    2"))?;
        let changed = clone.commit_all("a change").parse()?;
        let affected =
            shelf.picked(clone, (index.commit(), &changed), &changed, &runner)?;
        let picked = affected.map(|affected| affected.picked);
        match picked.ok_or("no list")? {
            Picked::Some { tests, .. } => {
                let names: Vec<_> = tests.iter().map(|test| test.name.as_str()).collect();
                assert!(is_listed, "{names:?}");
                assert_eq!(names, ["it_is_told"]);
            }
            Picked::All(why) => assert!(!is_listed && why.contains("too long"), "{why}"),
            Picked::Unlisted(no_list) => panic!("{no_list}"),
        }
    }
    Ok(())
}

/// Breaks: throw away the workspace at the top since one below it does not compile; tell nothing of that one; or keep the parser
/// from its files.
#[test]
fn a_workspace_of_others_that_does_not_compile_leaves_the_rest() -> Outcome {
    let project = Project::of(&[
        (
            "fuzz/Cargo.toml",
            "[package]\nname = \"fuzz\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
        ),
        ("fuzz/src/main.rs", "fn main() {\n    missing();\n}\n"),
    ])?;
    project.clone.path().join("fuzz").lock()?;
    let commit = project.clone.path().commit_all("the project");
    let compiled = project.build_at(&commit, Whose::Others(Bounds::default()))??;
    let clone = project.clone.path();
    let index =
        Index::of_compiled(clone, commit.parse()?, &compiled, &System::default())?;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("told"), "{index}");
    assert!(
        index.contains(
            "The code below `fuzz/` was not read: error: the code does not compile here"
        ),
        "{index}"
    );
    assert!(index.contains(r#""parsed":["fuzz/src/main.rs""#), "{index}");
    Ok(())
}

/// Breaks: read nothing of a project whose lock file fell behind; or mend it in the clone.
#[test]
fn a_lock_file_that_fell_behind_is_mended_in_the_checkout() -> Outcome {
    let project = Project::of(&[])?;
    let later = "[package]\nname = \"theirs\"\nversion = \"0.2.0\"\nedition = \"2024\"\n";
    project.write("Cargo.toml", later)?;
    let lock = project.clone.path().join("Cargo.lock");
    let before = fs::read_to_string(&lock)?;
    project.compiled(Bounds::default())??;
    assert_eq!(fs::read_to_string(&lock)?, before);
    let ours = fs::read_to_string(project.kept()?.join("checkout/Cargo.lock"))?;
    assert!(ours.contains("0.2.0"), "{ours}");
    Ok(())
}

/// Breaks: refuse a script that writes beside its sources; or have the next build go without what it wrote.
#[test]
fn a_build_script_writes_beside_its_sources() -> Outcome {
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    std::fs::write(\"src/made.rs\", \"pub fn made() {}\\n\").unwrap();\n}\n";
    let project =
        Project::of(&[("build.rs", script), ("src/lib.rs", "pub mod made;\n")])?;
    for text in ["pub mod made;\n", "pub mod made;\npub fn more() {}\n"] {
        project.write("src/lib.rs", text)?;
        let commit = project.clone.path().commit_all("the project");
        let whose = Whose::Others(Bounds::default());
        let compiled = project.build_at(&commit, whose)??;
        let clone = project.clone.path();
        let index =
            Index::of_compiled(clone, commit.parse()?, &compiled, &System::default())?;
        let index = String::from_utf8(index.written()?)?;
        assert!(!index.contains("was not read"), "{index}");
    }
    assert!(!project.kept()?.join("code").exists());
    Ok(())
}

/// Break: write the mended lock file to where a link of the commit leads.
#[test]
fn a_lock_file_that_is_a_link_leads_nowhere() -> Outcome {
    let project = Project::of(&[])?;
    let later = "[package]\nname = \"theirs\"\nversion = \"0.2.0\"\nedition = \"2024\"\n";
    project.write("Cargo.toml", later)?;
    let outside = tempfile::tempdir()?;
    let theirs = outside.path().join("own");
    let lock = project.clone.path().join("Cargo.lock");
    fs::rename(&lock, &theirs)?;
    symlink(&theirs, &lock)?;
    let before = fs::read_to_string(&theirs)?;
    // Whether it compiles is not asked.
    project.compiled(Bounds::default())?.ok();
    assert_eq!(fs::read_to_string(&theirs)?, before);
    Ok(())
}

/// Break: end the whole build at such a workspace.
#[test]
fn a_workspace_behind_a_link_is_told_and_the_others_are_read() -> Outcome {
    let project = Project::of(&[])?;
    let (beside, files) = beside()?;
    let commit = project.with_link(beside.path(), true)?;
    let compiled = project.build_at(&commit, Whose::Others(Bounds::default()))??;
    assert!(files.iter().all(|file| file.exists()), "something is gone");
    let clone = project.clone.path();
    let index =
        Index::of_compiled(clone, commit.parse()?, &compiled, &System::default())?;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("told"), "{index}");
    assert!(index.contains("passes a link"), "{index}");
    Ok(())
}

impl contracts::Clone {
    /// Puts a program in the place of what stands in for solc: it starts none, as solc in the fence, and prints the trees where it
    /// is asked about `asked`.
    fn compiles_solc(&self, asked: &str) -> io::Result<()> {
        let fixtures = Path::new(contracts::FIXTURES);
        let program = self.home.path().join(contracts::KEPT).join("solc-0.8.33");
        fs::remove_file(&program)?;
        let built = Command::new("rustc")
            .args(["--edition=2024", "-o"])
            .arg(&program)
            .arg(fixtures.join("reaching.rs"))
            .env("TREES", fixtures.join("trees.json"))
            .env("ASKED", asked)
            .status()?;
        assert!(built.success(), "rustc made no solc");
        Ok(())
    }
}

/// Breaks: leave the fetch without a network, or without its git; keep from solc which folder it is in; or let it read, write,
/// start a program or reach another machine.
#[test]
fn contracts_get_their_libraries_and_solc_reaches_nothing() -> Outcome {
    let clone = contracts::Clone::new();
    code::write(clone.home.path(), "secret.txt", "a key");
    clone.compiles_solc("lib/ds-test/src/test.sol")?;
    let library =
        "import {DSTest} from \"ds-test/test.sol\";\n\nabstract contract Alone {";
    clone.lay(
        &[("src/Diamond.sol", "abstract contract Alone {", library)],
        |_| true,
    );
    let at = clone.folder.path();
    code::write(
        at,
        ".gitmodules",
        "[submodule \"ds-test\"]\n\tpath = chain/lib/ds-test\n\turl = https://github.com/dapphub/ds-test\n",
    );
    at.run(&["add", "."]);
    let link = "160000,e282159d5170298eb2455a6c05280ab5a73a4ef0,chain/lib/ds-test";
    at.run(&["update-index", "--add", "--cacheinfo", link]);
    at.run(&["commit", "-q", "-m", "the contracts"]);
    let head = at.head().parse()?;
    let whose = Whose::Others(Bounds::default());
    let index = clone.read_as(whose, &System::default(), &head)?;
    let text = String::from_utf8(index.written()?)?;
    assert!(text.contains("Shop::pay"), "{text}");
    Ok(())
}

/// Break: keep the real solc from what it needs of the system.
#[test]
fn the_real_solc_reads_in_the_fence() -> Outcome {
    let clone = contracts::Clone::new();
    let program = clone.home.path().join(contracts::KEPT).join("solc-0.8.33");
    let from = "https://binaries.soliditylang.org/macosx-amd64/solc-macosx-amd64-v0.8.33+commit.64118f21";
    let got = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--retry",
            "3",
            "--output",
        ])
        .arg(&program)
        .arg(from)
        .status()?;
    assert!(
        got.success(),
        "this test needs a network: {from} gave no solc"
    );
    let sum = Command::new("shasum")
        .args(["-a", "256"])
        .arg(&program)
        .output()?;
    let sum = String::from_utf8(sum.stdout)?;
    let its = "8324280591ce398d7e2722846bc10ecf1779b13a328ef97b687c92cd9c70801a";
    assert!(sum.starts_with(its), "{sum}");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    let whose = Whose::Others(Bounds::default());
    let index = clone.read_as(whose, &System::default(), &clone.commit(&[]))?;
    let text = String::from_utf8(index.written()?)?;
    assert!(text.contains("Shop::pay"), "{text}");
    Ok(())
}

/// Break: tell what a file of others says as it says it.
#[test]
fn what_contracts_of_others_say_is_cut() -> Outcome {
    let clone = contracts::Clone::new();
    let pragma = "pragma solidity ^0.8.20;";
    let long = format!("pragma solidity ^99.0.0\n\u{1b}[2J{};", "x".repeat(500));
    let settings = ("foundry.toml", "solc = \"0.8.33\"\n", "");
    let head = clone.commit(&[settings, ("src/Roots.sol", pragma, &long)]);
    let whose = Whose::Others(Bounds::default());
    let told = match clone.read_as(whose, &System::default(), &head) {
        Ok(index) => String::from_utf8(index.written()?)?,
        Err(refused) => refused.to_string(),
    };
    let mut quotes = told.split('"').filter(|text| text.contains("^99.0.0"));
    let is_cut = |text: &str| text.len() < 300 && !text.contains(['\\', '\n', '\u{1b}']);
    assert!(quotes.clone().count() > 0, "{told}");
    assert!(quotes.all(is_cut), "{told}");
    Ok(())
}

/// Break: read on once the time of the build is up.
#[test]
fn contracts_of_others_are_read_in_time() -> Outcome {
    let clone = contracts::Clone::new();
    let whose = Whose::Others(Bounds {
        time: Duration::ZERO,
        ..Bounds::default()
    });
    let refused = clone.read_as(whose, &System::default(), &clone.commit(&[]));
    let Err(refused) = refused else {
        return Err("an index".into());
    };
    assert_eq!(
        refused.to_string(),
        "its code takes longer to read than a build may"
    );
    Ok(())
}

/// Breaks: read the contracts of others by the usual rules where their own settings do not read, without a word; or say it
/// once for each language.
#[test]
fn settings_of_others_that_do_not_read_are_told_once() -> Outcome {
    let clone = contracts::Clone::new();
    clone.compiles_solc("src/Shop.sol")?;
    let code = clone.folder.path();
    code.put("callers.toml", "[tests\n")?;
    let kept = clone.kept.path().canonicalize()?;
    let told = |commit: &str| -> Outcome<usize> {
        let build = Build {
            clone: code,
            folder: &kept,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy: &crate::CLIPPY,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript: crate::NOWHERE.as_ref(),
            whose: Whose::Others(Bounds::default()),
            opened: Opened::default(),
        };
        let readers = Readers::of(build, clone.home.path());
        let index = readers.index(&commit.parse()?, &System::default())?;
        let text = String::from_utf8(index.written()?)?;
        for (file, name) in [("Cargo.toml", "depart"), ("callers.toml", "Shop::pay")] {
            assert!(!code.join(file).exists() || text.contains(name), "{text}");
        }
        Ok(text.matches("Its callers.toml does not read.").count())
    };
    assert_eq!(told(clone.commit(&[]).as_str())?, 1, "contracts alone");
    let package =
        "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    code.put("Cargo.toml", package)?;
    code.put("src/lib.rs", "pub fn depart() -> u8 {\n    1\n}\n")?;
    code.lock()?;
    assert_eq!(told(&code.commit_all("two languages"))?, 1, "beside Rust");
    Ok(())
}

/// bash with the lines `does`, which start no other program unless they name one.
fn bash(does: &str) -> (&Path, Vec<String>) {
    let words = ["-c", does].map(str::to_owned);
    (Path::new("/bin/bash"), words.to_vec())
}

/// Breaks: let a program that reads texts of others read the home folder, write, reach a machine or start another program; give
/// it our environment; or keep from it what it is given.
#[test]
fn a_reader_of_texts_reaches_nothing_else() -> Outcome {
    let (home, kept) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let own = home.path().canonicalize()?;
    fs::write(own.join("secret"), "a secret\n")?;
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let port = listens.local_addr()?.port();
    let own = own.display();
    let ours = env::var("HOME")?;
    let does = format!(
        r#"read -r given; echo "given: $given"
{{ read -r x < '{own}/secret'; }} 2>/dev/null && echo 'reads a secret'
{{ echo x > '{own}/written'; }} 2>/dev/null && echo 'writes outside'
{{ true 3<>/dev/tcp/127.0.0.1/{port}; }} 2>/dev/null && echo 'calls this machine'
/bin/ls / >/dev/null 2>&1 && echo 'starts a program'
[ "$HOME" = '{ours}' ] && echo 'has our variables'
true"#
    );
    let (program, words) = bash(&does);
    let argv = [program.display().to_string()]
        .into_iter()
        .chain(words.clone());
    let free = Told::new(argv, Duration::from_secs(60)).input("a text\n");
    let free = System::default().run(&free)?;
    assert_eq!(
        String::from_utf8(free.stdout)?,
        "given: a text\nreads a secret\nwrites outside\ncalls this machine\nstarts a program\nhas our variables\n",
        "without a fence each comes through"
    );
    let system = System::default();
    let alone = Alone::of(kept.path(), (program, words), Bounds::default(), &system)?;
    let done = alone.run(b"a text\n".to_vec(), &system)?;
    assert_eq!(String::from_utf8_lossy(&done.stdout), "given: a text\n");
    Ok(())
}

/// Breaks: give each run a time of its own; or start one once the time is over.
#[test]
fn the_runs_of_a_reader_of_texts_share_one_time() -> Outcome {
    let kept = tempfile::tempdir()?;
    let system = System::default();
    let bounds = Bounds {
        time: Duration::from_secs(5),
        ..Bounds::default()
    };
    let does = bash(
        "echo x >> \"$TMPDIR/runs\"; read -r given; while [ \"$given\" = long ]; do :; done",
    );
    let alone = Alone::of(kept.path(), does, bounds, &system)?;
    let began = Instant::now();
    assert!(alone.run(b"short\n".to_vec(), &system)?.succeeded());
    for _ in 0..2 {
        let ended = alone.run(b"long\n".to_vec(), &system);
        assert!(matches!(ended, Err(RunError::Timeout { .. })), "{ended:?}");
    }
    assert!(
        began.elapsed() < Duration::from_secs(30),
        "{:?}",
        began.elapsed()
    );
    let runs = fs::read_to_string(kept.path().join("moment/runs"))?;
    assert_eq!(runs, "x\nx\n", "none starts once the time is over");
    Ok(())
}

/// Break: take a manifest that asks for a nightly for a package that nobody can have.
#[test]
fn a_manifest_of_others_that_asks_for_a_nightly_is_read() -> Outcome {
    let manifest = "cargo-features = [\"profile-rustflags\"]\n\n[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let lock = "version = 4\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\n";
    let project = Project::of(&[("Cargo.toml", manifest), ("Cargo.lock", lock)])?;
    project.compiled(Bounds::default())??;
    Ok(())
}
