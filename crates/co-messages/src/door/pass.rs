//! What a browser shows, holds and is called at the door.

use std::fmt;
use std::fs::File;
use std::io::{self, Read as _};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Where the random bytes come from.
pub(crate) const RANDOM: &str = "/dev/urandom";

/// The system's random bytes.
pub(crate) trait Random: Sized {
    fn random() -> io::Result<Self>;
}

impl<const N: usize> Random for [u8; N] {
    fn random() -> io::Result<Self> {
        let mut bytes = [0; N];
        File::open(RANDOM)?.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// What only its browser holds. It prints as no more than its kind, so no log keeps one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pass(String);

/// A text that is no pass; it does not repeat the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("not a pass: 64 digits of 0 to 9 and a to f")]
pub struct NotAPass;

impl Pass {
    /// How many hex digits it has.
    const DIGITS: usize = 64;

    /// A new one, of 256 random bits.
    pub(crate) fn draw() -> io::Result<Pass> {
        Ok(Pass(hex::encode(<[u8; Pass::DIGITS / 2]>::random()?)))
    }

    /// The pass its browser looks with once it is let in.
    pub(crate) fn to_look(&self, salt: &Salt) -> Pass {
        self.made_for("look", salt)
    }

    /// The pass its browser presses with once it is let in.
    pub(crate) fn to_press(&self, salt: &Salt) -> Pass {
        self.made_for("press", salt)
    }

    /// Another pass, which tells nothing of this one or of one made for something else, and which nobody makes without
    /// `salt`.
    fn made_for(&self, what: &str, salt: &Salt) -> Pass {
        Pass(hex::encode(Sha256::digest(format!(
            "co door {what} {} {}",
            self.0, salt.0
        ))))
    }

    /// What is kept of it.
    pub(crate) fn digest(&self) -> PassDigest {
        PassDigest(hex::encode(Sha256::digest(format!("co door kept {}", self.0))))
    }
}

impl fmt::Debug for Pass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pass(..)")
    }
}

impl TryFrom<String> for Pass {
    type Error = NotAPass;

    fn try_from(text: String) -> Result<Pass, NotAPass> {
        let hex = text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        match hex && text.len() == Pass::DIGITS {
            true => Ok(Pass(text)),
            false => Err(NotAPass),
        }
    }
}

impl From<Pass> for String {
    fn from(pass: Pass) -> String {
        pass.0
    }
}

/// The daemon's own part of the two passes that come from a knock's. Once it is dropped, the knock's pass gives neither.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Salt(String);

impl Salt {
    /// A new one, of 256 random bits.
    pub(crate) fn draw() -> io::Result<Salt> {
        Ok(Salt(hex::encode(<[u8; 32]>::random()?)))
    }
}

impl fmt::Debug for Salt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Salt(..)")
    }
}

/// The digest of a pass, by which the daemon knows it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PassDigest(String);

/// The code a browser shows and the owner types: eight characters, none of which looks like another, written
/// `K7P4-Q2MX`. It reads back in small letters and without its dash too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntryCode(String);

/// A text that is no code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("not a code: eight letters and digits, as K7P4-Q2MX")]
pub struct NotAnEntryCode;

impl EntryCode {
    /// No `0`, `1`, `I`, `L`, `O` or `U`.
    const LETTERS: &'static [u8; 30] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";
    /// How many it has.
    const LONG: usize = 8;

    /// A new one.
    pub(crate) fn draw() -> io::Result<EntryCode> {
        let mut code = String::new();
        // The bytes past the last whole round of the letters are left out, so that each letter is drawn as often.
        let even = u8::MAX - u8::MAX % Self::LETTERS.len() as u8;
        while code.len() < Self::LONG {
            let [byte] = <[u8; 1]>::random()?;
            if byte < even {
                code.push(char::from(Self::LETTERS[usize::from(byte) % Self::LETTERS.len()]));
            }
        }
        Ok(EntryCode(code))
    }

    /// Whether it stands in `text` as a word of its own.
    pub(crate) fn stands_in(&self, text: &str) -> bool {
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .any(|word| word.parse::<EntryCode>().as_ref() == Ok(self))
    }
}

impl fmt::Display for EntryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (first, last) = self.0.split_at(Self::LONG / 2);
        write!(f, "{first}-{last}")
    }
}

impl FromStr for EntryCode {
    type Err = NotAnEntryCode;

    fn from_str(text: &str) -> Result<EntryCode, NotAnEntryCode> {
        let code = match text.split_once('-') {
            Some((first, last)) if first.len() == Self::LONG / 2 => format!("{first}{last}"),
            Some(_) => return Err(NotAnEntryCode),
            None => text.to_owned(),
        };
        let code = code.to_ascii_uppercase();
        match code.len() == Self::LONG && code.bytes().all(|b| Self::LETTERS.contains(&b)) {
            true => Ok(EntryCode(code)),
            false => Err(NotAnEntryCode),
        }
    }
}

impl TryFrom<String> for EntryCode {
    type Error = NotAnEntryCode;

    fn try_from(text: String) -> Result<EntryCode, NotAnEntryCode> {
        text.parse()
    }
}

impl From<EntryCode> for String {
    fn from(code: EntryCode) -> String {
        code.to_string()
    }
}

/// A browser's name, or what it or the network says of it: up to 60 plain characters, so that it steers no terminal and
/// reads as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BrowserLabel(String);

/// A text that names no browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error(
    "not a browser's name: 1 to {} plain characters, with no space at an end",
    BrowserLabel::LONGEST
)]
pub struct NotABrowserLabel;

impl BrowserLabel {
    /// The most characters it has.
    const LONGEST: usize = 60;
}

impl fmt::Display for BrowserLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for BrowserLabel {
    type Err = NotABrowserLabel;

    fn from_str(text: &str) -> Result<BrowserLabel, NotABrowserLabel> {
        let plain = text.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
        match plain && text.trim() == text && (1..=Self::LONGEST).contains(&text.len()) {
            true => Ok(BrowserLabel(text.to_owned())),
            false => Err(NotABrowserLabel),
        }
    }
}

impl TryFrom<String> for BrowserLabel {
    type Error = NotABrowserLabel;

    fn try_from(text: String) -> Result<BrowserLabel, NotABrowserLabel> {
        text.parse()
    }
}

impl From<BrowserLabel> for String {
    fn from(label: BrowserLabel) -> String {
        label.0
    }
}
