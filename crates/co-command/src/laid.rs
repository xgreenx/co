//! The files of a company's checkout that run before co does, or without it: the launcher, git's hooks and their
//! settings, and the sandbox of the application in Slack. co holds their text, fills in the company's places, and lays
//! each by a rename over the old file, never removed first.

use std::{
    fmt,
    fs,
    io,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    str::FromStr,
};

use co_core::{
    IfThere as _,
    company::{
        Settings,
        SettingsError,
    },
};
use co_store::hooks::{
    Hook,
    HookFolder,
    Laying,
    ReplaceAs as _,
};
use thiserror::Error;

use crate::git::PublicClones;

/// A file of the checkout whose text co holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Laid {
    /// `bin/co`: runs the main checkout's program, or builds the first one.
    Launcher,
    /// git's hook after a merge or a rebase on main in the main checkout: `co update` in the background.
    PostMerge,
    /// git's pre-push hook of the checkout, its worktrees and the task store: a push goes to the company's repository
    /// alone.
    PrePush,
    /// git's pre-push hook in each clone of a repository strangers read: the search for the company's words.
    PublicPrePush,
    /// git's settings in each clone of a repository strangers read: the owner's address and the hooks' folder.
    PublicConfig,
    /// git's settings for every clone, which include the company's own file in its checkout and [`Laid::PublicConfig`] in a
    /// clone of a repository strangers read.
    PublicClones,
    /// What the application in Slack can reach on the machine.
    SlackSandbox,
    /// git for a session: a read goes to the real git, any other call to `co git`.
    GitShim,
}

impl Laid {
    /// Every one of them.
    pub const ALL: [Laid; 8] = [
        Laid::Launcher,
        Laid::PostMerge,
        Laid::PrePush,
        Laid::PublicPrePush,
        Laid::PublicConfig,
        Laid::PublicClones,
        Laid::SlackSandbox,
        Laid::GitShim,
    ];

    /// What the company's settings lack for its text; none where they hold all it names.
    pub fn wants(self, places: &Places) -> Option<Wanting> {
        match self {
            Laid::PublicConfig if places.email.is_none() => Some(Wanting::Email),
            _ => None,
        }
    }

    /// Its path in the checkout.
    pub fn path(self) -> &'static str {
        match self {
            Laid::Launcher => "bin/co",
            Laid::PostMerge => "build/git-hooks/post-merge",
            Laid::PrePush => "build/git-hooks/company/pre-push",
            Laid::PublicPrePush => "build/git-hooks/program/pre-push",
            Laid::PublicConfig => "build/git-hooks/program/config",
            Laid::PublicClones => "build/git-hooks/public.config",
            Laid::SlackSandbox => "build/slack/sandbox",
            Laid::GitShim => "bin/shims/git",
        }
    }

    /// Whether it is a program that its owner runs.
    pub fn runs(self) -> bool {
        match self {
            Laid::Launcher
            | Laid::PostMerge
            | Laid::PrePush
            | Laid::PublicPrePush
            | Laid::GitShim => true,
            Laid::PublicConfig | Laid::PublicClones | Laid::SlackSandbox => false,
        }
    }

    /// Its text for the company at `places`.
    pub fn text(self, places: &Places) -> String {
        let template = match self {
            Laid::Launcher => include_str!("laid/launcher.sh"),
            Laid::PostMerge => include_str!("laid/post-merge.sh"),
            Laid::PrePush => include_str!("laid/pre-push.sh"),
            Laid::PublicPrePush => include_str!("laid/public-pre-push.sh"),
            Laid::PublicConfig => include_str!("laid/public.config"),
            Laid::PublicClones => {
                return PublicClones::of(&places.checkout.0, &places.public)
            }
            Laid::SlackSandbox => include_str!("laid/sandbox.sb"),
            Laid::GitShim => include_str!("laid/git-shim.sh"),
        };
        places.fill(template)
    }

    /// Lays its text in the checkout at `root` where another stands or none. A program at the launcher's path stays: it
    /// may be the only one the company has.
    pub fn lay(self, root: &Path, places: &Places) -> io::Result<Laying> {
        let path = root.join(self.path());
        match self.unlike(root, places)? {
            None => return Ok(Laying::Stood),
            Some(Unlike::Program) => return Ok(Laying::Someone(path)),
            Some(Unlike::Missing | Unlike::Differs | Unlike::Unrunnable) => {}
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        path.replace_as(
            self.text(places).as_bytes(),
            if self.runs() { 0o755 } else { 0o644 },
        )?;
        Ok(Laying::Laid)
    }

    /// What is wrong with it in the checkout at `root`; none where it stands as co lays it.
    pub fn unlike(self, root: &Path, places: &Places) -> io::Result<Option<Unlike>> {
        let path = root.join(self.path());
        let Some(bytes) = fs::read(&path).if_there()? else {
            return Ok(Some(Unlike::Missing));
        };
        if self == Laid::Launcher && !bytes.starts_with(b"#!") {
            return Ok(Some(Unlike::Program));
        }
        let runs = fs::metadata(&path)?.permissions().mode() & 0o100 != 0;
        Ok(
            match (bytes == self.text(places).as_bytes(), runs || !self.runs()) {
                (false, _) => Some(Unlike::Differs),
                (true, false) => Some(Unlike::Unrunnable),
                (true, true) => None,
            },
        )
    }
}

