//! The settings of the sample company, as a service holds them.

use std::{
    env,
    fs,
    os::unix::fs::symlink,
    process::Command,
};

use co_core::{
    Build,
    Config,
    Limit,
    Never,
    StaffLimits,
    StartsAlone as _,
};
use co_store::{
    roster::{
        Absent,
        Roster,
    },
    settings::{
        Settings,
        SettingsSet,
    },
};

use crate::Program as _;

/// The sample company's settings file.
const COMPANY: &str = include_str!("../build/company.toml");
/// The head of the company's own table there, which a key of it may follow.
pub const COMPANY_TABLE: &str = "[company]\n";
/// The folder of its tables.
const TABLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/build");

/// Runs the ignored test `child` of this test binary, by its path there, in a company whose settings lack `part` of the
/// sample's: a process reads the settings once, so a copy of the binary runs it with a file of its own beside it.
pub fn without(part: &str, child: &str) {
    with(part, "", child);
}

/// The same in a company whose settings hold `other` in place of `part`.
pub fn with(part: &str, other: &str, child: &str) {
    assert!(COMPANY.contains(part), "the settings hold no {part:?}");
    let folder = tempfile::tempdir().expect("a folder");
    // co reads a company's tables from `build/` beside the folder of its program.
    symlink(TABLES, folder.path().join("build")).expect("the sample's tables");
    let programs = folder.path().join("bin");
    fs::create_dir(&programs).expect("the program's folder");
    let program = programs.join("tests");
    program
        .copy_of(&env::current_exe().expect("this test binary"))
        .expect("a copy of the tests");
    let settings = COMPANY
        .replacen(part, other, 1)
        .replace("sample = true\n", "");
    fs::write(programs.join("tests.toml"), settings).expect("its settings");

    let ran = Command::new(&program)
        .args([
            "--ignored",
            "--exact",
            child,
            "--nocapture",
            "--test-threads=1",
        ])
        .output_alone()
        .expect("the copy runs");

    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// Those of the compiled build, with `limits` in place of its own.
pub fn settings(limits: StaffLimits) -> Settings {
    let config = Config::load(&Build::compiled()).expect("the build's tables");
    configured(config, limits)
}

/// The sessions that a staff with nobody on it finds gone: none.
pub fn nobody() -> Absent {
    Roster::default().gone(&StaffLimits::default())
}

/// The limits of a company whose member `name` is switched off.
pub fn off(name: &str) -> StaffLimits {
    StaffLimits {
        limits: vec![Limit {
            member: name.parse().expect("a member's name"),
            never: Never::Anything,
            reason: "rests".to_owned(),
        }],
        ..StaffLimits::default()
    }
}

/// Those of the compiled build, with `config` and `limits` in place of its own.
pub fn configured(config: Config, limits: StaffLimits) -> Settings {
    let build = Build::compiled();
    Settings::from(SettingsSet {
        build,
        config,
        limits,
    })
}
