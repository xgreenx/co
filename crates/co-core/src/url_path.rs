//! A path as an address carries it.

use std::fmt;

use percent_encoding::{
    AsciiSet,
    NON_ALPHANUMERIC,
    utf8_percent_encode,
};

/// Every ASCII character but letters, digits, `/` and `-._~`.
const PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Every ASCII character but letters, digits and `-._~`.
const WORD: &AsciiSet = &PATH.add(b'/');

/// A branch, a tag or a path, printed percent-encoded, its `/` as they are.
#[derive(Clone, Copy, Debug)]
pub struct UrlPath<'a>(pub &'a str);

impl fmt::Display for UrlPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        utf8_percent_encode(self.0, PATH).fmt(f)
    }
}

/// One value of a query, a form or a route, printed percent-encoded, its `/` too.
#[derive(Clone, Copy, Debug)]
pub struct UrlWord<'a>(pub &'a str);

impl fmt::Display for UrlWord<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        utf8_percent_encode(self.0, WORD).fmt(f)
    }
}
