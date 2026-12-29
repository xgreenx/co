//! The language of a file's code, by the ending of its name.

use std::{
    ffi::OsStr,
    path::Path,
};

/// Each language with the endings of its files. Texts, settings, pictures and lock files are no code.
const LANGUAGES: [(&str, &[&str]); 27] = [
    ("C", &["c", "h"]),
    ("C#", &["cs"]),
    ("C++", &["cc", "cpp", "cxx", "hpp"]),
    ("Cairo", &["cairo"]),
    ("Circom", &["circom"]),
    ("Go", &["go"]),
    ("Java", &["java"]),
    ("JavaScript", &["cjs", "js", "jsx", "mjs"]),
    ("Kotlin", &["kt"]),
    ("Lua", &["lua"]),
    ("Move", &["move"]),
    ("Noir", &["nr"]),
    ("PHP", &["php"]),
    ("Perl", &["pl"]),
    ("ProVerif", &["pv"]),
    ("Python", &["py"]),
    ("Quint", &["qnt"]),
    ("Ruby", &["rb"]),
    ("Rust", &["rs"]),
    ("SQL", &["sql"]),
    ("Scala", &["scala"]),
    ("Shell", &["bash", "sh", "zsh"]),
    ("Solidity", &["sol"]),
    ("Swift", &["swift"]),
    ("Tamarin", &["spthy"]),
    ("TypeScript", &["cts", "mts", "ts", "tsx"]),
    ("Vyper", &["vy"]),
];

/// The path of a file in its repository.
pub trait CodePath {
    /// The language of its code; none for a file that is known to hold none.
    fn code_language(&self) -> Option<&'static str>;
}

impl CodePath for str {
    fn code_language(&self) -> Option<&'static str> {
        let ending = Path::new(self).extension().and_then(OsStr::to_str)?;
        LANGUAGES
            .iter()
            .find(|(_, endings)| endings.contains(&ending))
            .map(|(language, _)| *language)
    }
}
