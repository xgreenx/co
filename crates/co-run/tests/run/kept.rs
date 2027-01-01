//! The daemon's copies of a toolchain's cargo: laid and checked, laid again once the original changes, refused for a
//! toolchain outside rustup's own; the toolchain that rustup names; the sessions' own CARGO_HOME.

use std::{
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::Home;
use co_fixtures::Program as _;
use co_run::{
    Kept,
    KeptError,
    KeptPrograms,
    ProgramFolders,
    SessionsCargo,
    Toolchain,
};
use tempfile::TempDir;

/// The toolchain every case installs.
const NIGHTLY: &str = "nightly-2026-08-10-aarch64-apple-darwin";

/// A home with rustup's toolchain [`NIGHTLY`], whose cargo is a script, and the daemon's folder.
struct Machine {
    home: TempDir,
}

impl Machine {
    fn new() -> Machine {
        let machine = Machine {
            home: tempfile::tempdir().expect("a home"),
        };
        machine.put(&machine.cargo(NIGHTLY), "#!/bin/sh\necho first\n");
        machine
    }

    /// The program `text` at `path`, in a folder made for it.
    fn put(&self, path: &Path, text: &str) {
        fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
        path.script(text).expect("a program");
    }

    /// The cargo of the toolchain `name`.
    fn cargo(&self, name: &str) -> PathBuf {
        self.home
            .path()
            .join(".rustup/toolchains")
            .join(name)
            .join("bin/cargo")
    }

    fn kept(&self) -> KeptPrograms {
        self.kept_by(ProgramFolders::default())
    }

    fn kept_by(&self, folders: ProgramFolders) -> KeptPrograms {
        let state = self.home.path().join("state");
        KeptPrograms::of(&Home::at(self.home.path()), &state, folders)
    }
}

fn nightly() -> Kept {
    Kept::Cargo(NIGHTLY.parse().expect("a toolchain"))
}

/// A copy is laid with the original's bytes and is ready until the original is replaced, as a rustup update replaces
/// it; then it is laid again from the new one. Breaks: start a copy whose original changed, or lay it from another file.
#[test]
fn a_copy_is_ready_until_its_original_is_replaced() {
    let machine = Machine::new();
    let kept = machine.kept();
    assert_eq!(kept.ready(&nightly()).expect("a look"), None);
    let copy = kept.lay(&nightly()).expect("laid");
    assert_eq!(
        fs::read(&copy).expect("the copy"),
        fs::read(machine.cargo(NIGHTLY)).expect("the original")
    );
    assert_eq!(kept.ready(&nightly()).expect("a look"), Some(copy.clone()));
    machine.put(&machine.cargo(NIGHTLY), "#!/bin/sh\necho second\n");
    assert_eq!(kept.ready(&nightly()).expect("a look"), None);
    let again = kept.lay(&nightly()).expect("laid again");
    assert_eq!(again, copy);
    assert_eq!(
        fs::read_to_string(&again).expect("the copy"),
        "#!/bin/sh\necho second\n"
    );
}

/// A copy that is gone, or whose stamp does not read, is laid again. Breaks: take the stamp alone for the copy, or refuse
/// over a stamp that nobody can read.
#[test]
fn a_copy_that_is_gone_or_has_no_readable_stamp_is_laid_again() {
    let machine = Machine::new();
    let kept = machine.kept();
    let copy = kept.lay(&nightly()).expect("laid");
    fs::remove_file(&copy).expect("removed");
    assert_eq!(kept.ready(&nightly()).expect("a look"), None);
    assert_eq!(kept.lay(&nightly()).expect("laid again"), copy);
    let stamp = copy.with_file_name("stamp.json");
    fs::write(&stamp, "").expect("a stamp cut short");
    assert_eq!(kept.ready(&nightly()).expect("a look"), None);
    kept.lay(&nightly()).expect("laid again");
    assert_eq!(kept.ready(&nightly()).expect("a look"), Some(copy));
}

/// A toolchain that is a link, as `rustup toolchain link` makes one, or that is not installed, has no copy; a name with
/// a `/` or `..` is no toolchain. Breaks: lay a copy of a cargo outside rustup's toolchains.
#[test]
fn a_toolchain_outside_rustup_s_own_has_no_copy() {
    let machine = Machine::new();
    let elsewhere = machine.home.path().join("elsewhere");
    machine.put(&elsewhere.join("bin/cargo"), "#!/bin/sh\n");
    symlink(
        &elsewhere,
        machine.home.path().join(".rustup/toolchains/linked"),
    )
    .expect("a link");
    let kept = machine.kept();
    let linked = kept.lay(&Kept::Cargo("linked".parse().expect("a name")));
    assert!(matches!(linked, Err(KeptError::Outside(..))), "{linked:?}");
    let missing = kept.lay(&Kept::Cargo("stable-x".parse().expect("a name")));
    assert!(
        matches!(missing, Err(KeptError::Missing(..))),
        "{missing:?}"
    );
    for name in ["../elsewhere", "a/b", "..", "."] {
        assert!(name.parse::<Toolchain>().is_err(), "{name}");
    }
    assert!(!machine.home.path().join("state/kept/cargo/linked").exists());
}

/// Break: look for forge in Foundry's usual folder, whatever the settings name.
#[test]
fn forge_is_copied_from_the_folder_that_holds_it() {
    let machine = Machine::new();
    let forge = machine.home.path().join(".tools/bin/forge");
    machine.put(&forge, "#!/bin/sh\necho one\n");
    let named = vec!["~/.none/bin".to_owned(), "~/.tools/bin".to_owned()];
    let folders = ProgramFolders::try_from(named).expect("folders");
    let copy = machine.kept_by(folders).lay(&Kept::Forge).expect("laid");
    assert_eq!(
        fs::read(copy).expect("the copy"),
        fs::read(forge).expect("forge")
    );
    let usual = machine.kept().lay(&Kept::Forge);
    assert!(matches!(usual, Err(KeptError::Missing(_))), "{usual:?}");
}

/// forge's copy is laid from Foundry's folder like cargo's and laid again once forge is replaced; a forge that is a link
/// has none. Breaks: lay forge from a link, or start a copy of an old forge.
#[test]
fn forge_has_a_copy_of_its_own() {
    let machine = Machine::new();
    let forge = machine.home.path().join(".foundry/bin/forge");
    machine.put(&forge, "#!/bin/sh\necho one\n");
    let kept = machine.kept();
    let copy = kept.lay(&Kept::Forge).expect("laid");
    assert_eq!(copy, machine.home.path().join("state/kept/forge/forge"));
    assert_eq!(
        fs::read(&copy).expect("the copy"),
        fs::read(&forge).expect("forge")
    );
    machine.put(&forge, "#!/bin/sh\necho two\n");
    assert_eq!(kept.ready(&Kept::Forge).expect("a look"), None);
    fs::remove_file(&forge).expect("removed");
    symlink(machine.cargo(NIGHTLY), &forge).expect("a link");
    let linked = kept.lay(&Kept::Forge);
    assert!(matches!(linked, Err(KeptError::Outside(..))), "{linked:?}");
}

/// The forge of each release has a copy of its own, laid from that release's folder; one that is not installed has none, and
/// an ask by a text that is no release does not read. Breaks: lay the forge in the folder of programs for a release, lay two
/// releases into one place, or take a path for a release.
#[test]
fn the_forge_of_each_release_has_a_copy_of_its_own() {
    let machine = Machine::new();
    let versions = machine.home.path().join(".foundry/versions");
    machine.put(&machine.home.path().join(".foundry/bin/forge"), "usual");
    let asked = |release: &str| {
        serde_json::from_str::<Kept>(&format!("{{\"forge_of\":\"{release}\"}}"))
    };
    let kept = machine.kept();
    let releases = ["1.7.1", "1.8.5"];
    let copies = releases.map(|release| {
        machine.put(&versions.join(format!("v{release}/forge")), release);
        let forge = asked(release).expect("a release");
        let copy = kept.lay(&forge).expect("laid");
        assert_eq!(kept.ready(&forge).expect("a look"), Some(copy.clone()));
        copy
    });
    let held = copies.map(|copy| fs::read_to_string(copy).expect("the copy"));
    assert_eq!(held, releases);
    let missing = kept.lay(&asked("1.8.6").expect("a release"));
    assert!(
        matches!(missing, Err(KeptError::Missing(..))),
        "{missing:?}"
    );
    for text in ["../1.8.5", "1.8.5/..", "v1.8.5", "1.8", "1..5", "stable"] {
        assert!(asked(text).is_err(), "{text}");
    }
}

/// The toolchain is the one whose cargo `rustup which` names, once that lies in rustup's toolchains; a path of its own,
/// as `path =` of `rust-toolchain.toml` names, is refused; rustup is asked with its downloads off, so a folder's
/// toolchain file installs nothing. Breaks: take a toolchain from outside rustup's folder, or ask rustup with downloads on.
#[test]
fn the_toolchain_is_the_one_rustup_names_in_its_folder() {
    let machine = Machine::new();
    let kept = machine.kept();
    let rustup = machine.home.path().join("rustup");
    let names = |path: &Path| {
        let script = format!(
            "#!/bin/sh\n[ \"$RUSTUP_AUTO_INSTALL\" = 0 ] || exit 1\necho '{}'\n",
            path.display()
        );
        machine.put(&rustup, &script);
        kept.toolchain(&rustup, machine.home.path(), None)
    };
    let named = names(&machine.cargo(NIGHTLY)).expect("a toolchain");
    assert_eq!(Kept::Cargo(named), nightly());
    let elsewhere = machine.home.path().join("elsewhere/bin/cargo");
    machine.put(&elsewhere, "#!/bin/sh\n");
    let refused = names(&elsewhere);
    assert!(
        matches!(refused, Err(KeptError::Elsewhere(..))),
        "{refused:?}"
    );
}

/// Break: leave rustup to look below the `HOME` of whoever asks, which may hold no toolchain.
#[test]
fn rustup_looks_in_the_folder_that_its_answer_is_checked_against() {
    let machine = Machine::new();
    let rustup = machine.home.path().join("rustup");
    let script =
        format!("#!/bin/sh\necho \"$RUSTUP_HOME/toolchains/{NIGHTLY}/bin/cargo\"\n");
    machine.put(&rustup, &script);
    let named = machine.kept().toolchain(&rustup, machine.home.path(), None);
    assert_eq!(Kept::Cargo(named.expect("a toolchain")), nightly());
}

/// The sessions' CARGO_HOME begins as a clone of the shared index and downloads, made once. Breaks: give sessions the
/// shared one, or clone it at each start.
#[test]
fn the_sessions_cargo_home_is_cloned_once_from_the_shared_one() {
    let machine = Machine::new();
    let shared = machine.home.path().join(".cargo");
    fs::create_dir_all(shared.join("registry/index/crates")).expect("an index");
    fs::write(shared.join("registry/index/crates/serde"), "1.0").expect("an entry");
    fs::create_dir_all(shared.join("registry/cache")).expect("a cache");
    let sessions = SessionsCargo {
        shared: shared.clone(),
        own: machine.home.path().join("members/cargo"),
    };
    let own = sessions.laid().expect("laid").to_owned();
    assert_eq!(
        fs::read_to_string(own.join("registry/index/crates/serde")).expect("the clone"),
        "1.0"
    );
    fs::write(shared.join("registry/index/crates/serde"), "2.0").expect("a change");
    assert_eq!(sessions.laid().expect("laid"), own);
    assert_eq!(
        fs::read_to_string(own.join("registry/index/crates/serde")).expect("the clone"),
        "1.0"
    );
}

/// A copy is made of the file itself, never of what a link leads to, wherever on the way to it the link stands. Break:
/// open the original by its path.
#[test]
fn a_program_that_is_a_link_has_no_copy() {
    let machine = Machine::new();
    let other = machine.home.path().join("other/bin/cargo");
    machine.put(&other, "not a program");
    let kept = machine.kept();
    let file = machine.cargo("file");
    fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
    symlink(&other, &file).expect("a link");
    let bin = machine.home.path().join(".rustup/toolchains/folder");
    fs::create_dir_all(&bin).expect("a folder");
    symlink(other.parent().expect("a folder"), bin.join("bin")).expect("a link");
    let forge = machine.home.path().join(".foundry/bin/forge");
    fs::create_dir_all(forge.parent().expect("a folder")).expect("its folder");
    symlink(&other, &forge).expect("a link");
    for program in [
        Kept::Cargo("file".parse().expect("a name")),
        Kept::Cargo("folder".parse().expect("a name")),
        Kept::Forge,
    ] {
        let laid = kept.lay(&program);
        assert!(matches!(laid, Err(KeptError::Outside(..))), "{laid:?}");
    }
    assert!(!machine.home.path().join("state/kept").exists());
}
