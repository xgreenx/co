//! Shell words: a text split at whitespace, its quotes and escapes read as a POSIX shell reads them, with nothing
//! expanded.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

use std::{
    iter::FusedIterator,
    str::Chars,
};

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

/// What the lexer is reading; an escape remembers the state it returns to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Between,
    Word,
    Punctuation,
    Quote(char),
    Escape(Resume),
    Comment,
    End,
}

/// The state an escape returns to: a word, or the double quote it sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    Word,
    DoubleQuote,
}

/// The words of a text, one at a time; a `#` starts a comment for [`Lexer::commented`] alone.
#[derive(Clone, Debug)]
pub struct Lexer<'a> {
    chars: Chars<'a>,
    pushback: Option<char>,
    whitespace: &'a str,
    punctuation: &'a str,
    /// Whether it reads as Go's `google/shlex` does.
    commented: bool,
    state: State,
}

impl<'a> Lexer<'a> {
    /// Words split at spaces, tabs and line ends, no punctuation, no comments.
    pub fn split(text: &'a str) -> Lexer<'a> {
        Lexer::punctuated(text, "", " \t\r\n")
    }

    /// Words split at `whitespace`, with each run of `punctuation` characters a word of its own.
    pub fn punctuated(
        text: &'a str,
        punctuation: &'a str,
        whitespace: &'a str,
    ) -> Lexer<'a> {
        Lexer {
            chars: text.chars(),
            pushback: None,
            whitespace,
            punctuation,
            commented: false,
            state: State::Between,
        }
    }

    /// Words split as Go's `google/shlex` splits them: a `#` where a word may begin starts a comment to the line's end,
    /// and in double quotes a backslash goes before any character.
    pub fn commented(text: &'a str) -> Lexer<'a> {
        Lexer {
            commented: true,
            ..Lexer::split(text)
        }
    }

    fn next_char(&mut self) -> Option<char> {
        self.pushback.take().or_else(|| self.chars.next())
    }

    /// The next word, None at the end. An error ends the text, so it comes once.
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
                (State::Between, Some('#')) if self.commented => {
                    self.state = State::Comment
                }
                (State::Comment, None) => self.state = State::End,
                (State::Comment, Some('\n')) => self.state = State::Between,
                (State::Comment, Some(_)) => {}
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
                        '\\' if q == '"' => {
                            self.state = State::Escape(Resume::DoubleQuote)
                        }
                        _ => token.push(c),
                    }
                }
                (State::Escape(_), None) => {
                    self.state = State::End;
                    return Err(LexError::NoEscapedCharacter);
                }
                (State::Escape(resume), Some(c)) => {
                    // Inside double quotes a shell escapes only the quote and the backslash itself.
                    if !self.commented
                        && resume == Resume::DoubleQuote
                        && c != '\\'
                        && c != '"'
                    {
                        token.push('\\');
                    }
                    token.push(c);
                    self.state = match resume {
                        Resume::Word => State::Word,
                        Resume::DoubleQuote => State::Quote('"'),
                    };
                }
                (State::Word | State::Punctuation, Some(c))
                    if self.whitespace.contains(c) =>
                {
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
