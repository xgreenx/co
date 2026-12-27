//! The paths a PR changes.

use serde::Deserialize;

use crate::github::graphql::Fragment;

/// One PR of `paths.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct PathsRaw {
    /// Null where GitHub counts no files.
    files: Option<Files>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Files {
    nodes: Vec<File>,
    page_info: Page,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    has_next_page: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    change_type: Kind,
}

/// How a file changed.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Kind {
    Added,
    Changed,
    Deleted,
    Modified,
    /// A rename or a copy, whose old path is not named.
    #[serde(other)]
    Moved,
}

impl Fragment for PathsRaw {
    const NAME: &'static str = "Paths";
    const TEXT: &'static str = include_str!("../../../graphql/paths.graphql");
    const BATCH: usize = 50;
}

impl From<PathsRaw> for Option<Vec<String>> {
    fn from(raw: PathsRaw) -> Self {
        let files = raw.files.filter(|files| {
            !files.page_info.has_next_page
                && files
                    .nodes
                    .iter()
                    .all(|file| file.change_type != Kind::Moved)
        })?;
        Some(files.nodes.into_iter().map(|file| file.path).collect())
    }
}
