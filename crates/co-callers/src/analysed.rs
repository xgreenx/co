//! Rust read as text by rust-analyzer, where a compiler gives nothing: it starts programs that a project names, so it
//! runs in the fence.

use crate::{
    Bounds,
    Files,
    Index,
    compiled::{
        Build,
        CompileError,
    },
    fenced::{
        ANALYSER,
        Step,
        Written as _,
    },
};
use co_core::{
    Command,
    CommandRunner as _,
};
use serde::Serialize;
use std::{
    fs,
    time::{
        Duration,
        Instant,
    },
};

/// How long it may take: 99 seconds for a workspace of 30 crates.
const LONGEST: Duration = Duration::from_secs(20 * 60);

/// The settings of rust-analyzer that have it start nothing of the project's.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    cargo: Cargo,
    proc_macro: Macros,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Cargo {
    build_scripts: Scripts,
}

/// The build of the project's build scripts: with `enable` off it runs them all the same.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Scripts {
    enable: bool,
    /// What is started in the build's place.
    override_command: [&'static str; 1],
}

#[derive(Serialize)]
struct Macros {
    enable: bool,
}

impl Settings {
    const QUIET: Settings = Settings {
        cargo: Cargo {
            build_scripts: Scripts {
                enable: true,
                override_command: ["true"],
            },
        },
        proc_macro: Macros { enable: false },
    };
}

impl Build<'_> {
    /// The index of the text of `at`, read within `bounds`; none where no toolchain of this machine has the program.
    pub(crate) fn analysed(
        &self,
        at: &Files<'_>,
        bounds: Bounds,
    ) -> Result<Option<Index>, CompileError> {
        let Some((folder, locked)) = Build::workspaces(at)?.into_iter().next() else {
            return Ok(None);
        };
        let fenced = self.fenced(at, (&folder, locked), bounds, Instant::now())?;
        if !fenced.reads() {
            return Ok(None);
        }
        let env = fenced.env();
        let fetch = Build::fetch(&at.clone.join(&folder), locked, &env);
        // Without its packages the code still tells what it calls of its own.
        fenced.step(Step::Fetch, at.runner).run(&fetch)?;
        let file = |name: &str| fenced.moment().join(name);
        let (settings, scip) = (file("settings.json"), file("code.scip"));
        fs::write(&settings, serde_json::to_vec(&Settings::QUIET)?)
            .map_err(CompileError::at(&settings))?;
        let words = [
            ANALYSER,
            "scip",
            ".",
            "--output",
            &scip.to_string_lossy(),
            "--config-path",
            &settings.to_string_lossy(),
        ]
        .map(str::to_owned);
        let read = Command::new(words, LONGEST).cwd(at.clone).env(env);
        fenced.step(Step::Read, at.runner).run(&read)?.checked()?;
        let written = scip.bytes().ok_or(CompileError::NoList(scip))?;
        let index = Index::of(at.clone, at.commit.clone(), &written, at.runner)?;
        Ok(Some(index))
    }
}
