//! What the server answers.

use std::sync::Arc;

use co_core::Sha;
use co_messages::files::{Stored, StoredAs as _};
use serde::Serialize;

use crate::question::{NoAnswer, json};
use crate::text::Text;
use crate::web_page::File;

/// What a page of this site may do: it loads from this server alone, draws the pictures it fetched itself, and stands in
/// no frame.
const PAGE: &str = "\
default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src blob:; base-uri 'none'; \
form-action 'none'; frame-ancestors 'none'";

/// What a file of the owner's may do where a browser shows it: nothing, and not as this site.
const SENT: &str = "sandbox; default-src 'none'; frame-ancestors 'none'";

/// The headers every answer carries besides. Nothing stays in a cache.
const HEADERS: &str = "\
Cache-Control: no-store\r\n\
X-Content-Type-Options: nosniff\r\n\
Cross-Origin-Resource-Policy: same-origin\r\n\
Referrer-Policy: no-referrer\r\n\
Connection: close\r\n";

/// One answer.
pub(crate) enum Answer {
    /// 200: a file of the page.
    File(Arc<File>),
    /// 200: the daemon's answer, as JSON, in gzip where the browser takes it so, with the sum of the page's files.
    Json {
        text: Arc<Text>,
        gzip: bool,
        page_sum: Option<String>,
    },
    /// 200: a step at the door, as JSON, and the cookies it sets.
    AtDoor { json: String, cookies: Vec<String> },
    /// 200: the commit whose page the server serves.
    Commit(Sha),
    /// 400 where the question does not fit its route, 502 where the daemon has no answer, 503 where too many wait, 507
    /// where no file has room; each with its reason.
    Without(NoAnswer),
    /// 204: a piece of the owner's sound taken, or a recording stopped.
    Taken,
    /// 400: a request that was not read whole, or carries a body.
    BadRequest,
    /// 403: a request that is not the owner's, from a browser that is not signed in, or from another site's page.
    Forbidden,
    /// 404: a path or a method that nothing here has.
    NotFound,
}

impl Answer {
    /// The answer to a step at the door, with the cookies it sets.
    pub(crate) fn at_door(step: &impl Serialize, cookies: Vec<String>) -> Answer {
        json(step).map_or_else(Answer::Without, |json| Answer::AtDoor { json, cookies })
    }

    /// What the page needs to press, or what became of what the owner sent, never packed.
    pub(crate) fn json(answer: &impl Serialize) -> Answer {
        json(answer).map_or_else(Answer::Without, |json| Answer::Json {
            text: Arc::new(Text::from(json)),
            gzip: false,
            page_sum: None,
        })
    }

    /// The whole HTTP/1.1 answer.
    pub(crate) fn bytes(self) -> Vec<u8> {
        let mut more = String::new();
        let (status, kind, body) = match self {
            Answer::File(file) => ("200 OK", file.kind.content_type(), file.body.clone()),
            Answer::Json { text, gzip, page_sum } => {
                more.extend(page_sum.map(|sum| format!("Page-Sum: {sum}\r\n")));
                let packed = if gzip { text.gzip() } else { None };
                more.extend(packed.map(|_| "Content-Encoding: gzip\r\n"));
                (
                    "200 OK",
                    "application/json",
                    packed.unwrap_or(text.json().as_bytes()).to_vec(),
                )
            }
            Answer::AtDoor { json, cookies } => {
                more.extend(cookies.iter().map(|set| format!("Set-Cookie: {set}\r\n")));
                ("200 OK", "application/json", json.into_bytes())
            }
            Answer::Commit(commit) => ("200 OK", "text/plain", commit.as_str().into()),
            Answer::Without(reason @ NoAnswer::Unfit) => {
                ("400 Bad Request", "text/plain", reason.to_string().into_bytes())
            }
            Answer::Without(
                reason @ (NoAnswer::Refused | NoAnswer::Silent | NoAnswer::NotKept | NoAnswer::Unheard),
            ) => ("502 Bad Gateway", "text/plain", reason.to_string().into_bytes()),
            Answer::Without(reason @ (NoAnswer::Full | NoAnswer::Arriving)) => {
                ("503 Service Unavailable", "text/plain", reason.to_string().into_bytes())
            }
            Answer::Without(reason @ NoAnswer::NoRoom) => (
                "507 Insufficient Storage",
                "text/plain",
                reason.to_string().into_bytes(),
            ),
            Answer::Taken => ("204 No Content", "text/plain", Vec::new()),
            Answer::BadRequest => ("400 Bad Request", "text/plain", Vec::new()),
            Answer::Forbidden => ("403 Forbidden", "text/plain", Vec::new()),
            Answer::NotFound => ("404 Not Found", "text/plain", Vec::new()),
        };
        let length = body.len();
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
             Content-Security-Policy: {PAGE}\r\n{HEADERS}{more}\r\n"
        );
        [head.into_bytes(), body].concat()
    }
}

/// A file of the owner's as an answer.
pub(crate) trait Answers {
    /// The head of the answer. Its type is the kind the daemon found, never a name's.
    fn head(&self) -> Vec<u8>;
}

impl Answers for Stored {
    fn head(&self) -> Vec<u8> {
        let Stored { kind, size, .. } = self;
        let saved = match kind.shows() {
            true => "",
            false => "Content-Disposition: attachment\r\n",
        };
        format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {size}\r\nContent-Security-Policy: {SENT}\r\n{HEADERS}{saved}\r\n",
        kind.content_type()
    )
    .into_bytes()
    }
}
