//! Why the listener hands a request to no one, and the status each reason answers. No reason carries text the
//! request sent: a log line names the reason, a header's name or a position, never a value.

use crate::request::RequestError;
use co_core::daemon::Unanswered;
use std::io::ErrorKind;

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
            Status::Accepted => {
                "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            Status::Unauthorized => {
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            Status::NotFound => {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            Status::Unavailable => {
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
        }
    }
}

/// Why a request was handed to no one.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refused {
    /// The request was not read whole.
    #[error(transparent)]
    Request(#[from] RequestError),
    /// Another method or path.
    #[error("not a POST to /github")]
    NotHook,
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
            Refused::Unanswered(_) | Refused::Request(RequestError::Busy(_)) => {
                Status::Unavailable
            }
            _ => Status::NotFound,
        }
    }

    /// The reason as [`Counts`](crate::hook::counts::Counts) names it, for one that anybody can cause; None for one
    /// that only a signed delivery reaches, which has a line of its own.
    pub(crate) fn counted(&self) -> Option<&'static str> {
        match self {
            Refused::Request(RequestError::Read(_)) => Some("not read"),
            Refused::Request(RequestError::Closed) => Some("closed early"),
            Refused::Request(RequestError::HeadTooLarge) => Some("head too large"),
            Refused::Request(RequestError::Malformed(_)) => Some("malformed head"),
            Refused::NotHook => Some("not a POST to /github"),
            Refused::Request(RequestError::Twice(_)) => Some("header given twice"),
            Refused::Request(RequestError::NotText(_)) => Some("header not text"),
            Refused::Request(RequestError::Chunked) => Some("chunked"),
            Refused::Request(RequestError::NoLength) => Some("no length"),
            Refused::Request(RequestError::TooLarge(_)) => Some("body too large"),
            Refused::Request(RequestError::Busy(_)) => Some("no room for the body"),
            Refused::Request(RequestError::Unwanted) => Some("a body not wanted"),
            Refused::Request(RequestError::Trailing) => Some("bytes past the body"),
            Refused::Unsigned => Some("unsigned"),
            Refused::Forged => Some("wrong signature"),
            Refused::NoEvent => Some("no event"),
            Refused::NoDelivery
            | Refused::Payload { .. }
            | Refused::Unanswered(_)
            | Refused::Request(RequestError::Kept(_)) => None,
        }
    }

    /// Whether GitHub may count it as a failed delivery that would be taken when sent again: the daemon or the room for
    /// the body was missing, or the time to read the request ran out.
    pub(crate) fn missed(&self) -> bool {
        match self {
            Refused::Unanswered(_) | Refused::Request(RequestError::Busy(_)) => true,
            Refused::Request(RequestError::Read(e)) => {
                matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
            }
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
