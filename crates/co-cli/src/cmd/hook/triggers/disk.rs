//! A build, or a look at the disk, while the disk is nearly full.

use co_sys::FreeSpace as _;

use crate::cmd::hook::triggers::called::Call;

/// What a program does that fills the disk: its name and the subcommands that build.
const BUILDS: [(&str, &[&str]); 2] = [
    (
        "cargo",
        &[
            "build", "b", "test", "t", "clippy", "check", "c", "run", "r", "bench", "nextest",
        ],
    ),
    ("forge", &["build", "test", "coverage"]),
];

impl Call {
    /// Whether it builds, or looks at the disk's space.
    pub(crate) fn minds_the_disk(&self) -> bool {
        self.ran().iter().any(|ran| {
            let builds = BUILDS.iter().find(|(program, _)| ran.program == *program);
            ran.program == "df" || builds.is_some_and(|(_, verbs)| ran.verb().is_some_and(|verb| verbs.contains(&verb)))
        })
    }

    /// The free bytes of the disk it ran on; none when they do not read.
    pub(crate) fn free(&self) -> Option<u64> {
        self.disk.as_deref()?.free_space().ok()
    }
}
