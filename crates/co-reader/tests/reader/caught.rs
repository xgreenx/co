//! A `claude` program that keeps what a session is started with.

use std::{
    ffi::OsString,
    fs::{
        self,
        Permissions,
    },
    io,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
};

use co_core::Env;
use tempfile::TempDir;

/// The folder the program stands in and writes to.
pub(crate) struct Caught(TempDir);

impl Caught {
    /// A `claude` that prints `answer`, a line without a `'`.
    pub(crate) fn printing(answer: &str) -> io::Result<Caught> {
        let folder = tempfile::tempdir()?;
        let program = folder.path().join("claude");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$PATH/argv\"\n/bin/cat > \"$PATH/given\"\n/usr/bin/env > \"$PATH/env\"\necho '{answer}'\n"
        );
        fs::write(&program, script)?;
        fs::set_permissions(&program, Permissions::from_mode(0o700))?;
        Ok(Caught(folder))
    }

    /// The program.
    pub(crate) fn program(&self) -> PathBuf {
        self.0.path().join("claude")
    }

    /// An environment whose PATH is the folder it writes to, and a secret.
    pub(crate) fn env(&self) -> Env {
        let path = self.0.path().into();
        Env([
            ("PATH".into(), path),
            ("GH_TOKEN".into(), OsString::from("secret")),
        ]
        .into())
    }

    /// What the session was given on its input; none where it never started.
    pub(crate) fn given(&self) -> Option<String> {
        fs::read_to_string(self.0.path().join("given")).ok()
    }

    /// The words of its command line.
    pub(crate) fn argv(&self) -> io::Result<Vec<String>> {
        let argv = fs::read_to_string(self.0.path().join("argv"))?;
        Ok(argv.lines().map(str::to_owned).collect())
    }

    /// The lines of the environment the session ran in.
    pub(crate) fn environment(&self) -> io::Result<Vec<String>> {
        let env = fs::read_to_string(self.0.path().join("env"))?;
        Ok(env.lines().map(str::to_owned).collect())
    }

    /// Asserts that what the session was given holds `text` after an escaped `@`, and that it attaches no files, has no
    /// secret of the caller's and signs in through the proxy of the settings.
    pub(crate) fn escaped(&self, text: &str) -> io::Result<()> {
        let given = fs::read_to_string(self.0.path().join("given"))?;
        assert!(!given.contains('@'), "{given}");
        assert!(given.contains(&format!("\\u0040{text}")), "{given}");
        let env = fs::read_to_string(self.0.path().join("env"))?;
        for own in [
            "CLAUDE_CODE_DISABLE_ATTACHMENTS=1",
            "HTTPS_PROXY=http://127.0.0.1:8080",
        ] {
            assert!(env.lines().any(|line| line == own), "{own} is not in {env}");
        }
        assert!(!env.contains("secret"), "{env}");
        Ok(())
    }
}
