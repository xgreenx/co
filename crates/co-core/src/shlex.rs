//! Shell words as Python's `shlex` reads them in POSIX mode with `whitespace_split`.

use std::iter::FusedIterator;
use std::str::Chars;

use thiserror::Error;

/// Why a text has no words: a quote or an escape still open at its end.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum LexError {
    /// A quote opened and never closed.
    #[error("No closing quotation")]
    NoClosingQuotation,
    /// A backslash as the last character.
    #[error("No escaped character")]
    NoEscapedCharacter,
}

/// What the lexer is reading: Python's `shlex.state`, where the escape remembers the state it returns to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Between,
    Word,
    Punctuation,
    Quote(char),
    Escape(Resume),
    End,
}

/// The state an escape returns to: a word, or the double quote it sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    Word,
    DoubleQuote,
}

/// The words of a text, one at a time: Python's `shlex.shlex(text, posix=True, punctuation_chars=…)` with
/// `whitespace_split` set and no comment characters.
#[derive(Clone, Debug)]
pub struct Lexer<'a> {
    chars: Chars<'a>,
    pushback: Option<char>,
    whitespace: &'a str,
    punctuation: &'a str,
    state: State,
}

impl<'a> Lexer<'a> {
    /// `shlex.split(text)`'s reading: words split at spaces, tabs and line ends, no punctuation, no comments.
    pub fn split(text: &'a str) -> Lexer<'a> {
        Lexer::punctuated(text, "", " \t\r\n")
    }

    /// Words split at `whitespace`, with each run of `punctuation` characters a word of its own.
    pub fn punctuated(text: &'a str, punctuation: &'a str, whitespace: &'a str) -> Lexer<'a> {
        Lexer {
            chars: text.chars(),
            pushback: None,
            whitespace,
            punctuation,
            state: State::Between,
        }
    }

    fn next_char(&mut self) -> Option<char> {
        self.pushback.take().or_else(|| self.chars.next())
    }

    /// The next word, None at the end: Python's `shlex.read_token`. An error ends the text, so it comes once.
    fn word(&mut self) -> Result<Option<String>, LexError> {
        let mut token = String::new();
        let mut quoted = false;
        loop {
            if self.state == State::End {
                break;
            }
            let next = self.next_char();
            match (self.state, next) {
                (State::End, _) => break,
                (State::Between, None) | (State::Word | State::Punctuation, None) => {
                    self.state = State::End;
                    break;
                }
                (State::Between, Some(c)) if self.whitespace.contains(c) => {
                    if !token.is_empty() || quoted {
                        break;
                    }
                }
                (State::Between, Some('\\')) => self.state = State::Escape(Resume::Word),
                (State::Between, Some(c)) if self.punctuation.contains(c) => {
                    token.push(c);
                    self.state = State::Punctuation;
                }
                (State::Between, Some(c @ ('\'' | '"'))) => self.state = State::Quote(c),
                (State::Between, Some(c)) => {
                    token.push(c);
                    self.state = State::Word;
                }
                (State::Quote(_), None) => {
                    self.state = State::End;
                    return Err(LexError::NoClosingQuotation);
                }
                (State::Quote(q), Some(c)) => {
                    quoted = true;
                    match c {
                        _ if c == q => self.state = State::Word,
                        '\\' if q == '"' => self.state = State::Escape(Resume::DoubleQuote),
                        _ => token.push(c),
                    }
                }
                (State::Escape(_), None) => {
                    self.state = State::End;
                    return Err(LexError::NoEscapedCharacter);
                }
                (State::Escape(resume), Some(c)) => {
                    // Inside double quotes only the quote and the backslash itself are escaped.
                    if resume == Resume::DoubleQuote && c != '\\' && c != '"' {
                        token.push('\\');
                    }
                    token.push(c);
                    self.state = match resume {
                        Resume::Word => State::Word,
                        Resume::DoubleQuote => State::Quote('"'),
                    };
                }
                (State::Word | State::Punctuation, Some(c)) if self.whitespace.contains(c) => {
                    self.state = State::Between;
                    if !token.is_empty() || quoted {
                        break;
                    }
                }
                (State::Punctuation, Some(c)) => {
                    if self.punctuation.contains(c) {
                        token.push(c);
                    } else {
                        self.pushback = Some(c);
                        self.state = State::Between;
                        break;
                    }
                }
                (State::Word, Some(c @ ('\'' | '"'))) => self.state = State::Quote(c),
                (State::Word, Some('\\')) => self.state = State::Escape(Resume::Word),
                (State::Word, Some(c)) if !self.punctuation.contains(c) => token.push(c),
                (State::Word, Some(c)) => {
                    self.pushback = Some(c);
                    self.state = State::Between;
                    if !token.is_empty() || quoted {
                        break;
                    }
                }
            }
        }
        Ok((quoted || !token.is_empty()).then_some(token))
    }
}

impl Iterator for Lexer<'_> {
    type Item = Result<String, LexError>;

    fn next(&mut self) -> Option<Result<String, LexError>> {
        self.word().transpose()
    }
}

/// After its last word, or its one error, the lexer gives None for good.
impl FusedIterator for Lexer<'_> {}
