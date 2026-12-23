//! Why the listener hands a request to no one, and the status each reason answers. No reason carries text the
//! request sent: a log line names the reason, a header's name or a position, never a value.

use co_core::daemon::Unanswered;
use std::io::{self, ErrorKind};

/// The status line the listener answers, with an empty body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// 202: a signed delivery, handed to the daemon or known already.
    Accepted,
    /// 401: no signature, or one the secret did not make.
    Unauthorized,
    /// 404: anything that is not a signed GitHub delivery to `/github`.
    NotFound,
    /// 503: a signed delivery the daemon did not take, or a body the bodies being read left no room for; GitHub can
    /// deliver it again.
    Unavailable,
}

impl Status {
    /// The whole HTTP/1.1 answer.
    pub fn answer(self) -> &'static str {
        match self {
            Status::Accepted => "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Status::Unauthorized => "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Status::NotFound => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Status::Unavailable => "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        }
    }
}

/// Why a request was handed to no one.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refused {
    /// The connection failed or its deadline passed.
    #[error("the connection was not read: {0}")]
    Read(io::Error),
    /// The connection closed before a whole head.
    #[error("the connection closed before a whole head")]
    Closed,
    /// The head passed its size.
    #[error("a head too large")]
    HeadTooLarge,
    /// The head is no HTTP/1.1.
    #[error("a head that does not parse: {0}")]
    Malformed(httparse::Error),
    /// Another method or path.
    #[error("not a POST to /github")]
    NotHook,
    /// A header given twice.
    #[error("two {0} headers")]
    Twice(&'static str),
    /// A header that is not text.
    #[error("a {0} header that is not text")]
    NotText(&'static str),
    /// A chunked body.
    #[error("a chunked body")]
    Chunked,
    /// No length, or one that is no number.
    #[error("no content-length")]
    NoLength,
    /// A body over GitHub's 25 MB cap.
    #[error("a body of {0} bytes, over the cap")]
    TooLarge(usize),
    /// A body the bodies being read leave no room for.
    #[error("a body holding {0} bytes, past what the bodies being read leave")]
    Busy(usize),
    /// More bytes than the body's length.
    #[error("bytes past the body")]
    Trailing,
    /// No `X-Hub-Signature-256`, or one that does not parse.
    #[error("no signature")]
    Unsigned,
    /// A signature the secret did not make.
    #[error("a signature the secret did not make")]
    Forged,
    /// A signed delivery with no `X-GitHub-Event`.
    #[error("no x-github-event")]
    NoEvent,
    /// A signed delivery with no `X-GitHub-Delivery`, or one that is not a GUID.
    #[error("no x-github-delivery")]
    NoDelivery,
    /// A signed body that is not the JSON its kind sends.
    #[error("a body that does not parse, at line {line} column {column}")]
    Payload {
        /// The line serde stopped at.
        line: usize,
        /// The column serde stopped at.
        column: usize,
    },
    /// The daemon did not take a signed delivery.
    #[error("the daemon did not take it: {0}")]
    Unanswered(Unanswered),
}

impl Refused {
    /// The status the reason answers.
    pub(crate) fn status(&self) -> Status {
        match self {
            Refused::Unsigned | Refused::Forged => Status::Unauthorized,
            Refused::Unanswered(_) | Refused::Busy(_) => Status::Unavailable,
            _ => Status::NotFound,
        }
    }

    /// The reason as [`Counts`](crate::hook::counts::Counts) names it, for one that anybody can cause; None for one
    /// that only a signed delivery reaches, which has a line of its own.
    pub(crate) fn counted(&self) -> Option<&'static str> {
        match self {
            Refused::Read(_) => Some("not read"),
            Refused::Closed => Some("closed early"),
            Refused::HeadTooLarge => Some("head too large"),
            Refused::Malformed(_) => Some("malformed head"),
            Refused::NotHook => Some("not a POST to /github"),
            Refused::Twice(_) => Some("header given twice"),
            Refused::NotText(_) => Some("header not text"),
            Refused::Chunked => Some("chunked"),
            Refused::NoLength => Some("no length"),
            Refused::TooLarge(_) => Some("body too large"),
            Refused::Busy(_) => Some("no room for the body"),
            Refused::Trailing => Some("bytes past the body"),
            Refused::Unsigned => Some("unsigned"),
            Refused::Forged => Some("wrong signature"),
            Refused::NoEvent => Some("no event"),
            Refused::NoDelivery | Refused::Payload { .. } | Refused::Unanswered(_) => None,
        }
    }

    /// Whether GitHub may count it as a failed delivery that would be taken when sent again: the daemon or the room for
    /// the body was missing, or the time to read the request ran out.
    pub(crate) fn missed(&self) -> bool {
        match self {
            Refused::Unanswered(_) | Refused::Busy(_) => true,
            Refused::Read(e) => matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock),
            _ => false,
        }
    }
}

impl From<serde_json::Error> for Refused {
    /// Keeps where the parse stopped, never serde's message, which can quote the body.
    fn from(e: serde_json::Error) -> Refused {
        Refused::Payload {
            line: e.line(),
            column: e.column(),
        }
    }
}
