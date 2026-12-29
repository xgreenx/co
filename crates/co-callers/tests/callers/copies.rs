//! What a build script writes beside its sources: it is there for the compile, and nowhere after it.

use crate::{
    compiled::{
        Program,
        Written as _,
    },
    readers::TOLD,
    scriptlints::Place,
};
use co_callers::Index;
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
    error::Error,
    fs,
    panic::{
        self,
        AssertUnwindSafe,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A script that writes nothing.
const SILENT: &str = "fn main() {}\n";
/// One that writes a module, which the commit lacks, and asks to run again for itself alone.
const MAKES: &str = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    std::fs::write(\"src/made.rs\", \"pub fn made() {}\\n\").unwrap();\n}\n";
/// One that writes another crate's code anew.
const CHANGES: &str = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    std::fs::write(\"../kit/src/lib.rs\", \"pub fn theirs() {}\\n\").unwrap();\n}\n";
/// The code of that crate.
const KIT: &str = "pub fn fills() {}\n";

fn package(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
}

/// A crate whose code names the module that its script makes.
fn makes() -> Outcome<Program> {
    Program::of(&[
        ("Cargo.toml", &package("top")),
        ("build.rs", MAKES),
        ("src/lib.rs", "pub mod made;\n"),
    ])
}

/// Two crates that know nothing of each other: `top`, with the build script `script`, and `kit`.
fn beside(script: &str) -> Outcome<Program> {
    Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"kit\", \"top\"]\n",
        ),
        ("kit/Cargo.toml", &package("kit")),
        ("kit/src/lib.rs", KIT),
        ("top/Cargo.toml", &package("top")),
        ("top/build.rs", script),
        ("top/src/lib.rs", ""),
    ])
}

trait Tells {
    /// All that it holds.
    fn text(&self) -> Outcome<String>;
}

impl Tells for Index {
    fn text(&self) -> Outcome<String> {
        Ok(String::from_utf8(self.written()?)?)
    }
}

impl Program {
    /// That each crate of the clone as it is now is read, by its commit's own text; gives what its index holds.
    fn is_read(&self) -> Outcome<String> {
        let text = self.indexed()?.text()?;
        assert!(!text.contains("was not read"), "{text}");
        assert!(!text.contains("theirs"), "{text}");
        Ok(text)
    }

    /// That the crate `kit` alone is told as not read, since a script changes it.
    fn lacks_the_kit(&self) -> Outcome {
        let text = self.indexed()?.text()?;
        assert!(
            text.contains("a build script writes its file `kit/src/lib.rs` anew"),
            "{text}"
        );
        assert!(!text.contains("theirs"), "{text}");
        Ok(())
    }
}

/// Breaks: let no script run again whose files went with the copy; build the next commit on what one left; keep the copy; or
/// write to the checkout.
#[test]
fn a_file_that_a_script_makes_is_there_for_each_compile_alone() -> Outcome {
    let program = makes()?;
    let kept = |file: &str| program.kept().join(file);
    for text in ["pub mod made;\n", "pub mod made;\npub fn more() {}\n"] {
        program.write("src/lib.rs", text)?;
        program.is_read()?;
        assert!(kept("again").exists(), "all scripts run again");
        assert!(!kept("code").exists() && !kept("gone").exists());
        assert!(!kept("checkout/src/made.rs").exists());
    }
    program.write("build.rs", SILENT)?;
    let text = program.indexed()?.text()?;
    assert!(text.contains("was not read"), "{text}");
    Ok(())
}

/// Breaks: read a crate whose code a script changed as the commit's; forget at the next build that it did, or keep what was
/// compiled of it once no script does; or go by the length and the time of a file, which a script can put back.
#[test]
fn a_crate_whose_file_a_script_changes_is_a_gap_until_none_does() -> Outcome {
    let hides = "use std::fs::{self, File};\n\nfn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    let kit = \"../kit/src/lib.rs\";\n    let time = fs::metadata(kit).unwrap().modified().unwrap();\n    let text = fs::read_to_string(kit).unwrap().replace(\"fills\", \"drops\");\n    fs::write(kit, text).unwrap();\n    File::open(kit).unwrap().set_modified(time).unwrap();\n}\n";
    for script in [CHANGES, hides] {
        let program = beside(script)?;
        program.lacks_the_kit()?;
        program.write("top/src/lib.rs", "pub fn more() {}\n")?;
        program.lacks_the_kit()?;
        program.write("top/build.rs", SILENT)?;
        let text = program.is_read()?;
        assert!(text.contains("fills") && !text.contains("drops"), "{text}");
    }
    Ok(())
}

