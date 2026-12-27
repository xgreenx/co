//! What the server answers.

use std::{
    fmt,
    sync::Arc,
};

use co_core::Sha;
use co_messages::files::{
    Stored,
    StoredAs as _,
};
use serde::Serialize;

use crate::{
    body::Body,
    question::{
        NoAnswer,
        json,
    },
    web_page::File,
};

/// What a page of this site may do: it loads from this server alone, draws the pictures it fetched itself, and stands in
/// no frame.
const PAGE: &str = "\
default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src blob:; base-uri 'none'; \
form-action 'none'; frame-ancestors 'none'";

/// What a file of the owner's may do where a browser shows it: nothing, and not as this site.
const SENT: &str = "sandbox; default-src 'none'; frame-ancestors 'none'";

/// How a browser may keep an answer: not at all. The page's own memory may, by the answer's tag.
const UNKEPT: &str = "Cache-Control: no-store\r\n";

/// The headers every answer carries besides.
const HEADERS: &str = "\
X-Content-Type-Options: nosniff\r\n\
Cross-Origin-Resource-Policy: same-origin\r\n\
Referrer-Policy: no-referrer\r\n\
Connection: close\r\n";

/// What the server tells the page of itself beside the daemon's answer: a header each.
#[derive(Default)]
pub(crate) struct Told {
    /// The sum of the page's files.
    pub page_sum: Option<String>,
    /// Whether no speech program is here, so that the page shows no microphone.
    pub speechless: bool,
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(sum) = &self.page_sum {
            write!(f, "Page-Sum: {sum}\r\n")?;
        }
        match self.speechless {
            true => f.write_str("Speech: none\r\n"),
            false => Ok(()),
        }
    }
}

/// One answer.
pub(crate) enum Answer {
    /// 200: a file of the page, in gzip where the browser takes it so.
    File { file: Arc<File>, gzip: bool },
    /// 304: the browser holds the file of the page that carries this tag.
    Same(Arc<File>),
    /// 200: the daemon's answer, as JSON, in gzip where the browser takes it so.
    Json {
        text: Arc<Body>,
        gzip: bool,
        /// Whether it carries its tag, by which a page asks for it again.
        tagged: bool,
        told: Told,
    },
    /// 304: the page holds the daemon's answer that carries this tag.
    SameJson { text: Arc<Body>, told: Told },
    /// 200: a step at the door, as JSON, and the cookies it sets.
    AtDoor { json: String, cookies: Vec<String> },
    /// 200: the commit whose page the server serves.
    Commit(Sha),
    /// 400 where the question does not fit its route, 502 where the daemon has no answer, 503 where too many wait, 507
    /// where no file has room; each with its reason.
    Without(NoAnswer),
    /// 204: a piece of the owner's sound or a list of faults taken, or a recording stopped.
    Taken,
    /// 400: a request that was not read whole, or carries a body.
    BadRequest,
    /// 403: a request that is not the owner's, from a browser that is not signed in, or from another site's page.
    Forbidden,
    /// 404: a path or a method that nothing here has.
    NotFound,
    /// 429: more lists of faults in a minute than are read.
    TooMany,
}

impl Answer {
    /// The answer to a step at the door, with the cookies it sets.
    pub(crate) fn at_door(step: &impl Serialize, cookies: Vec<String>) -> Answer {
        json(step).map_or_else(Answer::Without, |json| Answer::AtDoor { json, cookies })
    }

    /// What the page needs to press, or what became of what the owner sent, never packed.
    pub(crate) fn json(answer: &impl Serialize) -> Answer {
        json(answer).map_or_else(Answer::Without, |json| Answer::Json {
            text: Arc::new(Body::from(json.into_bytes())),
            gzip: false,
            tagged: false,
            told: Told::default(),
        })
    }

