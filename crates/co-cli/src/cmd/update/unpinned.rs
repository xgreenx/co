//! The program of a company whose files pin none: the one that serves, or the release that a typed update takes in its
//! place. Its own SHA-256 names it, so the program that serves is the only word of which version was chosen.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Repo,
    Sha,
    company::PROGRAM_REPOSITORY,
};
use co_github::Commit;

use super::{
    CURRENT,
    Origin,
    PIN,
    Step,
    Stop,
    Update,
    WORKSPACE,
    fetch::{
        FetchError,
        Origins,
        Release,
        Shown,
        Sum,
        Version,
    },
};

/// Which program an update installs in a company whose files pin none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Takes {
    /// The one that serves, with the settings of now.
    #[default]
    Served,
    /// That of the newest numbered release; the one that serves where that is no newer than `than`, its version.
    Newest {
        /// None where the program that serves has no number.
        than: Option<Version>,
    },
    /// That of the release of this version, be it an older one.
    Version(Version),
}

/// A program that no file of the company names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Own {
    sum: Sum,
    /// Where it comes from; none for the one that serves.
    release: Option<Box<(Commit, Release)>>,
}

impl Own {
    /// The one that serves in `bin`; none where none does.
    fn served(bin: &Path) -> Result<Option<Own>, Stop> {
        let program = bin.join(CURRENT);
        let bytes = fs::read(&program)
            .if_there()
            .map_err(Stop::file(None, &program))?;
        Ok(bytes.map(|bytes| Own {
            sum: Sum::of(&bytes),
            release: None,
        }))
    }

    /// The line that its binary's name comes from, beside that of the settings.
    pub(crate) fn names(&self) -> String {
        format!("{}\n", self.sum)
    }

    /// Whether it comes in the place of the one that serves.
    pub(crate) fn is_new(&self) -> bool {
        self.release.is_some()
    }

    /// Lays it at `to`, from `bin` or from its release, once its SHA-256 is right.
    pub(crate) fn lay(
        &self,
        bin: &Path,
        origins: &Origins<'_>,
        to: &Path,
    ) -> Result<Shown, FetchError> {
        match self.release.as_deref() {
            Some((commit, release)) => release.lay_unpinned(commit, origins, to),
            None => self
                .sum
                .lay_from(&bin.join(CURRENT), to)
                .map(|()| Shown::Serves),
        }
    }
}

impl Update<'_> {
    /// Whether `commit` holds `path`.
    pub(crate) fn has(&self, commit: &Sha, path: &str) -> Result<bool, Stop> {
        let listed = self.printed(&["ls-tree", commit.as_str(), "--", path])?;
        Ok(!listed.is_empty())
    }

    /// What this update installs where the company's files say nothing of it, and a line on that; none where its [`PIN`]
    /// or its [`WORKSPACE`] says it. GitHub is asked once, and only for another program than the one that serves.
    pub(crate) fn own(&self, bin: &Path) -> Result<Option<(Own, String)>, Stop> {
        let refused = |why: String| {
            Stop::new(None, Step::Other, format!("{why}; {CURRENT} still serves"))
        };
        let head = self.head()?;
        for path in [PIN, WORKSPACE] {
            if self.has(&head, path)? {
                return match self.takes {
                    Takes::Served | Takes::Newest { .. } => Ok(None),
                    Takes::Version(_) => Err(refused(format!(
                        "{path} says which co this company runs, so change it there"
                    ))),
                };
            }
        }
        let served = Own::served(bin)?;
        let (version, than) = match &self.takes {
            Takes::Served => {
                let served = served.ok_or_else(|| {
                    Stop::new(None, Step::Other, format!("no program lies at {CURRENT}"))
                })?;
                return Ok(Some((served, "the version stays".to_owned())));
            }
            Takes::Newest { than } => (None, than.as_ref()),
            Takes::Version(version) => (Some(version), None),
        };
        let repo: Repo = PROGRAM_REPOSITORY
            .parse()
            .map_err(|e| refused(format!("co's own repository is none: {e}")))?;
        let release = Release::published(&repo, version, self.env)
            .map_err(|e| refused(e.to_string()))?;
        let named = release.version();
        // The page of the newest can name a state of main, which has no number.
        let is_no_newer = version.is_none()
            && named
                .number()
                .is_none_or(|number| than.and_then(Version::number) >= Some(number));
        let sum = release
            .sum(release.commit())
            .map_err(|e| refused(e.to_string()))?
            .clone();
        Ok(Some(match served {
            Some(served) if served.sum == sum => {
                let said = format!("{named} serves already");
                (served, said)
            }
            Some(served) if is_no_newer => {
                let said = format!(
                    "the version stays: GitHub names {named}, which is no newer one"
                );
                (served, said)
            }
            _ => {
                let said = match version {
                    Some(_) => format!("takes {named}"),
                    None => format!("takes {named}, the newest version"),
                };
                let source = Commit {
                    repo,
                    rev: release.commit().clone(),
                };
                let release = Some(Box::new((source, release)));
                (Own { sum, release }, said)
            }
        }))
    }

    /// Gives the program that serves in `bin` a name of its own where it is a plain file, as `co init` lays it, so that the
    /// swap leaves it there; answers that name, or the one that the link has.
    pub(crate) fn before(&self, bin: &Path) -> Result<Option<PathBuf>, Stop> {
        let current = bin.join(CURRENT);
        match fs::read_link(&current) {
            Ok(link) => return Ok(Some(link)),
            // What is no link.
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {}
            Err(_) => return Ok(None),
        }
        let Some(own) = Own::served(bin)? else {
            return Ok(None);
        };
        let sources = self.sources(Some(&own))?;
        if !matches!(sources.origin, Origin::Own(_)) {
            return Ok(None);
        }
        let tree = &sources.tree;
        let binary = bin.join(tree.binary());
        if !binary.exists() {
            fs::hard_link(&current, &binary).map_err(Stop::file(Some(tree), &binary))?;
        }
        self.settle(&sources, &binary)?;
        self.place(&sources, &binary)?;
        Ok(Some(PathBuf::from(tree.binary())))
    }
}
