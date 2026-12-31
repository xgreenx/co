//! The toolchain that a run's files name, and what rustup's folder lacks of it.

use std::{
    fs,
    path::Path,
};

use co_core::Home;
use co_run::{
    Files,
    What,
};

use crate::Machine;

/// What follows the channel in the name of a toolchain's folder.
const MAC: &str = "aarch64-apple-darwin";

impl Machine {
    /// A toolchain `name` whose list holds `parts`, or none, as one that somebody linked in.
    fn toolchain(&self, name: &str, parts: Option<&[&str]>) {
        let list = self.path("toolchains").join(name).join("lib/rustlib");
        fs::create_dir_all(&list).expect("a toolchain");
        if let Some(parts) = parts {
            let held: String = parts.iter().map(|part| format!("{part}\n")).collect();
            fs::write(list.join("components"), held).expect("its list");
        }
    }

    /// A run in `folder` of the clone, over the files as they are.
    fn over(&self, folder: &str) -> What {
        let files = Files::of(&self.clone(), &Home::at("/nowhere")).expect("the files");
        What {
            folder: folder.into(),
            tree: Some(files.tree),
            ..self.what(&["cargo", "test"])
        }
    }

    /// What is said of the toolchain that the files name for `folder`; none where nothing is missing or named.
    fn lacks(&self, folder: &str) -> Option<String> {
        let pinned = self.over(folder).pinned().expect("git reads")?;
        let lacking = pinned.lacking(&self.path("toolchains"));
        lacking
            .expect("the folder reads")
            .map(|lacking| lacking.to_string())
    }

    fn names(&self, file: &str, text: &str) {
        let file = self.clone().join(file);
        fs::create_dir_all(file.parent().unwrap_or(Path::new(""))).expect("its folder");
        fs::write(file, text).expect("a toolchain file");
    }
}

/// Breaks: take a toolchain of another date for `nightly`; compare a component by its name in the list alone; pass a target or
/// a component over; or ask for what is there.
#[test]
fn what_a_toolchain_lacks_is_named_with_the_command_that_installs_it() {
    let machine = Machine::new();
    let file = |channel: &str| {
        format!(
            "[toolchain]\nchannel = \"{channel}\"\ncomponents = [\"clippy\", \"rust-src\"]\ntargets = [\"wasm32-unknown-unknown\"]\n"
        )
    };
    let installs = |channel: &str| {
        format!(
            "`rustup toolchain install {channel} --no-self-update --profile minimal --component clippy,rust-src \
             --target wasm32-unknown-unknown`"
        )
    };
    let [cargo, clippy] = ["cargo", "clippy-preview"].map(|name| format!("{name}-{MAC}"));
    let whole = [
        &cargo,
        &clippy,
        "rust-src",
        "rust-std-wasm32-unknown-unknown",
    ];
    machine.names("rust-toolchain.toml", &file("nightly"));

    // Without the folder, and beside a nightly of one date.
    let missing = machine.lacks("").expect("it is missing");
    assert!(
        missing.contains("toolchain nightly is not on this machine")
            && missing.contains(&installs("nightly")),
        "{missing}"
    );
    machine.toolchain(&format!("nightly-2026-08-10-{MAC}"), Some(&whole));
    assert_eq!(machine.lacks(""), Some(missing));

    machine.names("rust-toolchain.toml", &file("1.2.3"));
    let named = format!("1.2.3-{MAC}");
    for (held, lacks) in [
        (&whole[..], None),
        (
            &whole[..1],
            Some(
                "lacks the component clippy, the component rust-src, the target wasm32-unknown-unknown,",
            ),
        ),
        (
            &whole[..3],
            Some("lacks the target wasm32-unknown-unknown,"),
        ),
    ] {
        machine.toolchain(&named, Some(held));
        let said = machine.lacks("");
        assert_eq!(said.is_some(), lacks.is_some(), "{said:?}");
        let said = said.unwrap_or_default();
        assert!(said.contains(lacks.unwrap_or_default()), "{said}");
        assert!(
            lacks.is_none() || said.contains(&installs("1.2.3")),
            "{said}"
        );
    }

    // One that somebody linked in has no list, so nothing is said of it.
    machine.names("rust-toolchain.toml", &file("own"));
    machine.toolchain("own", None);
    assert_eq!(machine.lacks(""), None);
}

/// Breaks: read the clone in place of the run's own files; take the file of a folder above for the nearest; read the bare
/// name as no toolchain; or put a name into the command that a shell reads otherwise.
#[test]
fn the_nearest_file_of_the_run_s_own_tree_names_the_toolchain() {
    let machine = Machine::new();
    assert_eq!(machine.lacks("inner/deep"), None, "no file names one");
    machine.names("rust-toolchain.toml", "[toolchain]\nchannel = \"1.1.1\"\n");
    machine.names("inner/rust-toolchain", "1.2.2\n");
    machine.names(
        "inner/rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.3.3\"\n",
    );
    for (folder, channel) in [("", "1.1.1"), ("other", "1.1.1"), ("inner/deep", "1.2.2")]
    {
        let said = machine.lacks(folder).expect("it is missing");
        assert!(said.contains(&format!("toolchain {channel} is")), "{said}");
    }

    let added = machine.over("");
    let before = added.pinned().expect("git reads");
    machine.names("rust-toolchain.toml", "[toolchain]\nchannel = \"1.4.4\"\n");
    assert!(before.is_some());
    assert_eq!(added.pinned().expect("git reads"), before);

    for odd in [
        "[toolchain]\nchannel = \"1; rm x\"\n",
        "[toolchain]\nchannel = \"--force\"\n",
        "[toolchain]\nchannel = \"1.2.3\"\ncomponents = [\"$(x)\"]\n",
        "[toolchain]\npath = \"/somewhere\"\n",
        "1.2.3\n",
    ] {
        machine.names("rust-toolchain.toml", odd);
        assert_eq!(machine.lacks(""), None, "{odd}");
    }
}

/// Breaks: start such tests, which end with signal 6 in the middle; refuse a build, which starts no clippy, or a run over a
/// folder, which gets none; or leave out which version helps.
#[test]
fn tests_of_a_commit_of_another_rust_get_no_clippy() {
    let machine = Machine::new();
    let runs = |words: &[&str], of_commit: bool| {
        let command = words.iter().map(|&word| word.to_owned()).collect();
        let what = What {
            of_commit,
            command,
            ..machine.over("")
        };
        let other = what.other_rust("1.2.3").expect("git reads");
        other.map(|other| other.to_string())
    };
    let test = ["cargo", "test", "--workspace", "a_name"];
    assert_eq!(runs(&test, true), None, "no file names a toolchain");
    machine.names("rust-toolchain.toml", "[toolchain]\nchannel = \"1.2.3\"\n");
    assert_eq!(runs(&test, true), None, "both are of one Rust");

    machine.names("rust-toolchain.toml", "[toolchain]\nchannel = \"1.3.0\"\n");
    for tests in [&test[..], &["cargo", "nextest", "run"]] {
        let said = runs(tests, true).expect("it is refused");
        assert!(
            said.contains("names Rust 1.3.0")
                && said.contains("a clippy built with Rust 1.2.3")
                && said.contains("built with Rust 1.3.0 has to serve first"),
            "{said}"
        );
    }
    assert_eq!(runs(&["cargo", "build"], true), None);
    assert_eq!(runs(&test, false), None);
}