    /// The whole HTTP/1.1 answer.
    pub(crate) fn bytes(self) -> Vec<u8> {
        let mut more = String::new();
        let mut cache = UNKEPT.to_owned();
        let (status, kind, body) = match self {
            Answer::File { file, gzip } => {
                cache = file.cache();
                let packed = if gzip && file.kind.packs() {
                    file.body.gzip()
                } else {
                    None
                };
                more.extend(packed.map(|_| "Content-Encoding: gzip\r\n"));
                (
                    "200 OK",
                    file.kind.content_type(),
                    packed.unwrap_or(file.body.plain()).to_vec(),
                )
            }
            // It has no body, so it tells of none.
            Answer::Same(file) => {
                let cache = file.cache();
                return format!("HTTP/1.1 304 Not Modified\r\nContent-Security-Policy: {PAGE}\r\n{cache}{HEADERS}\r\n")
                    .into_bytes();
            }
            Answer::SameJson { text, told } => {
                let tag = text.tag();
                return format!(
                    "HTTP/1.1 304 Not Modified\r\nContent-Security-Policy: {PAGE}\r\n{UNKEPT}{HEADERS}ETag: {tag}\r\n{told}\r\n"
                )
                .into_bytes();
            }
            Answer::Json {
                text,
                gzip,
                tagged,
                told,
            } => {
                more.extend(tagged.then(|| format!("ETag: {}\r\n", text.tag())));
                more.push_str(&told.to_string());
                let packed = if gzip { text.gzip() } else { None };
                more.extend(packed.map(|_| "Content-Encoding: gzip\r\n"));
                (
                    "200 OK",
                    "application/json",
                    packed.unwrap_or(text.plain()).to_vec(),
                )
            }
            Answer::AtDoor { json, cookies } => {
                more.extend(cookies.iter().map(|set| format!("Set-Cookie: {set}\r\n")));
                ("200 OK", "application/json", json.into_bytes())
            }
            Answer::Commit(commit) => ("200 OK", "text/plain", commit.as_str().into()),
            Answer::Without(reason @ NoAnswer::Unfit) => (
                "400 Bad Request",
                "text/plain",
                reason.to_string().into_bytes(),
            ),
            Answer::Without(
                reason @ (NoAnswer::Refused
                | NoAnswer::Silent
                | NoAnswer::NotKept
                | NoAnswer::Unheard),
            ) => (
                "502 Bad Gateway",
                "text/plain",
                reason.to_string().into_bytes(),
            ),
            Answer::Without(reason @ (NoAnswer::Full | NoAnswer::Arriving)) => (
                "503 Service Unavailable",
                "text/plain",
                reason.to_string().into_bytes(),
            ),
            Answer::Without(reason @ NoAnswer::NoRoom) => (
                "507 Insufficient Storage",
                "text/plain",
                reason.to_string().into_bytes(),
            ),
            Answer::Taken => ("204 No Content", "text/plain", Vec::new()),
            Answer::BadRequest => ("400 Bad Request", "text/plain", Vec::new()),
            Answer::Forbidden => ("403 Forbidden", "text/plain", Vec::new()),
            Answer::NotFound => ("404 Not Found", "text/plain", Vec::new()),
            Answer::TooMany => ("429 Too Many Requests", "text/plain", Vec::new()),
        };
        let length = body.len();
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
             Content-Security-Policy: {PAGE}\r\n{cache}{HEADERS}{more}\r\n"
        );
        [head.into_bytes(), body].concat()
    }
}

impl File {
    /// How a browser may keep it: it asks for the file at each load, and gets it again only where it changed.
    fn cache(&self) -> String {
        self.kept_by().map_or_else(
            || UNKEPT.to_owned(),
            |tag| format!("Cache-Control: private, no-cache\r\nETag: {tag}\r\n"),
        )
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
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {size}\r\nContent-Security-Policy: {SENT}\r\n{UNKEPT}{HEADERS}{saved}\r\n",
        kind.content_type()
    )
    .into_bytes()
    }
}
