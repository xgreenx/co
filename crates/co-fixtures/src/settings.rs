//! The settings of the sample company, as a service holds them.

use co_core::{
    Build,
    Config,
    StaffLimits,
};
use co_store::settings::{
    Settings,
    SettingsSet,
};

/// Those of the compiled build, with `limits` in place of its own.
pub fn settings(limits: StaffLimits) -> Settings {
    let config = Config::load(&Build::compiled()).expect("the build's tables");
    configured(config, limits)
}

/// Those of the compiled build, with `config` and `limits` in place of its own.
pub fn configured(config: Config, limits: StaffLimits) -> Settings {
    let build = Build::compiled();
    Settings::from(SettingsSet {
        build,
        config,
        limits,
    })
}