impl fmt::Display for Laid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.path())
    }
}

/// A setting that a laid file's text names and the company's settings lack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Wanting {
    /// `[owner] email`, the address of the owner's commits in a clone of a repository strangers read.
    #[error(
        "co lays it once `email` under `[owner]` in build/company.toml names the address of the owner's commits"
    )]
    Email,
}

/// How a file co lays stands otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Unlike {
    /// No file stands there.
    #[error("it is missing")]
    Missing,
    /// Another text stands there.
    #[error("it is not the text co lays")]
    Differs,
    /// It is a program its owner may not run.
    #[error("it can't be run")]
    Unrunnable,
    /// A program stands at the launcher's path, which co never lays over.
    #[error(
        "it is a program, which co never lays over: move it to `bin/co-current`, its `.toml` and `.acts` beside it \
         with it, then run `bin/co-current settings lay`"
    )]
    Program,
}

/// A hook that co lays in the main checkout's folder of git's hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    /// After a merge: [`Laid::PostMerge`].
    PostMerge,
    /// After a rebase: [`Laid::PostMerge`].
    PostRewrite,
    /// Before a push: runs [`Laid::PrePush`] of the main checkout.
    PrePush,
}

impl Installed {
    /// The ones the checkout at `root` needs. The hooks after a merge or a rebase update co to the pin of
    /// `build/co/Cargo.toml`, so a checkout without that file needs the pre-push hook alone.
    pub fn of(root: &Path) -> io::Result<Vec<Installed>> {
        Ok(if root.join("build/co/Cargo.toml").try_exists()? {
            vec![
                Installed::PostMerge,
                Installed::PostRewrite,
                Installed::PrePush,
            ]
        } else {
            vec![Installed::PrePush]
        })
    }

    /// Its name in the folder of hooks.
    pub fn name(self) -> &'static str {
        match self {
            Installed::PostMerge => "post-merge",
            Installed::PostRewrite => "post-rewrite",
            Installed::PrePush => "pre-push",
        }
    }

    /// Its text for the company at `places`.
    pub fn text(self, places: &Places) -> String {
        match self {
            Installed::PostMerge | Installed::PostRewrite => Laid::PostMerge.text(places),
            Installed::PrePush => places.fill(include_str!("laid/installed-pre-push.sh")),
        }
    }

    /// Lays it in `hooks`.
    pub fn lay(self, hooks: &HookFolder, places: &Places) -> io::Result<Laying> {
        hooks.lay(self.name(), &self.text(places))
    }

    /// What is wrong with it in `hooks`: missing, unrunnable, or somebody's own; an older text of co's is
    /// [`Unlike::Differs`].
    pub fn unlike(
        self,
        hooks: &HookFolder,
        places: &Places,
    ) -> io::Result<Option<InstalledUnlike>> {
        let text = self.text(places);
        let Some(standing) = Hook::read(&hooks.path(self.name()))? else {
            return Ok(Some(InstalledUnlike::Laid(Unlike::Missing)));
        };
        Ok(
            match (standing.text == text, standing.is_cos(&text), standing.runs) {
                (_, false, _) => Some(InstalledUnlike::Someones),
                (false, true, _) => Some(InstalledUnlike::Laid(Unlike::Differs)),
                (true, true, false) => Some(InstalledUnlike::Laid(Unlike::Unrunnable)),
                (true, true, true) => None,
            },
        )
    }
}

