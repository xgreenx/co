//! Why a merge is the owner's, as the owner reads it, who knows no key of the settings.

use co_core::{
    Critical,
    HeldBy,
    LeftToManager,
};

/// A reason in the owner's words. Members read the same reason as its `Display`, which names the rule.
pub trait Plain {
    /// It as whole sentences.
    fn plain(&self) -> String;
}

impl Plain for Critical {
    fn plain(&self) -> String {
        match self {
            Critical::Unlisted => {
                "It changes so many files that GitHub doesn't list them all, so we can't tell whether it needs you."
                    .to_owned()
            }
            Critical::UnknownKey(_) | Critical::UnknownImportance(_) => {
                "Our settings have a mistake, so every merge asks you until it is mended.".to_owned()
            }
            Critical::Task(task) => format!("{task} asks you about every pull request."),
            Critical::Handed(why) => format!("The manager asks you about it: {why}"),
            Critical::Path { path, why, reason } => {
                let what = reason.as_ref().map(|reason| format!(": {reason}")).unwrap_or_default();
                format!("It changes {path}{what}. {}", why.plain())
            }
        }
    }
}

impl Plain for LeftToManager {
    fn plain(&self) -> String {
        let LeftToManager { path, reason } = self;
        let what = reason
            .as_ref()
            .map(|reason| format!(": {reason}"))
            .unwrap_or_default();
        format!("It changes {path}{what}. Such a merge is the manager's to judge.")
    }
}

impl Plain for HeldBy {
    fn plain(&self) -> String {
        match self {
            HeldBy::Never => "That always needs your yes.".to_owned(),
            HeldBy::Unnamed => "Changes there merge only with your yes.".to_owned(),
            HeldBy::Guard => {
                "That decides which checks run or who has to review, and only you may allow it.".to_owned()
            }
            HeldBy::Asked { role, check } => format!(
                "No {} has said that this is {}, so it needs your yes.",
                role.replace('-', " "),
                check.replace('-', " ")
            ),
            HeldBy::Marked | HeldBy::Lines => {
                "A line of it needs your yes, or GitHub doesn't show us every line.".to_owned()
            }
        }
    }
}
