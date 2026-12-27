//! A member of a made-up company: what a call of it runs under, as the program and as the hook on a tool call.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::Path,
    process::{
        Command,
        ExitCode,
    },
};

use co_cli::{
    Company,
    Context,
    cmd::hook::write::WriteHook,
};
use co_core::{
    Build,
    Clock,
    Env,
    SystemClock,
    TakeSaid,
    Taken,
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
};

use crate::ran::Ran;

/// The member of `session` in the company whose store is `store`, under the home `home`.
pub(crate) struct Member<'a> {
    pub(crate) home: &'a Path,
    pub(crate) store: &'a Path,
    pub(crate) session: &'a str,
}

impl Member<'_> {
    /// `co <args>` run by it in the Claude session `claude`, `input` on its standard input.
    pub(crate) fn co(&self, claude: &str, args: &[&str], input: &str) -> Ran {
        self.co_on(
            &std::env::var_os("PATH").unwrap_or_default(),
            claude,
            args,
            input,
        )
    }

    /// The same, with the programs of `path`.
    pub(crate) fn co_on(
        &self,
        path: &OsStr,
        claude: &str,
        args: &[&str],
        input: &str,
    ) -> Ran {
        Ran::given(
            Command::new(env!("CARGO_BIN_EXE_co"))
                .args(args)
                .env_clear()
                .env("PATH", path)
                .env("HOME", self.home)
                .env("CO_STORE", self.store)
                .env("CLAUDE_CODE_HOST_SESSION_ID", self.session)
                .env("CLAUDE_CODE_SESSION_ID", claude),
            input,
        )
    }

    /// What `co hook write` prints on its call `input`, with the settings of the folder `build`.
    pub(crate) fn hook(&self, build: &Path, input: &str) -> Vec<u8> {
        self.hook_by(build, input, SystemClock)
    }

    /// The same, its time told by `clock`.
    pub(crate) fn hook_by(
        &self,
        build: &Path,
        input: &str,
        clock: impl Clock + Send + Sync + 'static,
    ) -> Vec<u8> {
        let env = Env(BTreeMap::from(
            [
                ("HOME", self.home.as_os_str()),
                ("CO_STORE", self.store.as_os_str()),
                ("CLAUDE_CODE_HOST_SESSION_ID", self.session.as_ref()),
            ]
            .map(|(name, value)| (OsString::from(name), value.to_owned())),
        ));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(build), clock),
            out: &mut out,
        };
        assert_eq!(WriteHook {}.answer(&mut ctx, input), Ok(ExitCode::SUCCESS));
        out
    }

    /// Hires it as the developer `name`.
    pub(crate) fn hired(&self, name: &str) {
        let hired = Change::Hired {
            at: "2026-12-22T08:00:00+00:00".parse().expect("a moment"),
            session: self.session.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let folder = self.store.join(FOLDER);
        fs::create_dir_all(&folder).expect("the staff's folder");
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(folder.join("events.jsonl"));
        writeln!(
            log.expect("the staff's log"),
            "{}",
            hired.line().expect("a roster line")
        )
        .expect("a line");
    }
}

/// The rows that a developer takes in a folder of tasks.
pub(crate) trait Takes {
    /// Gives `name` the one row, whose state is `state`, of a new task `title`; the task.
    fn takes(
        &self,
        name: &str,
        title: &str,
        state: &str,
    ) -> Result<String, Box<dyn Error>>;
}

impl Takes for TaskFolder {
    fn takes(
        &self,
        name: &str,
        title: &str,
        state: &str,
    ) -> Result<String, Box<dyn Error>> {
        let task = self.create(title, &session("local_manager")).id;
        let taken = Taken {
            role: "developer".to_owned(),
            member: "local_developer".to_owned(),
            name: name.to_owned(),
            row: "Shelf".to_owned(),
            repos: Vec::new(),
            word: None,
            said: TakeSaid::default(),
        };
        self.append(&task, &session("local_developer"), taken.into(), None)?;
        let row = format!("| Shelf | {name} (took; was free (developer)) | {state} |");
        let plan = format!("| task | owner | state |\n|---|---|---|\n{row}\n");
        fs::write(self.root().join(&task).join("plan.md"), plan)?;
        Ok(task)
    }
}