/// How a hook of [`Installed`] stands otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum InstalledUnlike {
    /// As a file co lays.
    #[error(transparent)]
    Laid(Unlike),
    /// Somebody's own hook stands there, which co does not replace.
    #[error("it is somebody's own, which co leaves")]
    Someones,
}

/// A place of the company filled into a shell text: letters, digits and `. _ / @ + -` alone, so it ends no quote
/// and starts no command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place(String);

/// A place with another character in it.
#[derive(Debug, Error)]
#[error(
    "`{0}` holds a character besides letters, digits and `. _ / @ + -`, which a shell text would misread"
)]
pub struct Unsafe(String);

impl FromStr for Place {
    type Err = Unsafe;

    fn from_str(text: &str) -> Result<Place, Unsafe> {
        let safe = |c: char| c.is_ascii_alphanumeric() || "._/@+-".contains(c);
        match !text.is_empty() && text.chars().all(safe) {
            true => Ok(Place(text.to_owned())),
            false => Err(Unsafe(text.to_owned())),
        }
    }
}

/// The company's places that its files name.
#[derive(Clone, Debug)]
pub struct Places {
    /// The main checkout, below the home.
    checkout: Place,
    /// The folder of the members' clones, below the home.
    work: Place,
    /// The company's main branch.
    main: Place,
    /// The folders where programs are looked for, below the home.
    programs: Vec<Place>,
    /// The address of the owner's commits in a clone of a repository strangers read, where the settings name one.
    email: Option<Place>,
    /// The repository of co's own code.
    tool: Place,
    /// The repositories strangers read.
    public: Vec<&'static str>,
}

/// Why a checkout's places are unknown.
#[derive(Debug, Error)]
pub enum PlacesError {
    /// Its settings do not read.
    #[error("build/company.toml: {0}")]
    Unread(#[from] io::Error),
    /// Its settings are no company's.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// A place would be misread.
    #[error("build/company.toml: {0}")]
    Unsafe(#[from] Unsafe),
}

impl Places {
    /// The places that the settings of the checkout at `root` give, with the folders `programs` below the home.
    pub fn at<'p>(
        root: &Path,
        programs: impl IntoIterator<Item = &'p str>,
    ) -> Result<Places, PlacesError> {
        let file = root.join("build/company.toml");
        let text = fs::read_to_string(&file)?;
        Ok(Places::of(&Settings::read(&file, &text)?, programs)?)
    }

    /// The places `settings` give, with the folders `programs` below the home; a place a shell text would misread is refused.
    pub fn of<'p>(
        settings: &Settings,
        programs: impl IntoIterator<Item = &'p str>,
    ) -> Result<Places, Unsafe> {
        Ok(Places {
            checkout: settings.checkout.parse()?,
            work: settings.work.parse()?,
            main: settings.main.parse()?,
            programs: programs
                .into_iter()
                .map(str::parse)
                .collect::<Result<_, _>>()?,
            email: settings.email.as_deref().map(str::parse).transpose()?,
            tool: settings.program_repository.parse()?,
            public: settings.public_repositories.clone(),
        })
    }

    /// `template` with each place in it.
    fn fill(&self, template: &str) -> String {
        let programs: String = self
            .programs
            .iter()
            .map(|folder| format!("$HOME/{}:", folder.0))
            .collect();
        let filled = template
            .replace("@PROGRAMS@", &programs)
            .replace("@CHECKOUT@", &self.checkout.0)
            .replace("@WORK@", &self.work.0)
            .replace("@MAIN@", &self.main.0)
            .replace("@TOOL@", &self.tool.0);
        match &self.email {
            Some(email) => filled.replace("@EMAIL@", &email.0),
            None => filled,
        }
    }
}
