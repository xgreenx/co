//! What the server answers.

use crate::files::File;

/// The headers every answer carries. The page loads from this server alone, stands in no frame, and stays in no cache.
const HEADERS: &str = "\
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; \
form-action 'none'; frame-ancestors 'none'\r\n\
Cache-Control: no-store\r\n\
X-Content-Type-Options: nosniff\r\n\
Cross-Origin-Resource-Policy: same-origin\r\n\
Referrer-Policy: no-referrer\r\n\
Connection: close\r\n";

/// One answer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Answer {
    /// 200: a file of the page.
    File(&'static File),
    /// 400: a request that was not read whole, or carries a body.
    BadRequest,
    /// 404: anything but a `GET` of a file.
    NotFound,
}

impl Answer {
    /// The whole HTTP/1.1 answer.
    pub(crate) fn bytes(self) -> Vec<u8> {
        let (status, kind, text) = match self {
            Answer::File(file) => ("200 OK", file.kind.content_type(), file.text),
            Answer::BadRequest => ("400 Bad Request", "text/plain", ""),
            Answer::NotFound => ("404 Not Found", "text/plain", ""),
        };
        let length = text.len();
        format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n{HEADERS}\r\n{text}")
            .into_bytes()
    }
}
