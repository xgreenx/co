//! What stands before the command of a run starts, by its repository's row: its tools, its variables, an empty database, and what
//! is made from its files.

use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::Duration,
};

use co_core::{
    Command as Asked,
    CommandRunner,
    IfThere as _,
    Sha,
};
use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    Server,
    ServerError,
    fence::Fence,
};
use crate::away::{
    Made,
    Name,
    RepositoryRow,
    RunFolder,
};

/// Makes what is due, then starts the command.
const STARTS: &str = include_str!("standing.sh");
/// How long the server of the databases may take.
const DATABASE: Duration = Duration::from_secs(60);
/// The variables of every run. The browsers of all folders lie in one place, where an install would delete those that its own
/// folder does not use. pnpm asks nobody before it lays its folder anew.
const ALWAYS: [(&str, &str); 6] = [
    ("USER", "dev"),
    ("LANG", "C.UTF-8"),
    ("CARGO_TERM_COLOR", "never"),
    ("npm_config_confirm_modules_purge", "false"),
    ("pnpm_config_confirm_modules_purge", "false"),
    ("PLAYWRIGHT_SKIP_BROWSER_GC", "1"),
];

impl Server {
    /// The `PATH` of a run with `tools`.
    fn path(&self, tools: &BTreeMap<Name, Name>) -> Result<OsString, ServerError> {
        let mut folders = Vec::new();
        for (tool, version) in tools {
            let programs = self.tools.join(tool.to_string());
            let programs = programs.join(version.to_string()).join("bin");
            if !programs.is_dir() {
                let why = format!("the machine has no {tool} {version}");
                return Err(ServerError::Refused(why));
            }
            folders.push(programs);
        }
        folders.push(self.home.join(".cargo/bin"));
        folders.extend(["/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
        env::join_paths(folders)
            .map_err(|error| ServerError::Refused(format!("the path of a run: {error}")))
    }
}

/// A run's command, and what has to stand before it.
pub(crate) struct Standing<'a> {
    pub(crate) fence: &'a Fence<'a>,
    pub(crate) row: RepositoryRow,
}

impl Standing<'_> {
    /// The first `count` signs of the digest of `text`.
    fn digest(text: impl AsRef<[u8]>, count: usize) -> String {
        let digest = Sha256::digest(text);
        let signs = digest.iter().map(|byte| format!("{byte:02x}"));
        signs.collect::<String>().chars().take(count).collect()
    }

    /// `words` within the fence, behind what is due of all that `commit` in `folder` is made into.
    pub(crate) fn starts(
        &self,
        (folder, commit): (&RunFolder<'_>, &Sha),
        words: &[String],
        runner: &dyn CommandRunner,
    ) -> Result<Command, ServerError> {
        let due = self.due(folder, commit)?;
        let mut more = Vec::new();
        for (name, value) in self.variables(runner)? {
            more.extend(["--setenv".into(), name.into(), value]);
        }
        let mut all = ["bash", "-c", STARTS, "standing"]
            .map(str::to_owned)
            .to_vec();
        all.extend(due);
        all.push("--".to_owned());
        all.extend_from_slice(words);
        Ok(self.fence.around(&more, &all))
    }

    fn variables(
        &self,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<(String, OsString)>, ServerError> {
        let server = self.fence.server;
        let mut all: Vec<(String, OsString)> = ALWAYS
            .map(|(name, value)| (name.to_owned(), value.into()))
            .into();
        all.push(("HOME".to_owned(), server.home.clone().into()));
        all.push(("PATH".to_owned(), server.path(&self.row.tools)?));
        if let Some(toolchain) = &self.row.toolchain {
            all.push(("RUSTUP_TOOLCHAIN".to_owned(), toolchain.to_string().into()));
        }
        if let Some(variable) = &self.row.database {
            all.push((variable.to_string(), self.database(runner)?.into()));
        }
        let own = self.row.env.iter();
        all.extend(own.map(|(name, value)| (name.clone(), value.into())));
        Ok(all)
    }

    /// The address of an empty database that is this folder's own.
    fn database(&self, runner: &dyn CommandRunner) -> Result<String, ServerError> {
        let Some(server) = &self.row.databases else {
            let why =
                "`databases` in the row of server.toml names no server for its database";
            return Err(ServerError::Refused(why.to_owned()));
        };
        let server = server.trim_end_matches('/');
        let folder = self.fence.place.made.display().to_string();
        let name = format!("b_{}", Standing::digest(folder, 16));
        let words = [
            "psql",
            "-qX",
            "-v",
            "ON_ERROR_STOP=1",
            "-c",
            "SET client_min_messages = warning",
            "-c",
            &format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
            "-c",
            &format!("CREATE DATABASE {name}"),
            &format!("{server}/postgres"),
        ];
        let asked = Asked::new(words.map(str::to_owned), DATABASE);
        let made = runner.run(&asked).and_then(|done| done.checked());
        made.map_err(|error| {
            ServerError::Refused(format!("PostgreSQL gives no database: {error}"))
        })?;
        Ok(format!("{server}/{name}"))
    }

    /// The words for what is due: the note of each, what it says once that is made, and the lines that make it. One without a note
    /// has none of its files here. It is due again once its files, the lines, the tools or the variables are others.
    fn due(
        &self,
        folder: &RunFolder<'_>,
        commit: &Sha,
    ) -> Result<Vec<String>, ServerError> {
        let made = &self.row.made;
        if made.is_empty() {
            return Ok(Vec::new());
        }
        let from = made.iter().flat_map(|made| &made.from);
        let from: Vec<&Path> = from.map(PathBuf::as_path).collect();
        let mut ids = folder.ids(commit, &from)?.into_iter();
        let mut due = Vec::new();
        for Made { from, run, .. } in made {
            let ids: Vec<_> = ids.by_ref().take(from.len()).collect();
            if ids.iter().all(Option::is_none) {
                due.extend([String::new(), String::new(), run.clone()]);
                continue;
            }
            let RepositoryRow {
                toolchain,
                tools,
                env,
                ..
            } = &self.row;
            let state = format!("{ids:?} {run:?} {tools:?} {toolchain:?} {env:?}");
            let state = Standing::digest(state, 64);
            let note = self.fence.place.made.join(Standing::digest(run, 16));
            let said = fs::read_to_string(&note).if_there();
            let said = said.map_err(ServerError::at(&note))?;
            if said.is_none_or(|said| said.trim_end() != state) {
                due.extend([note.display().to_string(), state, run.clone()]);
            }
        }
        Ok(due)
    }
}