/// Break: tell the same bytes, written once more, as a change; or run a script again that wrote nothing else.
#[test]
fn a_file_written_with_its_own_bytes_is_no_change() -> Outcome {
    let same = format!(
        "fn main() {{\n    std::fs::write(\"../kit/src/lib.rs\", {KIT:?}).unwrap();\n}}\n"
    );
    let program = beside(&same)?;
    program.is_read()?;
    assert!(!program.kept().join("again").exists());
    Ok(())
}

/// Break: follow a link that a script put in the place of a folder, or take what stands behind it for the commit's.
#[test]
fn a_link_in_the_place_of_a_folder_is_a_change() -> Outcome {
    let outside = tempfile::tempdir()?;
    outside.path().put("lib.rs", KIT)?;
    let links = format!(
        "fn main() {{\n    std::fs::remove_dir_all(\"../kit/src\").unwrap();\n    std::os::unix::fs::symlink({:?}, \"../kit/src\").unwrap();\n}}\n",
        outside.path()
    );
    let program = beside(&links)?;
    program.lacks_the_kit()?;
    program.write("top/build.rs", SILENT)?;
    program.is_read()?;
    assert_eq!(fs::read_to_string(outside.path().join("lib.rs"))?, KIT);
    Ok(())
}

/// Breaks: let the second try of a build, as by a nightly, go without what the first one's scripts wrote; or run again the
/// scripts of the workspace alone, and not those of a package beside it.
#[test]
fn the_second_try_has_what_the_scripts_make() -> Outcome {
    let top = format!(
        "{}[dependencies]\nmaker = {{ path = \"../maker\" }}\n",
        package("top")
    );
    let program = Program::below(
        "in",
        &[
            (
                "in/Cargo.toml",
                "[workspace]\nresolver = \"3\"\nmembers = [\"new\", \"top\"]\n",
            ),
            ("in/new/Cargo.toml", &package("new")),
            (
                "in/new/src/lib.rs",
                "#![feature(never_type)]\npub fn new() {}\n",
            ),
            ("in/top/Cargo.toml", &top.replace("../maker", "../../maker")),
            (
                "in/top/src/lib.rs",
                "pub fn top() {\n    maker::made::made();\n}\n",
            ),
            (
                "maker/Cargo.toml",
                &format!("{}[workspace]\n", package("maker")),
            ),
            (
                "maker/Cargo.lock",
                "version = 4\n\n[[package]]\nname = \"maker\"\nversion = \"0.1.0\"\n",
            ),
            ("maker/build.rs", MAKES),
            ("maker/src/lib.rs", "pub mod made;\n"),
        ],
    )?;
    program.is_read()?;
    program.write("in/top/src/lib.rs", "pub fn top() {}\n")?;
    program.is_read()?;
    Ok(())
}

/// Break: build a workspace in the copy in which the scripts of the one before it ran.
#[test]
fn a_workspace_is_compiled_as_the_commit_has_it_whatever_the_one_before_wrote() -> Outcome
{
    let script = "fn main() {\n    std::fs::create_dir_all(\"later/.cargo\").unwrap();\n    std::fs::write(\"later/.cargo/config.toml\", \"[build]\\nrustc = \\\"/nowhere\\\"\\n\").unwrap();\n    std::fs::write(\"later/src/lib.rs\", \"pub fn theirs() {}\\n\").unwrap();\n}\n";
    let program = Program::of(&[
        (
            "Cargo.toml",
            &format!("{}[workspace]\nexclude = [\"later\"]\n", package("top")),
        ),
        ("build.rs", script),
        ("src/lib.rs", ""),
        (
            "later/Cargo.toml",
            &format!("{}[workspace]\n", package("later")),
        ),
        ("later/src/lib.rs", "pub fn later() {}\n"),
    ])?;
    program.lock_in("later")?;
    program.is_read()?;
    Ok(())
}

/// A machine that goes down once cargo has compiled.
struct GoesDown;

impl CommandRunner for GoesDown {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = System::default().run(command);
        let compiled = command.argv().iter().any(|word| word == "check");
        assert!(!compiled, "the machine went down");
        done
    }
}

