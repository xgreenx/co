//! What the server answers.

use crate::files::File;
use crate::question::NoAnswer;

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
#[derive(Debug)]
pub(crate) enum Answer {
    /// 200: a file of the page.
    File(&'static File),
    /// 200: the daemon's answer, as JSON.
    Json(String),
    /// 400 where the question does not fit its route, 502 where the daemon has no answer, 503 where too many pages wait;
    /// each with its reason.
    Without(NoAnswer),
    /// 400: a request that was not read whole, or carries a body.
    BadRequest,
    /// 403: a request to another host than the page's, or a question from another site's page.
    Forbidden,
    /// 404: anything but a `GET` of a file or of a route on the list.
    NotFound,
}

impl Answer {
    /// The whole HTTP/1.1 answer.
    pub(crate) fn bytes(self) -> Vec<u8> {
        let (status, kind, text) = match self {
            Answer::File(file) => ("200 OK", file.kind.content_type(), file.text.to_owned()),
            Answer::Json(json) => ("200 OK", "application/json", json),
            Answer::Without(reason @ NoAnswer::Unfit) => ("400 Bad Request", "text/plain", reason.to_string()),
            Answer::Without(reason @ (NoAnswer::Refused | NoAnswer::Silent)) => {
                ("502 Bad Gateway", "text/plain", reason.to_string())
            }
            Answer::Without(reason @ NoAnswer::Full) => ("503 Service Unavailable", "text/plain", reason.to_string()),
            Answer::BadRequest => ("400 Bad Request", "text/plain", String::new()),
            Answer::Forbidden => ("403 Forbidden", "text/plain", String::new()),
            Answer::NotFound => ("404 Not Found", "text/plain", String::new()),
        };
        let length = text.len();
        format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n{HEADERS}\r\n{text}")
            .into_bytes()
    }
}
