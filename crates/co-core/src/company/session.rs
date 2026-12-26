//! The variables of `env` under `[claude]`.

use std::sync::LazyLock;

use regex::Regex;
use thiserror::Error;

use crate::pattern;

static PROXY: LazyLock<Regex> =
    pattern!(r"^https?://(?:[A-Za-z0-9.-]+|\[[0-9A-Fa-f:]+\])(?::[0-9]{1,5})?/?$");
static HOSTS: LazyLock<Regex> = pattern!(r"^[A-Za-z0-9.*:/-]+(?:,[A-Za-z0-9.*:/-]+)*$");
static CERTIFICATE: LazyLock<Regex> = pattern!(r"^(?:~/|/)[A-Za-z0-9_ ./-]+$");
static PLACEHOLDER: LazyLock<Regex> = pattern!("^placeholder$");

/// Each variable that `env` may set, the form of its value, and that form in words. The token is a word that a proxy
/// puts the real one in place of: claude sends no call without one.
static TAKEN: [(&str, &LazyLock<Regex>, &str); 5] = [
    (
        "HTTPS_PROXY",
        &PROXY,
        "a proxy's address without a sign-in, such as http://127.0.0.1:8080",
    ),
    (
        "HTTP_PROXY",
        &PROXY,
        "a proxy's address without a sign-in, such as http://127.0.0.1:8080",
    ),
    ("NO_PROXY", &HOSTS, "hosts with commas between them"),
    (
        "NODE_EXTRA_CA_CERTS",
        &CERTIFICATE,
        "a file's path that starts with / or ~/",
    ),
    (
        "CLAUDE_CODE_OAUTH_TOKEN",
        &PLACEHOLDER,
        "the word placeholder and never a token",
    ),
];

/// Why `env` cannot set a variable. It names the variable and never the value.
#[derive(Debug, Error)]
pub enum NoVariable {
    /// It is none of a proxy's.
    #[error("`env` takes a proxy's variables alone, and {0} is none of them")]
    Name(String),
    /// Its value has the wrong form.
    #[error("the value of {0} in `env` is not {1}")]
    Value(String, &'static str),
}

/// Refuses `name` with `value` where `env` cannot set it.
pub(crate) fn admits(name: &str, value: &str) -> Result<(), NoVariable> {
    let Some((_, form, words)) = TAKEN.iter().find(|(taken, ..)| *taken == name) else {
        return Err(NoVariable::Name(name.to_owned()));
    };
    match form.is_match(value) {
        true => Ok(()),
        false => Err(NoVariable::Value(name.to_owned(), words)),
    }
}
