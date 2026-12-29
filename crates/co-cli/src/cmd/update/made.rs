//! What an update installs: the program GitHub built of the pinned commit, the one this machine built of it and tried, or
//! one cargo builds here.

use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
};

use cargo_metadata::Message;
use co_core::{
    Build,
    Command,
    CommandRunner as _,
    Env,
    IfThere as _,
    Refusal,
    System,
};
use co_run::PastBuilds as _;
use co_sys::{
    Bytes,
    FreeSpace as _,
};

use crate::cmd::hook::shelltoml::ShellToml;

use super::{
    BUILD,
    CURRENT,
    Origin,
    OwnToolchain,
    Sources,
    Step,
    Stop,
    Tree,
    Update,
    WORKSPACE,
    fetch::{
        FetchError,
        Origins,
    },
    pin::{
        FOLDER,
        Pin,
    },
    proofs::Versions,
    stepsback::StepsBack,
};

impl Update<'_> {
    /// Lays the program of `sources` at `staged`: the one that the pin names by its checksum, which is never built
    /// anew in its place, and else one built here.
    pub(crate) fn make(
        &self,
        sources: &Sources,
        staged: &Path,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<(), Stop> {
        let refused = |step: Step, e: &FetchError| {
            let reason = format!("{e}; {CURRENT} still serves");
            Stop::new(Some(&sources.tree), step, reason)
        };
        if let Origin::Own(own) = &sources.origin {
            let bin = self.checkout.join("bin");
            let shown =
                own.lay(&bin, &self.origins(), staged)
                    .map_err(|e| match e.step() {
                        // What the managers read of the others names the pin.
                        Step::Record => refused(Step::Record, &e),
                        _ => refused(Step::Other, &e),
                    })?;
            writeln!(out, "co update: {shown}").ok();
            return Ok(());
        }
        let laid = sources
            .pin()
            .and_then(|pin| pin.lay(&self.origins(), staged));
        if let Some(laid) = laid {
            laid.map_err(|e| refused(e.step(), &e))?;
            let whose = match sources.pin().is_some_and(Pin::is_ours) {
                true => "took the program this machine built",
                false => "fetched the program GitHub built",
            };
            writeln!(out, "co update: {whose}").ok();
            return Ok(());
        }
        self.floor(&sources.tree, err)?;
        let built = self.build(sources, err)?;
        fs::copy(built, staged)
            .map(drop)
            .map_err(Stop::file(Some(&sources.tree), staged))
    }

    /// Refused when the checkout's disk has under [`Update::min_free`] bytes free.
    fn floor(&self, tree: &Tree, err: &mut dyn Write) -> Result<(), Stop> {
        let need = self.min_free;
        let free = self.checkout.free_space().map_err(|e| {
            Stop::new(
                Some(tree),
                Step::Other,
                format!(
                    "the free space of {} was not read: {e}",
                    self.checkout.display()
                ),
            )
        })?;
        if free >= need {
            return Ok(());
        }
        writeln!(err, "co update: {} free", Bytes(free)).ok();
        Err(Stop::new(
            Some(tree),
            Step::Disk,
            format!(
                "the disk has under the {} a build needs; {CURRENT} still serves",
                Bytes(need)
            ),
        ))
    }

    /// Builds `sources` with the settings and tables of the main checkout and answers the path of its `co`: the
    /// checkout's own workspace in its `target`, a pinned commit in the emptied `target` of [`Update::builds`],
    /// whatever the environment's target folder. cargo's diagnostics go to `err`.
    fn build(&self, sources: &Sources, err: &mut dyn Write) -> Result<PathBuf, Stop> {
        let tree = &sources.tree;
        let rust = self.checkout.join(WORKSPACE);
        let target = match sources.pin() {
            Some(_) => self.compiled_in(),
            None => rust.join("target"),
        };
        // Of two commits of one repository cargo takes the crates its target folder already holds for both.
        if sources.pin().is_some()
            && let Err(e) = fs::remove_dir_all(&target).if_there()
        {
            let why = format!(
                "{} was not emptied: {e}; {CURRENT} still serves",
                target.display()
            );
            return Err(Stop::new(Some(tree), Step::Other, why));
        }
        // From the commit, not from the checkout's file, which may change during the build.
        let settings = target.join("company.toml");
        let committed = self.printed(&["cat-file", "blob", &sources.settings])?;
        fs::create_dir_all(&target)
            .and_then(|()| fs::write(&settings, committed))
            .map_err(Stop::file(Some(tree), &settings))?;
        let mut env = self.env_of_builds().map_err(|e| {
            Stop::new(
                Some(tree),
                Step::Build,
                format!("{e}; {CURRENT} still serves"),
            )
        })?;
        for (name, value) in [
            ("CO_SETTINGS", settings.into_os_string()),
            ("CO_BUILD", self.checkout.join("build").into_os_string()),
            ("CO_TREE", OsString::from(tree.to_string())),
            ("CARGO_TARGET_DIR", target.into_os_string()),
            ("CARGO_INSTALL_ROOT", self.installed().into_os_string()),
        ] {
            env.0.insert(OsString::from(name), value);
        }
        let (argv, folder, what) = match sources.pin() {
            Some(pin) => (
                Update::install(pin),
                self.checkout.join(FOLDER),
                pin.to_string(),
            ),
            None => (Update::compile(), rust, WORKSPACE.to_owned()),
        };
        let failed = |why: String| Stop::new(Some(tree), Step::Build, why);
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        let (argv, folder) = self
            .cargo(&words, &folder)
            .map_err(|e| failed(format!("{e}; {CURRENT} still serves")))?;
        let done = StepsBack::of(&System::default())
            .run(&Command::new(argv, BUILD).cwd(&folder).env(env))
            .map_err(|e| {
                failed(format!("cargo does not run ({e}); {CURRENT} still serves"))
            })?;
        err.write_all(&done.stderr).ok();
        let built = match sources.pin() {
            Some(_) => Some(self.installed().join("bin").join("co")),
            None => Update::compiled(&done.stdout),
        };
        match built {
            Some(co) if done.succeeded() => Ok(co),
            _ => Err(failed(format!(
                "the build of {what} at {tree} failed; {CURRENT} still serves"
            ))),
        }
    }

    /// Where the program of a pin may come from.
    pub(crate) fn origins(&self) -> Origins<'_> {
        Origins {
            github: self.github,
            env: self.env,
            versions: Versions::of(&self.builds),
        }
    }

    /// The compiler that it starts, laid where it is not there yet; none where that is the one on PATH.
    fn compiler(&self) -> Result<Option<OwnToolchain>, Refusal> {
        let own = self.toolchains.as_ref();
        own.map(|own| own.laid(&System::default()))
            .transpose()
            .map_err(Refusal::of)
    }

    /// The environment of what it starts: the real cargo, past the stand-in that sends a member's cargo to the queue.
    pub(crate) fn env_of_builds(&self) -> Result<Env, Refusal> {
        let env = self.env.clone().real();
        let folders = ShellToml::folders(&Build::at(self.checkout.join("build")));
        Ok(match self.compiler()? {
            Some(own) => own.env(env, &folders),
            None => env.with_programs(&folders),
        })
    }

    /// cargo with `words` for the workspace in `folder`, and where it starts. Cargo reads settings in each folder above the
    /// one that it starts in, so the compiler of its own folder starts at the root and is told where the workspace is.
    pub(crate) fn cargo(
        &self,
        words: &[&str],
        folder: &Path,
    ) -> Result<(Vec<String>, PathBuf), Refusal> {
        let own = self.compiler()?;
        let program = own.as_ref().map_or("cargo".into(), OwnToolchain::cargo);
        let mut argv = vec![program.display().to_string()];
        argv.extend(words.iter().map(|word| (*word).to_owned()));
        if own.is_none() {
            return Ok((argv, folder.to_owned()));
        }
        // An install takes its workspace from git.
        if words.first() != Some(&"install") {
            let manifest = folder.join("Cargo.toml").display().to_string();
            argv.extend(["--manifest-path".to_owned(), manifest]);
        }
        Ok((argv, PathBuf::from("/")))
    }

    /// Removes what cargo left of a pinned commit's build, whose program is laid by then: the next build takes nothing of
    /// it.
    pub(crate) fn clear_builds(&self, err: &mut dyn Write) {
        for folder in [self.compiled_in(), self.installed()] {
            if let Err(e) = fs::remove_dir_all(&folder).if_there() {
                writeln!(err, "co update: {} stays: {e}", folder.display()).ok();
            }
        }
    }

    /// The folder cargo compiles a pinned commit in.
    fn compiled_in(&self) -> PathBuf {
        self.builds.join("target")
    }

    /// The folder cargo installs a pinned commit's `co` into.
    fn installed(&self) -> PathBuf {
        self.builds.join("out")
    }

    /// cargo's build of the workspace it runs in.
    fn compile() -> Vec<String> {
        [
            "build",
            "--release",
            "--locked",
            "-p",
            "co-cli",
            "--message-format=json-render-diagnostics",
        ]
        .map(str::to_owned)
        .into()
    }

    /// cargo's build of `pin` into [`Update::installed`], with the lock file of its commit.
    fn install(pin: &Pin) -> Vec<String> {
        let url = pin.url();
        [
            "install",
            "--git",
            &url,
            "--rev",
            pin.rev(),
            "--locked",
            "--force",
            "co-cli",
        ]
        .map(str::to_owned)
        .into()
    }

    /// The last `co` cargo's messages name, under a target triple when one is configured.
    fn compiled(messages: &[u8]) -> Option<PathBuf> {
        Message::parse_stream(messages)
            .filter_map(Result::ok)
            .filter_map(|message| match message {
                Message::CompilerArtifact(artifact) => artifact.executable,
                _ => None,
            })
            .filter(|executable| executable.file_name() == Some("co"))
            .last()
            .map(Into::into)
    }
}
