//! What a checkout serves: its own personality export and each kept task pin's export and prompts, and the checks that
//! they, and the agent files match their pins.
//!
//! A pin is a commit, so each folder is written once and served from its stamp after: a serve with nothing new reads
//! only the keep list and the stamps, and starts no git. A verifying serve, `co roles sync` with no pin, compares
//! every export and prompts folder with its commit again and replaces what differs.

use std::{
    collections::BTreeSet,
    fmt,
    path::Path,
};

use co_core::{
    Build,
    MANAGER,
    OneLine as _,
    Sha,
    ShortSha as _,
};
use co_store::called::called;

use serde::{
    Deserialize,
    Serialize,
};

use super::{
    catalog::Catalog,
    compose::Compose,
    personality::{
        Checkout,
        EXPORT,
        Personality,
        PersonalityError,
        Tree,
        Version,
    },
    pins::{
        PinStates,
        TaskPin,
    },
    templates::Templates,
};

/// What a serve changed, and what it could not serve.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Served {
    /// One line per export synced or pin dropped.
    pub changed: Vec<String>,
    /// One line per export or prompts folder that failed and was removed.
    pub problems: Vec<String>,
}

/// How hard a serve looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Writes only what is missing: a stamped folder is served as it is.
    New,
    /// Compares every folder with its commit and replaces what differs.
    Verify,
}

/// An error as one line, its whitespace runs single spaces.
fn line(e: &dyn fmt::Display) -> String {
    e.to_string().one_line()
}

/// A checkout's role files at its personality pin, with what tells which task pins are merged.
pub struct Roles<'r> {
    /// The checkout.
    pub root: &'r Path,
    /// The texts `build/roles.toml` names.
    pub personality: &'r Personality,
    /// Whether a task pin is on origin's main.
    pub pin_state: PinStates<'r>,
}

/// What is to be laid of the cards of a checkout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Lay {
    /// What is missing of its personality and of each pin it keeps.
    Missing,
    /// The same, and what differs from its commit.
    Differing,
    /// The pin `commit`, kept for `name`, a task or a member.
    Kept {
        /// The company commit.
        commit: Sha,
        /// Who reads it.
        name: String,
    },
    /// Nothing more for this task.
    Released(String),
}

