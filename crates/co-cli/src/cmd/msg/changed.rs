//! The settings files a merge line's pull request changes, each read before the change is on main.

use std::{
    fmt,
    path::PathBuf,
};

use co_core::{
    Build,
    OneLine as _,
    Repo,
};
use co_github::{
    Ancestry as _,
    FileDiff,
};
use co_roles::knowledge::Checkout;

use crate::cmd::settings::Setting;

/// The folder a merge line is sent from, beside the company's own checkout.
pub struct MergeFolder {
    /// The folder.
    pub folder: Checkout,
    /// The company's checkout.
    pub company: Checkout,
}

impl MergeFolder {
    /// Whether `repo` is the company's own, whose `build/` holds the settings.
    pub(crate) fn owns(&self, repo: &Repo) -> bool {
        self.company
            .origin()
            .is_some_and(|own| repo.as_str().eq_ignore_ascii_case(&own))
    }

    /// The settings among `files` that do not read as they stand at `sha`.
    pub(crate) fn unread(&self, files: &[FileDiff], sha: &str) -> Vec<UnreadSetting> {
        let changed = |setting: &Setting| {
            let path = format!("build/{setting}");
            files
                .iter()
                .flat_map(FileDiff::paths)
                .any(|one| one == path)
        };
        let settings = Setting::ALL.into_iter().filter(changed);
        settings
            .filter_map(|setting| self.fault(setting, sha))
            .collect()
    }

    /// Why `setting` does not read as it stands at `sha`; none where it does.
    fn fault(&self, setting: Setting, sha: &str) -> Option<UnreadSetting> {
        let why = match self.build_at(setting, sha) {
            Some(build) => Why::Broken(setting.read(&build).err()?.to_string()),
            None => Why::Elsewhere,
        };
        Some(UnreadSetting { setting, why })
    }

    /// The `build/` of the sender's folder, where it holds `setting` as it stands at `sha`.
    fn build_at(&self, setting: Setting, sha: &str) -> Option<Build> {
        let file = format!(":/build/{setting}");
        let same =
            self.folder
                .ran(&["diff", "--quiet", "--end-of-options", sha, "--", &file]);
        let top = self.folder.ran(&["rev-parse", "--show-toplevel"]).ok()?;
        let top = PathBuf::from(String::from_utf8_lossy(&top.stdout).trim());
        same.is_ok_and(|done| done.succeeded())
            .then(|| Build::at(top.join("build")))
    }
}

/// A settings file that nobody has seen read as the pull request leaves it.
pub(crate) struct UnreadSetting {
    setting: Setting,
    why: Why,
}

/// Why it was not.
enum Why {
    /// This program refuses it, with these words.
    Broken(String),
    /// The sender's folder holds another version of it.
    Elsewhere,
}

impl fmt::Display for UnreadSetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let UnreadSetting { setting, why } = self;
        match why {
            Why::Broken(why) => write!(
                f,
                "build/{setting} does not read with this co: {}",
                why.one_line()
            ),
            Why::Elsewhere => write!(
                f,
                "build/{setting} was not read: the sender's folder does not hold it as it is at this head"
            ),
        }
    }
}
