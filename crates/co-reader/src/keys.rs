//! Keys and passwords by their shape, found in a long text before anybody reads it, and the words that announce one.

use std::iter;
use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

/// A line's own marks: its indent, and those of a quote or a table.
const MARKS: [char; 5] = [' ', '\t', '\r', '>', '|'];
/// How many lines a key may be broken over.
const LINES: usize = 4;

/// A turn with one of these may stand beside a secret that has no shape of its own.
static WORDS: LazyLock<Regex> =
    pattern!(r"(?i)\b(?:passphrase|seed phrase|mnemonic|recovery code|one-time code|otp)\b");

/// A kind of a key.
struct Kind {
    name: &'static str,
    /// Its shape; what `counts` judges is the first group, or all of it where there is none.
    shape: LazyLock<Regex>,
    /// What the shape alone does not say.
    counts: fn(&str) -> bool,
}

const LOGIN: &str = "address with a password or key";

static KINDS: [Kind; 15] = [
    Kind {
        name: "GitHub token",
        shape: pattern!(r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_\w{50,})"),
        counts: any,
    },
    Kind {
        name: "Anthropic or OpenAI key",
        shape: pattern!(r"\bsk-[A-Za-z0-9_-]{32,}"),
        counts: with_digit,
    },
    Kind {
        name: "AWS key id",
        shape: pattern!(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        counts: any,
    },
    Kind {
        name: "Slack token",
        shape: pattern!(r"\bxox[abeoprs]-[\w-]{10,}"),
        counts: any,
    },
    Kind {
        name: "Google key",
        shape: pattern!(r"\bAIza[\w-]{35}\b"),
        counts: any,
    },
    Kind {
        name: "npm, crates.io or GitLab token",
        shape: pattern!(r"\b(?:npm_[A-Za-z0-9]{36}|cio[A-Za-z0-9]{32}|glpat-[\w-]{20,})"),
        counts: any,
    },
    Kind {
        name: "Telegram bot token",
        shape: pattern!(r"\b\d{8,10}:[A-Za-z0-9_-]{35}\b"),
        counts: any,
    },
    Kind {
        name: "signed token",
        shape: pattern!(r"\beyJ[\w-]{15,}\.eyJ[\w-]{15,}\.[\w-]{10,}"),
        counts: any,
    },
    Kind {
        name: "private key",
        shape: pattern!(
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?i:(?:private|secret|signing)[ _-]?key\W{1,12}(?:0x)?[0-9a-f]{64}\b)"
        ),
        counts: any,
    },
    Kind {
        name: LOGIN,
        shape: pattern!(r#"\b[A-Za-z][A-Za-z0-9+.-]{0,30}://[^\s/@:"'`]*:[^\s/"'`,<>*$][^\s/"'`,<>]{3,}@"#),
        counts: any,
    },
    Kind {
        name: LOGIN,
        shape: pattern!(r"\b[A-Za-z][A-Za-z0-9+.-]{0,30}://([\w.~%+-]{20,})@"),
        counts: with_digit,
    },
    Kind {
        name: LOGIN,
        shape: pattern!(r#"(?i)https?://[^\s"'`]*(?:/v[23]/[\w-]{28,}|[?&](?:api[_-]?key|token|secret)=[\w-]{12,})"#),
        counts: any,
    },
    Kind {
        name: "value named as a secret",
        shape: pattern!(
            r#"(?i)(?:password|passwd|secret|secret[_-]?access[_-]?key|api[_-]?key|access[_-]?token|auth[_-]?token)\b["'`]?\s*[:=]\s*["'`]?([\w+/.-]{20,})"#
        ),
        counts: with_digit_and_letter,
    },
    Kind {
        name: "SSH or PGP key",
        shape: pattern!(r"ssh-(?:rsa|ed25519) AAAA|BEGIN PGP"),
        counts: any,
    },
    Kind {
        name: "login with its password",
        shape: pattern!(r"\b[\w.+-]{2,}:[^\s:/@]{6,}@[\w.-]+"),
        counts: any,
    },
];

fn any(_: &str) -> bool {
    true
}

fn with_digit(found: &str) -> bool {
    found.contains(char::is_numeric)
}

fn with_digit_and_letter(found: &str) -> bool {
    with_digit(found) && found.contains(|c: char| c.is_ascii_alphabetic())
}

impl Kind {
    fn stands_in(&self, text: &str) -> bool {
        let mut from = 0;
        while let Some(found) = self.shape.captures_at(text, from) {
            let Some(whole) = found.get(0) else { return false };
            if (self.counts)(found.get(1).unwrap_or(whole).as_str()) {
                return true;
            }
            // Another may begin inside the one that does not count.
            let first = whole.as_str().chars().next().map_or(1, char::len_utf8);
            from = whole.start() + first;
        }
        false
    }
}

/// A key's shape in a text. It holds nothing of the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The kind of key.
    pub kind: &'static str,
    /// The line it stands in or begins in, from 1.
    pub line: usize,
}

impl Key {
    /// The first key in `text`: one within a line, else one broken over up to [`LINES`] of them.
    pub fn find(text: &str) -> Option<Key> {
        let of = |text: &str| KINDS.iter().find(|kind| kind.stands_in(text));
        let at = |(line, text): (usize, &str)| {
            let kind = of(text)?.name;
            Some(Key { kind, line: line + 1 })
        };
        let lines: Vec<&str> = text.split('\n').collect();
        if let Some(key) = lines.iter().copied().enumerate().find_map(at) {
            return Some(key);
        }
        let bare: Vec<&str> = lines.iter().map(|line| line.trim_matches(MARKS)).collect();
        // The last lines stand in windows shorter than the others.
        let ends = bare.iter().copied().chain(iter::repeat_n("", LINES - 1));
        let padded: Vec<&str> = ends.collect();
        let joined = padded.windows(LINES).map(<[&str]>::concat);
        joined
            .enumerate()
            .find_map(|(line, joined)| at((line, joined.as_str())))
    }

    /// Whether `text` holds a word that announces a secret.
    pub(crate) fn announced(text: &str) -> bool {
        WORDS.is_match(text)
    }
}
