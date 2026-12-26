//! The settings that a running service takes anew: one set, read and checked whole.

use std::sync::{Arc, RwLock};

use co_core::{Build, Config, ConfigError, SET_FILES, StaffLimits, Whole as _};

/// One set of the settings, all as they stood together.
#[derive(Debug)]
pub struct SettingsSet {
    /// The build folder, with the texts of this set in place of the files.
    pub build: Build,
    /// The routing, the approvals and the roles.
    pub config: Config,
    /// What the members never take.
    pub limits: StaffLimits,
}

impl SettingsSet {
    /// The set in `build` as it stands.
    pub fn of(build: &Build) -> Result<SettingsSet, ConfigError> {
        let build = build.pinning(&SET_FILES)?;
        Ok(SettingsSet {
            config: Config::load(&build)?,
            limits: build.limits()?,
            build,
        })
    }
}

impl From<SettingsSet> for Settings {
    fn from(set: SettingsSet) -> Settings {
        Settings(Arc::new(RwLock::new(Arc::new(set))))
    }
}

/// The set that a service goes by, shared by its parts: a clone gives the same one. A part asks once at the start of a
/// turn and goes by that answer to its end, so no judgement mixes two sets.
#[derive(Clone, Debug)]
pub struct Settings(Arc<RwLock<Arc<SettingsSet>>>);

impl Settings {
    /// The set in `build`, for a service that starts.
    pub fn of(build: &Build) -> Result<Settings, ConfigError> {
        SettingsSet::of(build).map(Settings::from)
    }

    /// The set that counts now.
    pub fn now(&self) -> Arc<SettingsSet> {
        Arc::clone(&self.0.read().whole())
    }

    /// Takes the set in `build` in place of the one that counts. Where a file does not read, or the files do not go
    /// together, the one before counts on.
    pub fn take(&self, build: &Build) -> Result<(), ConfigError> {
        let taken = Arc::new(SettingsSet::of(build)?);
        *self.0.write().whole() = taken;
        Ok(())
    }
}
