//! Files at a commit.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::github::graphql::Oid;

/// A commit, null for a ref GitHub cannot resolve, and what stands at each path asked of it, null where nothing does.
#[derive(Debug, Deserialize)]
pub(crate) struct FilesAt {
    pub(crate) commit: Option<Oid>,
    /// Each file by its name in the query, `f0` the first.
    #[serde(flatten)]
    pub(crate) files: BTreeMap<String, Option<BlobText>>,
}

/// A file's text, null for a folder and for a binary or too large file.
#[derive(Debug, Deserialize)]
pub(crate) struct BlobText {
    #[serde(default)]
    pub(crate) text: Option<String>,
}

impl FilesAt {
    /// Files per query: the answer holds their whole texts.
    pub(crate) const BATCH: usize = 50;

    /// The variable of each of `paths` at the ref `at`, and its value.
    pub(crate) fn fields(at: &str, paths: &[&str]) -> Vec<(String, String)> {
        let paths = paths.iter().enumerate();
        paths
            .map(|(i, path)| (format!("f{i}"), format!("{at}:{path}")))
            .collect()
    }

    /// The query for `count` files.
    pub(crate) fn query(count: usize) -> String {
        let variables: String = (0..count).map(|i| format!(", $f{i}: String!")).collect();
        let files: String = (0..count)
            .map(|i| format!(" f{i}: object(expression: $f{i}) {{ ... on Blob {{ text }} }}"))
            .collect();
        format!(
            "query Files($owner: String!, $name: String!, $ref: String!{variables}) {{ repository(owner: $owner, name: $name) \
             {{ commit: object(expression: $ref) {{ oid }}{files} }} }}"
        )
    }
}
