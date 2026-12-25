//! Why a merge is the owner's, as the owner reads it, who knows no key of the settings.

use co_core::{Critical, HeldBy};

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
            // The words written for a path say more than its rule.
            Critical::Path {
                path,
                reason: Some(reason),
                ..
            } => format!("It changes {path}: {reason}"),
            Critical::Path {
                path,
                why,
                reason: None,
            } => match why {
                HeldBy::Never => format!("It changes {path}, which always needs your yes."),
                HeldBy::Unnamed => format!("It changes {path}. Changes there merge only with your yes."),
                HeldBy::Guard => {
                    format!("It changes which checks run or who has to review ({path}). Only you may allow that.")
                }
                HeldBy::Asked { role, check } => format!(
                    "It changes {path}. No {} has said that this is {}, so it needs your yes.",
                    role.replace('-', " "),
                    check.replace('-', " ")
                ),
                HeldBy::Marked | HeldBy::Lines => {
                    format!("It changes a line of {path} that needs your yes, or GitHub doesn't show us every line.")
                }
            },
        }
    }
}
