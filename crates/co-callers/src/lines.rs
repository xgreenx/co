//! What a line of code, or the path of its file, tells by itself.

/// Whether the line that names an item makes it public.
pub(crate) fn is_public(line: &str) -> bool {
    line.trim_start().starts_with("pub ")
}

/// The folder of the crate that `file` belongs to; empty for one at the top of the repository.
pub(crate) fn crate_folder(file: &str) -> &str {
    match file.split_once("src/") {
        Some((folder, _)) if folder.is_empty() || folder.ends_with('/') => folder,
        _ => "",
    }
}

/// How far `line` is set in.
pub(crate) fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
