//! Whether a message's own words ask its reader for something.

use co_core::pattern;
use regex::Regex;
use std::sync::LazyLock;

/// Words that are not the writer's own: code, a quoted line or phrase, and a link without the punctuation after it.
static BORROWED: LazyLock<Regex> = pattern!(
    r#"(?m)(?s:```.*?```)|`[^`\n]*`|^\s*>.*$|"[^"\n]*"|“[^”\n]*”|https?://[^\s),;]*[^\s),;.?]"#
);

/// A sentence that ends in a question mark, a "please" anywhere, or a sentence that opens with an order to its reader,
/// after a joining word or a clause such as "when it merged," too, or words that leave the next step to its reader.
static ASKS: LazyLock<Regex> = pattern!(
    r"(?im)\?[*_)]*(?:\s|$)|\bplease\b|(?:^|[.!?:;][*_)]*\s)\W*(?:(?:and|so|then|but|also|now|first|next),?\s+)?(?:(?:if|when|once|after|before|as soon as)\s[^,.\n]*,\s+)?(?:(?:can|could|would|will) you|tell me|send me|let me know|say (?:so|if|whether|which))\b|\b(?:until your word|waits? for your yes|for you to decide)\b"
);

/// Whether `text` asks its reader for something in its writer's own words.
pub(crate) fn asks(text: &str) -> bool {
    ASKS.is_match(&BORROWED.replace_all(text, "x"))
}