impl Roles<'_> {
    /// Whether the personality and every pin this checkout keeps are laid, as their stamps say: then [`Pass::New`] writes
    /// nothing.
    pub fn laid(&self) -> Result<bool, PersonalityError> {
        if !self.personality.in_sync()? {
            return Ok(false);
        }
        for commit in Checkout(self.root.to_path_buf()).kept()?.keys() {
            let pin = TaskPin::new(self.root, commit);
            let Some(personality) = pin.served() else {
                return Ok(false);
            };
            if !self
                .personality
                .of_pin(&pin, personality, true)?
                .in_sync()?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether this checkout keeps `commit` alone for `name`, and all it keeps is laid.
    pub fn keeps(&self, commit: &Sha, name: &str) -> Result<bool, PersonalityError> {
        let checkout = Checkout(self.root.to_path_buf());
        Ok(checkout.keeps_only(commit, name)? && self.laid()?)
    }

    /// Brings this checkout's personality and every task pin it keeps to their commits, then removes the rest. A pin
    /// that fails loses its files, so no read returns another version's text; a kept sha this repository does not have
    /// is an old personality pin, and is dropped.
    pub fn serve(&self, pass: Pass) -> Result<Served, PersonalityError> {
        let mut served = Served::default();
        let mut exports = BTreeSet::from([self.personality.version.name.clone()]);
        let mut prompts = BTreeSet::new();
        self.serve_own(pass, &mut served)?;
        let checkout = Checkout(self.root.to_path_buf());
        for (commit, tasks) in checkout.kept()? {
            let tasks = tasks.join(", ");
            let pin = TaskPin::new(self.root, &commit);
            let stamped = match pass {
                Pass::New => pin.served(),
                Pass::Verify => None,
            };
            let pin = match stamped.is_none() && (pass == Pass::Verify || !pin.written())
            {
                false => pin,
                true => match TaskPin::resolve(self.root, &commit, self.pin_state) {
                    Ok(pin) => pin,
                    Err(PersonalityError::NotACommit(_)) => {
                        checkout.forget(commit.as_str())?;
                        served.changed.push(format!(
                            "dropped pin {} of {tasks}: not a company commit, so an old personality pin; sync again \
                             with the task's pin",
                            commit.as_str().short_sha()
                        ));
                        continue;
                    }
                    Err(e) => {
                        served.problems.push(format!(
                            "task pin {} of {tasks} cannot be read: {}",
                            commit.as_str().short_sha(),
                            line(&e)
                        ));
                        continue;
                    }
                },
            };
            match self.serve_pin(&pin, stamped, pass) {
                Ok((export, changed)) => {
                    served.changed.extend(changed);
                    exports.insert(export);
                    prompts.insert(commit);
                }
                Err(e) => {
                    pin.prompts.delete()?;
                    let name = pin
                        .prompts
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned());
                    served.problems.push(format!(
                        "{}/ of {tasks} cannot be served and was removed: {}",
                        name.unwrap_or_default(),
                        line(&e)
                    ));
                }
            }
        }
        checkout.prune(&exports, &prompts)?;
        Ok(served)
    }

    /// Brings this checkout's own personality export to its pin, noting in `served` what changed; one that fails is
    /// removed.
    fn serve_own(&self, pass: Pass, served: &mut Served) -> Result<(), PersonalityError> {
        let name = &self.personality.version.name;
        let synced = match pass {
            Pass::New => self.personality.sync(),
            Pass::Verify => self.personality.repair(),
        };
        match synced {
            Ok(true) => served.changed.push(format!("{EXPORT}/{name}/ synced")),
            Ok(false) => {}
            Err(e) => {
                self.personality.remove()?;
                served.problems.push(format!(
                    "{EXPORT}/{name}/ is not at its pin and was removed: {}",
                    line(&e)
                ));
            }
        }
        Ok(())
    }

    /// Serves one task pin's personality export and prompts; returns the export's name and what changed. A folder
    /// `stamped` with its personality is served as it is; one an older co wrote unstamped is stamped from the pin's
    /// `build/roles.toml`; a new one, or one a verifying pass finds different, is written.
    fn serve_pin(
        &self,
        pin: &TaskPin,
        stamped: Option<Version>,
        pass: Pass,
    ) -> Result<(Sha, Vec<String>), PersonalityError> {
        let personality = match stamped {
            Some(personality) => personality,
            None => {
                let personality = pin.personality()?;
                match pass {
                    Pass::New if pin.written() => pin.stamp(&personality)?,
                    Pass::New => pin.write(&personality)?,
                    Pass::Verify if !pin.drift()?.is_empty() => {
                        pin.write(&personality)?
                    }
                    Pass::Verify => {}
                }
                personality
            }
        };
        let at = self
            .personality
            .of_pin(pin, personality.clone(), pass == Pass::New)?;
        let synced = match pass {
            Pass::New => at.sync()?,
            Pass::Verify => at.repair()?,
        };
        let changed = synced.then(|| {
            format!(
                "{EXPORT}/{}/ synced for task pin {}",
                personality.name,
                pin.short()
            )
        });
        Ok((personality.name, changed.into_iter().collect()))
    }

    /// Why the export, the task pins' files, or the agents differ from their pins, and which template co
    /// cannot fill in. It lays no card: a checkout with no export yet, such as a fresh worktree, has none that drifted.
    pub fn check(&self, catalog: &Catalog) -> Result<Vec<String>, PersonalityError> {
        self.personality.fetch()?;
        let mut problems = match self.personality.export.exists() {
            true => self.personality.drift()?,
            false => Vec::new(),
        };
        problems.extend(self.pin_drift()?);
        problems.extend(Templates::under(self.root).check());
        problems.extend(self.compose(catalog).drift(&self.personality.committed())?);
        Ok(problems)
    }

    /// The composer of this checkout's files.
    pub fn compose<'c>(&'c self, catalog: &'c Catalog) -> Compose<'c> {
        Compose {
            root: self.root,
            catalog,
        }
    }

    /// For each task pin kept here: its personality export and its prompts against their commits. Every pin's files
    /// are read in one git process, and each personality export is checked once, however many pins name it.
    fn pin_drift(&self) -> Result<Vec<String>, PersonalityError> {
        let resolved: Vec<(Sha, Vec<String>, Result<TaskPin, PersonalityError>)> =
            Checkout(self.root.to_path_buf())
                .kept()?
                .into_iter()
                .map(|(commit, tasks)| {
                    let pin = TaskPin::resolve(self.root, &commit, self.pin_state);
                    (commit, tasks, pin)
                })
                .collect();
        let pins: Vec<TaskPin> = resolved
            .iter()
            .filter_map(|(_, _, pin)| pin.as_ref().ok().cloned())
            .collect();
        let mut committed = TaskPin::committed(self.root, &pins)?.into_iter();
        // `check` already named this checkout's own export's drift.
        let mut exports = BTreeSet::from([self.personality.version.name.clone()]);
        let mut problems = Vec::new();
        for (commit, tasks, pin) in resolved {
            let drift = pin.and_then(|pin| {
                let files = committed.next().unwrap_or_else(|| {
                    Err(PersonalityError::NotACommit(commit.clone()))
                })?;
                let mut found = Vec::new();
                if exports.insert(files.personality.name.clone()) {
                    let texts = self.personality.of_pin(
                        &pin,
                        files.personality.clone(),
                        false,
                    )?;
                    found.extend(texts.drift()?);
                }
                found.extend(pin.drift_from(&files)?);
                Ok(found)
            });
            match drift {
                Ok(found) => problems.extend(found),
                Err(e) => problems.push(format!(
                    "task pin {} of {}: {}",
                    commit.as_str().short_sha(),
                    tasks.join(", "),
                    line(&e)
                )),
            }
        }
        Ok(problems)
    }

    /// SessionStart in the checkout at `root`: has `lay` lay what is missing, then checks the agent files. It never fails
    /// the session: its output reaches the model, so every problem is one line there. `url` is where the personality is
    /// fetched from, GitHub when none. With a pin and nothing new it starts no git; texts without a pin are read from the
    /// checkout's own commit, by one `git rev-parse` and one `git ls-tree` at each start.
    pub fn hook<E: fmt::Display>(
        root: &Path,
        pin_state: PinStates<'_>,
        url: Option<String>,
        lay: impl FnOnce(&Roles<'_>) -> Result<Served, E>,
    ) -> String {
        let loaded = Catalog::load(&Build::at(root.join("build")))
            .map_err(|e| line(&e))
            .and_then(|catalog| {
                Checkout(root.to_path_buf()).kept().map_err(|e| line(&e))?;
                let personality = Personality::new(root, catalog.texts.clone(), url)
                    .map_err(|e| line(&e))?;
                Ok((catalog, personality))
            });
        let (catalog, personality) = match loaded {
            Ok(loaded) => loaded,
            Err(e) => {
                return format!(
                    "co roles hook: {e}. Stop and tell the {}.\n",
                    called(MANAGER)
                )
            }
        };
        let roles = Roles {
            root,
            personality: &personality,
            pin_state,
        };
        let mut served = lay(&roles).unwrap_or_else(|e| Served {
            changed: Vec::new(),
            problems: vec![line(&e)],
        });
        match roles.compose(&catalog).drift(&personality) {
            Ok(drift) => served.problems.extend(drift),
            Err(e) => served.problems.push(line(&e)),
        }
        let mut out: String = served.changed.iter().map(|l| format!("{l}\n")).collect();
        if !served.problems.is_empty() {
            out += &format!(
                "co roles check: {}. Stop and tell the {}.\n",
                served.problems.join("; "),
                called(MANAGER)
            );
        }
        out
    }
}
