//! What a line of code, or the path of its file, tells by itself.

/// Whether the line that names an item makes it public.
pub(crate) fn is_public(line: &str) -> bool {
    line.trim_start().starts_with("pub ")
}

/// How far `line` is set in.
pub(crate) fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
