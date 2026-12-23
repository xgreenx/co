//! What the server answers.

use std::sync::Arc;

use co_messages::msg::press::routes::Became;

use crate::door::AtDoor;
use crate::files::File;
use crate::question::{NoAnswer, json};
use crate::text::Text;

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
pub(crate) enum Answer {
    /// 200: a file of the page.
    File(&'static File),
    /// 200: the daemon's answer, as JSON, in gzip where the browser takes it so.
    Json { text: Arc<Text>, gzip: bool },
    /// 200: where a browser at the door stands, as JSON, and the cookie it looks with from now on.
    AtDoor { json: String, cookie: Option<String> },
    /// 400 where the question does not fit its route, 502 where the daemon has no answer, 503 where too many pages wait;
    /// each with its reason.
    Without(NoAnswer),
    /// 400: a request that was not read whole, or carries a body.
    BadRequest,
    /// 403: a request that is not the owner's, from a browser that is not let in, or from another site's page.
    Forbidden,
    /// 404: a path or a method that nothing here has.
    NotFound,
}

impl Answer {
    /// Where a browser at the door stands, with the cookie it looks with from now on.
    pub(crate) fn at_door(at: &AtDoor, cookie: Option<String>) -> Answer {
        json(at).map_or_else(Answer::Without, |json| Answer::AtDoor { json, cookie })
    }

    /// What became of what the owner pressed, never packed.
    pub(crate) fn pressed(became: &Became) -> Answer {
        json(became).map_or_else(Answer::Without, |json| Answer::Json {
            text: Arc::new(Text::from(json)),
            gzip: false,
        })
    }

    /// The whole HTTP/1.1 answer.
    pub(crate) fn bytes(self) -> Vec<u8> {
        let mut more = String::new();
        let (status, kind, body) = match self {
            Answer::File(file) => ("200 OK", file.kind.content_type(), file.text.as_bytes().to_vec()),
            Answer::Json { text, gzip } => {
                let packed = if gzip { text.gzip() } else { None };
                more.extend(packed.map(|_| "Content-Encoding: gzip\r\n"));
                (
                    "200 OK",
                    "application/json",
                    packed.unwrap_or(text.json().as_bytes()).to_vec(),
                )
            }
            Answer::AtDoor { json, cookie: set } => {
                more.extend(set.map(|set| format!("Set-Cookie: {set}\r\n")));
                ("200 OK", "application/json", json.into_bytes())
            }
            Answer::Without(reason @ NoAnswer::Unfit) => {
                ("400 Bad Request", "text/plain", reason.to_string().into_bytes())
            }
            Answer::Without(reason @ (NoAnswer::Refused | NoAnswer::Silent)) => {
                ("502 Bad Gateway", "text/plain", reason.to_string().into_bytes())
            }
            Answer::Without(reason @ NoAnswer::Full) => {
                ("503 Service Unavailable", "text/plain", reason.to_string().into_bytes())
            }
            Answer::BadRequest => ("400 Bad Request", "text/plain", Vec::new()),
            Answer::Forbidden => ("403 Forbidden", "text/plain", Vec::new()),
            Answer::NotFound => ("404 Not Found", "text/plain", Vec::new()),
        };
        let length = body.len();
        let head =
            format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n{HEADERS}{more}\r\n");
        [head.into_bytes(), body].concat()
    }
}