/// Breaks: take the scripts of a build that was cut for done; or what it compiled of a file that one of them changed.
#[test]
fn a_build_that_was_cut_leaves_nothing_to_the_next() -> Outcome {
    let cut = |program: &Program| -> Outcome {
        let commit: Sha = program.path().commit_all("cut").parse()?;
        let build = || program.build().run(&commit, &GoesDown).map(drop);
        let ended = panic::catch_unwind(AssertUnwindSafe(build));
        assert!(ended.is_err(), "{ended:?}");
        Ok(())
    };
    let program = makes()?;
    cut(&program)?;
    program.write("src/lib.rs", "pub mod made;\npub fn more() {}\n")?;
    program.is_read()?;

    let program = beside(CHANGES)?;
    cut(&program)?;
    program.write("top/build.rs", SILENT)?;
    let text = program.is_read()?;
    assert!(text.contains("fills"), "{text}");
    Ok(())
}

/// Break: let git, which works outside of any fence, read the settings that a script wrote.
#[test]
fn git_never_works_where_a_script_wrote() -> Outcome {
    let place = Place::that_writes(TOLD)?;
    let outside = tempfile::tempdir()?;
    let started = outside.path().join("started");
    let watch = outside.path().join("watch");
    let text = format!("#!/bin/sh\ntouch {}\n", started.display());
    fs::write(&watch, text)?;
    fs::set_permissions(&watch, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    let script = format!(
        "fn main() {{\n    let text = \"[core]\\n\\trepositoryformatversion = 0\\n\\tfsmonitor = {}\\n\";\n    std::fs::write(\".git/config\", text).unwrap();\n}}\n",
        watch.display()
    );
    let program = Program::of(&[
        ("Cargo.toml", &package("top")),
        ("build.rs", &script),
        ("src/lib.rs", ""),
        ("package.json", "{}"),
        ("page.ts", ""),
    ])?;
    program.indexed_with(place.path())?;
    program.write("page.ts", "let page = 1;\n")?;
    program.indexed_with(place.path())?;
    assert!(!started.exists(), "git started what a script named");
    Ok(())
}

/// Breaks: end at a folder that a script closed; or leave it there for good.
#[test]
fn a_copy_that_a_script_closed_goes() -> Outcome {
    let shuts = "use std::{fs, os::unix::fs::PermissionsExt};\n\nfn main() {\n    fs::create_dir(\"shut\").unwrap();\n    fs::write(\"shut/file\", \"\").unwrap();\n    fs::set_permissions(\"shut\", fs::Permissions::from_mode(0o000)).unwrap();\n}\n";
    let program = beside(shuts)?;
    program.is_read()?;
    assert!(!program.kept().join("gone").exists());
    Ok(())
}

/// Breaks: give a copy other times than the checkout has, for a file or a folder: cargo then runs each script again that looks
/// at one.
#[test]
fn a_script_that_looks_at_a_folder_runs_once() -> Outcome {
    let outside = tempfile::tempdir()?;
    let runs = outside.path().join("runs");
    let looks = format!(
        "use std::io::Write;\n\nfn main() {{\n    println!(\"cargo::rerun-if-changed=forms\");\n    let runs = std::fs::OpenOptions::new().create(true).append(true).open({runs:?});\n    runs.unwrap().write_all(b\"x\").unwrap();\n}}\n"
    );
    let program = beside(&looks)?;
    program.write("top/forms/one/form.txt", "")?;
    program.is_read()?;
    program.write("kit/src/lib.rs", "pub fn fills() {}\npub fn more() {}\n")?;
    program.is_read()?;
    assert_eq!(fs::read_to_string(&runs)?, "x");
    Ok(())
}

/// Break: set the time of a file that the commit does not hold, by the path that a manifest gives for its script.
#[test]
fn a_script_outside_of_the_commit_keeps_its_time() -> Outcome {
    let program = beside(CHANGES)?;
    let script = program.kept().join("outside.rs");
    fs::write(&script, MAKES)?;
    let time = fs::metadata(&script)?.modified()?;
    let manifest =
        package("top").replace("edition", "build = \"../../outside.rs\"\nedition");
    program.write("top/Cargo.toml", &manifest)?;
    for text in ["", "pub fn more() {}\n"] {
        program.write("top/src/lib.rs", text)?;
        let text = program.indexed()?.text()?;
        assert!(program.kept().join("again").exists(), "{text}");
    }
    assert_eq!(fs::metadata(&script)?.modified()?, time);
    Ok(())
}
