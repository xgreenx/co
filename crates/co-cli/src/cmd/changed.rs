//! What a branch changes, as git tells it.

/// What the commits of a branch change since they left another.
#[derive(Debug, Default)]
pub(crate) struct Changed {
    /// The paths.
    pub(crate) files: Vec<String>,
    /// How many lines; none where nothing differs.
    pub(crate) lines: Option<u64>,
}

impl Changed {
    /// How git is asked for it, before [`Changed::since`].
    pub(crate) const ARGS: [&'static str; 5] =
        ["diff", "--raw", "--numstat", "-z", "--no-ext-diff"];

    /// The commits of the branch that stands here since it left origin's `base`.
    pub(crate) fn since(base: &str) -> String {
        format!("origin/{base}...HEAD")
    }
}

impl From<&str> for Changed {
    fn from(told: &str) -> Changed {
        // Each word ends with a zero byte: `:100644 100644 1f2e3d4 5c6b7a8 M` and its path, or for a renamed file `R100` and
        // both its paths; then `10<tab>3<tab>src/a.rs` for each, where a renamed one has its paths in two words more.
        let mut words = told.split_terminator('\0').peekable();
        let mut files = Vec::new();
        while let Some(about) = words.next_if(|word| word.starts_with(':')) {
            let kind = about.rsplit(' ').next().unwrap_or_default();
            let was = kind.starts_with(['R', 'C']).then(|| words.next()).flatten();
            files.extend(words.next().or(was).map(str::to_owned));
        }
        let mut lines = None;
        while let Some(counts) = words.next() {
            let mut counts = counts.splitn(3, '\t');
            // A file that is no text has `-` in place of each.
            let own = [counts.next(), counts.next()].into_iter().flatten();
            let own: u64 = own.filter_map(|count| count.parse::<u64>().ok()).sum();
            lines = Some(lines.unwrap_or(0) + own);
            if counts.next() == Some("") {
                words.nth(1);
            }
        }
        Changed { files, lines }
    }
}
