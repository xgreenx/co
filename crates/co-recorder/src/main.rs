//! `co-recorder <commit>`: runs all tests of the workspace in the repository it stands in, whose files are those of the
//! commit, and prints which functions each of them ran. Cargo starts it too, by the settings that it hands over: as the
//! compiler of the workspace's crates, and as the starter of each test program.

#[cfg(target_os = "linux")]
use co_core::Refusal;
#[cfg(target_os = "linux")]
use co_recorder::Recorder;
#[cfg(target_os = "linux")]
use std::env;
use std::{
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
};

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    writeln!(io::stderr(), "co-recorder: it records on Linux alone").ok();
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let done = env::current_exe()
        .map_err(Refusal::of)
        .and_then(|program| Recorder { program }.start(&words));
    done.unwrap_or_else(|refusal| {
        // Standard error may be closed; the exit code still says that it failed.
        writeln!(io::stderr(), "co-recorder: {refusal}").ok();
        ExitCode::FAILURE
    })
}
