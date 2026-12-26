//! Fixed patterns, built at their first use.

/// A lazily built [`regex::Regex`] of a fixed pattern, for a `static`; `pattern!(bytes …)` builds one over bytes. Clippy
/// refuses a literal that is no pattern; any other expression that is none panics at its first use.
#[macro_export]
macro_rules! pattern {
    (bytes $pattern:expr) => {
        ::std::sync::LazyLock::new(|| {
            $crate::regex::bytes::Regex::new($pattern).expect("a valid pattern")
        })
    };
    ($pattern:expr) => {
        ::std::sync::LazyLock::new(|| {
            $crate::regex::Regex::new($pattern).expect("a valid pattern")
        })
    };
}
