//! What a branch changes, as git tells it.

/// What the commits of a branch change since they left another.
#[derive(Debug, Default)]
pub(crate) struct Changed {
    /// The paths.
    pub(crate) files: Vec<String>,
    /// How many lines; none where git names no sum.
    pub(crate) lines: Option<u64>,
}

impl Changed {
    /// How git is asked for it, before [`Changed::since`].
    pub(crate) const ARGS: [&'static str; 4] =
        ["diff", "--raw", "--shortstat", "--no-ext-diff"];

    /// The commits of the branch that stands here since it left origin's `base`.
    pub(crate) fn since(base: &str) -> String {
        format!("origin/{base}...HEAD")
    }
}

impl From<&[String]> for Changed {
    fn from(told: &[String]) -> Changed {
        // `:100644 100644 1f2e3d4 5c6b7a8 M<tab>src/a.rs`, a renamed one with its new path last.
        let files = told.iter().filter(|line| line.starts_with(':'));
        let files = files.filter_map(|line| Some(line.rsplit_once('\t')?.1.to_owned()));
        // ` 2 files changed, 10 insertions(+), 3 deletions(-)` stands below them.
        let sum = told.last().filter(|line| line.starts_with(' '));
        let lines = sum.map(|sum| {
            let parts = sum.split(',').skip(1);
            let counts = parts.filter_map(|part| part.split_whitespace().next());
            counts.filter_map(|count| count.parse::<u64>().ok()).sum()
        });
        Changed {
            files: files.collect(),
            lines,
        }
    }
}
