//! git's hooks that co lays in a repository: where git looks for them, and a hook written by a rename over the old one,
//! never removed first, so a git that starts meanwhile finds the old text or the new one.

use std::{
    fs,
    io,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use thiserror::Error;

use co_core::{
    Command,
    CommandRunner as _,
    Env,
    IfThere as _,
    RunError,
    System,
    replace::{
        SPARE,
        beside,
    },
};

/// The longest a git that reads a setting may take.
const GIT: Duration = Duration::from_secs(10);

/// The start of the second line of each hook co lays; a hook without it is co's only where its lines of code are.
pub const MARK: &str = "# Laid by co";

/// The folder where git looks for a repository's hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookFolder(PathBuf);

/// The settings send git for hooks outside the repository's own folder: into a work tree, whose files a write would
/// commit, or to a folder that other repositories share, whose hooks of the same name it would replace.
#[derive(Debug, Error)]
#[error("git looks for hooks in {0}, outside the repository's own folder")]
pub struct Outside(pub PathBuf);

/// Why the folder of hooks is unknown.
#[derive(Debug, Error)]
pub enum Unfound {
    /// git did not answer.
    #[error("git in {root}: {source}")]
    Git {
        /// The repository.
        root: PathBuf,
        /// Why.
        source: RunError,
    },
    /// The folder is outside the repository's own.
    #[error(transparent)]
    Outside(#[from] Outside),
}

/// A hook as it stands after [`HookFolder::lay`].
#[derive(Debug, PartialEq, Eq)]
pub enum Laying {
    /// co's text stood already.
    Stood,
    /// co's text was laid, where none or an older one of co's stood.
    Laid,
    /// Somebody's own hook stands at the path, and stays.
    Someone(PathBuf),
}

impl HookFolder {
    /// The folder of the repository at `root`, from git's answers there: `common` to `git rev-parse --git-common-dir`,
    /// and `set` to `git config --show-origin --get-all core.hooksPath`. The last path the settings give wins, read
    /// against `root`; without one, the `hooks` of `common`. A path outside `common` is refused. A path on git's command
    /// line is no setting of the repository's.
    pub fn of(root: &Path, common: &str, set: &str) -> Result<HookFolder, Outside> {
        let common = root.join(common.trim());
        let named = set
            .lines()
            .filter(|line| !line.starts_with("command line:"))
            .filter_map(|line| line.split_once('\t'))
            .next_back();
        let Some((_, path)) = named else {
            return Ok(HookFolder(common.join("hooks")));
        };
        let hooks = root.join(path.trim());
        let within = |folder: &Path| fs::canonicalize(folder).ok();
        let found = within(&hooks).or_else(|| {
            let name = hooks.file_name()?;
            Some(within(hooks.parent()?)?.join(name))
        });
        match (found, within(&common)) {
            (Some(found), Some(common)) if found.starts_with(&common) => {
                Ok(HookFolder(found))
            }
            _ => Err(Outside(hooks)),
        }
    }

    /// The folder of the repository at `root`, from git's answers there with `env`.
    pub fn at(root: &Path, env: &Env) -> Result<HookFolder, Unfound> {
        let failed = |source| Unfound::Git {
            root: root.to_owned(),
            source,
        };
        let git = |args: &[&str]| {
            let folder = root.display().to_string();
            let command = Command::git(["-C", folder.as_str()].iter().chain(args), GIT);
            System::default()
                .run(&command.env(env.clone()))
                .map_err(failed)
        };
        let common = git(&["rev-parse", "--git-common-dir"])?
            .checked()
            .map_err(failed)?;
        let set = git(&["config", "--show-origin", "--get-all", "core.hooksPath"])?;
        // git exits 1 where no setting names the path.
        let set = match set.code {
            Some(1) if set.stdout.is_empty() => Vec::new(),
            _ => set.checked().map_err(failed)?.stdout,
        };
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        Ok(HookFolder::of(root, &text(&common.stdout), &text(&set))?)
    }

    /// The hook `name` in the folder.
    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Lays `text` as the hook `name` where none stands or one of co's: one with [`MARK`] on its second line, or with
    /// the lines of code of `text`. Somebody's own hook stays.
    pub fn lay(&self, name: &str, text: &str) -> io::Result<Laying> {
        let path = self.path(name);
        match Hook::read(&path)? {
            Some(standing) if standing.text == text && standing.runs => {
                return Ok(Laying::Stood)
            }
            Some(standing) if !standing.is_cos(text) => return Ok(Laying::Someone(path)),
            _ => {}
        }
        fs::create_dir_all(&self.0)?;
        path.replace_as(text.as_bytes(), 0o755)?;
        Ok(Laying::Laid)
    }
}

/// A hook as it stands.
#[derive(Debug)]
pub struct Hook {
    /// Its text.
    pub text: String,
    /// Whether its owner may run it.
    pub runs: bool,
}

impl Hook {
    /// The hook at `path`; none where no file stands there.
    pub fn read(path: &Path) -> io::Result<Option<Hook>> {
        let Some(text) = fs::read_to_string(path).if_there()? else {
            return Ok(None);
        };
        let runs = fs::metadata(path)?.permissions().mode() & 0o100 != 0;
        Ok(Some(Hook { text, runs }))
    }

    /// Whether co laid it, as one text of co's or another, `text` being the newest.
    pub fn is_cos(&self, text: &str) -> bool {
        let marked = self
            .text
            .lines()
            .nth(1)
            .is_some_and(|line| line.starts_with(MARK));
        marked || code(&self.text).eq(code(text))
    }
}

/// A file put in place by a rename, its mode set when it is made, so that no reader finds it half written or without
/// its mode.
pub trait ReplaceAs {
    /// `bytes` in place of this path's file, of `mode`. A mode that lets others write is refused.
    fn replace_as(&self, bytes: &[u8], mode: u32) -> io::Result<()>;
}

impl ReplaceAs for Path {
    fn replace_as(&self, bytes: &[u8], mode: u32) -> io::Result<()> {
        if mode & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("mode {mode:o} lets others write"),
            ));
        }
        let (spare, _) = beside(self, SPARE, bytes, mode)?;
        spare.persist(self).map_err(|error| error.error)?;
        Ok(())
    }
}

/// The lines of a shell text that are no comment and not empty.
fn code(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}
