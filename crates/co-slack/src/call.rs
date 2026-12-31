//! Slack's calls, each one run of curl with its token on curl's standard input: no list of processes shows it.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_command::curl::CurlCall;
use co_core::{
    CommandRunner as _,
    Env,
    Replace as _,
    RunError,
    SlackIdError,
    SlackPerson,
    SlackWorkspace,
    System,
};
use percent_encoding::{
    NON_ALPHANUMERIC,
    utf8_percent_encode,
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use crate::files::{
    FILES,
    FilePath,
};

/// The file of the token that opens the connection, in the application's folder.
pub const APP_TOKEN: &str = "app-token";
/// The file of the token that reads and posts, in the application's folder.
pub const BOT_TOKEN: &str = "bot-token";
/// What the first starts with.
const APP: &str = "xapp-";
/// What the second starts with.
const BOT: &str = "xoxb-";
/// How long one call may take.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a file may take.
const FILE_TIMEOUT: Duration = Duration::from_secs(40);
/// What stands in the place of a method where a file is asked for.
const FILE: &str = "a file";
/// The most bytes of one answer.
const LONGEST: u64 = 8 * 1024 * 1024;
/// curl's exit code where an answer is larger than `max-filesize`.
const TOO_LARGE: i32 = 63;
/// What curl writes after the answer's body, on a line of its own: the status, and how long a refused caller waits.
const ENDING: &str = "\\n%{http_code} %header{retry-after}";
/// How long to wait where Slack names no time.
const WAIT: Duration = Duration::from_secs(60);

/// Where the calls go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlackHost {
    /// Slack itself, over TLS alone.
    Slack,
    /// A stand-in on this machine, at its port.
    #[cfg(feature = "test-helpers")]
    Loopback(u16),
}

impl SlackHost {
    fn url(self, method: &str) -> String {
        match self {
            SlackHost::Slack => format!("https://slack.com/api/{method}"),
            #[cfg(feature = "test-helpers")]
            SlackHost::Loopback(port) => format!("http://127.0.0.1:{port}/api/{method}"),
        }
    }

    /// The address of the file at `path`, and the one protocol that it is asked for by.
    fn file(self, path: FilePath<'_>) -> (String, &'static str) {
        match self {
            SlackHost::Slack => (format!("{FILES}{path}"), "=https"),
            #[cfg(feature = "test-helpers")]
            SlackHost::Loopback(port) => {
                (format!("http://127.0.0.1:{port}/files/{path}"), "=http")
            }
        }
    }
}

/// A secret, which no message or log line shows.
#[derive(Clone)]
struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")
    }
}

impl Token {
    /// The header that a call carries it in.
    fn header(&self) -> String {
        format!("Authorization: Bearer {}", self.0)
    }

    /// The token in the file `name` of `folder`, which starts with `kind`.
    fn read(
        folder: &Path,
        name: &'static str,
        kind: &'static str,
    ) -> Result<Token, SlackCallError> {
        let text = fs::read_to_string(folder.join(name))
            .map_err(|source| SlackCallError::Token { name, source })?;
        Token::of(&text, name, kind)
    }

    /// The token `text` is, for the file `name`, without the space around it.
    fn of(
        text: &str,
        name: &'static str,
        kind: &'static str,
    ) -> Result<Token, SlackCallError> {
        let token = text.trim();
        match token.starts_with(kind) && token.bytes().all(|byte| byte.is_ascii_graphic())
        {
            true => Ok(Token(token.to_owned())),
            false => Err(SlackCallError::NoToken { name, kind }),
        }
    }
}

/// One of the application's two tokens, on its way into its file.
#[derive(Clone, Debug)]
pub struct SlackToken {
    file: &'static str,
    token: Token,
}

impl SlackToken {
    /// The token `text` is that opens the connection.
    pub fn app(text: &str) -> Result<SlackToken, SlackCallError> {
        Ok(SlackToken {
            file: APP_TOKEN,
            token: Token::of(text, APP_TOKEN, APP)?,
        })
    }

    /// The token `text` is that reads and posts.
    pub fn bot(text: &str) -> Result<SlackToken, SlackCallError> {
        Ok(SlackToken {
            file: BOT_TOKEN,
            token: Token::of(text, BOT_TOKEN, BOT)?,
        })
    }

    /// Writes it into `folder`, in a file that this account alone reads.
    pub fn keep(&self, folder: &Path) -> io::Result<()> {
        folder.join(self.file).replace_with(self.token.0.as_bytes())
    }
}

/// The application's two tokens.
#[derive(Clone, Debug)]
struct SlackTokens {
    app: Token,
    bot: Token,
}

impl SlackTokens {
    /// The tokens in `folder`.
    fn read(folder: &Path) -> Result<SlackTokens, SlackCallError> {
        Ok(SlackTokens {
            app: Token::read(folder, APP_TOKEN, APP)?,
            bot: Token::read(folder, BOT_TOKEN, BOT)?,
        })
    }
}

/// Why a call has no answer.
#[derive(Debug, thiserror::Error)]
pub enum SlackCallError {
    /// A token's file cannot be read.
    #[error("the file {name} of the application in Slack is unreadable: {source}")]
    Token {
        /// The file.
        name: &'static str,
        /// Why.
        source: io::Error,
    },
    /// A text is no token of its kind.
    #[error("{name}: no token that starts with {kind}")]
    NoToken {
        /// Its file.
        name: &'static str,
        /// What the token starts with.
        kind: &'static str,
    },
    /// curl did not run.
    #[error("{method}: {source}")]
    Curl {
        /// Slack's method.
        method: &'static str,
        /// Why.
        source: RunError,
    },
    /// Slack was not reached, or is down.
    #[error("{method}: Slack was not reached: {said}")]
    Unreached {
        /// Slack's method.
        method: &'static str,
        /// What curl said, or the status.
        said: String,
    },
    /// It has more bytes than were asked for.
    #[error("{method}: more came than Slack says there is")]
    Larger {
        /// Slack's method.
        method: &'static str,
    },
    /// Too many calls.
    #[error("{method}: Slack takes the next call after {} s", .after.as_secs())]
    Busy {
        /// Slack's method.
        method: &'static str,
        /// When the next one may go.
        after: Duration,
    },
    /// Slack refused it.
    #[error("{method}: Slack refused: {error}")]
    Refused {
        /// Slack's method.
        method: &'static str,
        /// Slack's word for why.
        error: String,
    },
    /// An answer that is not as Slack documents it.
    #[error("{method}: the answer does not read: {source}")]
    Answer {
        /// Slack's method.
        method: &'static str,
        /// Why.
        source: serde_json::Error,
    },
    /// A list with more pages than anybody has to read.
    #[error("{method}: the list has no end")]
    Endless {
        /// Slack's method.
        method: &'static str,
    },
    /// An answer that names nothing Slack's ids can name.
    #[error("{method}: {source}")]
    Id {
        /// Slack's method.
        method: &'static str,
        /// The id.
        source: SlackIdError,
    },
}

/// What a call sends.
enum Sent<'a> {
    /// What it asks for, in the address.
    Query(&'a [(&'a str, &'a str)]),
    /// What it is told, as JSON.
    Json(String),
    /// Nothing but the token.
    Nothing,
}

/// Slack's words for what every call meets: the token, the application's rights, or Slack itself.
const GENERAL: [&str; 23] = [
    "access_denied",
    "accesslimited",
    "account_inactive",
    "deprecated_endpoint",
    "ekm_access_denied",
    "enterprise_is_restricted",
    "fatal_error",
    "internal_error",
    "invalid_auth",
    "method_deprecated",
    "missing_scope",
    "not_allowed_token_type",
    "not_authed",
    "org_login_required",
    "rate_limited",
    "ratelimited",
    "request_timeout",
    "service_unavailable",
    "team_access_not_granted",
    "team_added_to_org",
    "token_expired",
    "token_revoked",
    "two_factor_setup_required",
];

/// Those of them that may hold for one place alone: `mpim:history` is the right to read group chats and nothing else.
const PLACES_OWN: [&str; 3] =
    ["access_denied", "missing_scope", "team_access_not_granted"];

/// Those that refuse the form of a post, and not its words.
const FORM: [&str; 3] = [
    "invalid_blocks",
    "invalid_blocks_format",
    "msg_blocks_too_long",
];

impl SlackCallError {
    /// Whether Slack refuses the form of a post: its words may go in a plainer one.
    pub(crate) fn is_form(&self) -> bool {
        matches!(self, SlackCallError::Refused { error, .. } if FORM.contains(&error.as_str()))
    }

    /// Whether every call meets it, so that a later try of the same one may go through.
    pub(crate) fn is_general(&self) -> bool {
        match self {
            SlackCallError::Refused { error, .. } => GENERAL.contains(&error.as_str()),
            SlackCallError::Endless { .. }
            | SlackCallError::Answer { .. }
            | SlackCallError::Id { .. } => false,
            _ => true,
        }
    }

    /// Whether the application may not read the place it asked for: only a change of its rights helps, and other places
    /// may be open to it.
    pub(crate) fn is_places_own(&self) -> bool {
        matches!(self, SlackCallError::Refused { error, .. } if PLACES_OWN.contains(&error.as_str()))
    }

    /// Whether Slack refuses this one call, or its list has no end: no further try helps.
    pub(crate) fn is_final(&self) -> bool {
        let is_its_own = matches!(
            self,
            SlackCallError::Refused { .. } | SlackCallError::Endless { .. }
        );
        is_its_own && !self.is_general()
    }
}

impl SlackSelf {
    /// How a text names it.
    pub(crate) fn mention(&self) -> String {
        format!("<@{}>", self.user.user())
    }
}

/// The calls, with the application's tokens.
#[derive(Clone, Debug)]
pub struct Slack {
    host: SlackHost,
    folder: PathBuf,
    curl: PathBuf,
    tokens: SlackTokens,
}

/// Who the application is in Slack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlackSelf {
    /// The workspace it was installed in.
    pub workspace: SlackWorkspace,
    /// The user it writes as.
    pub user: SlackPerson,
}

/// How each answer of Slack's begins.
#[derive(Deserialize)]
struct Verdict {
    ok: bool,
    #[serde(default)]
    error: String,
}

impl Slack {
    /// The calls to `host`, with the tokens in `folder`, by the program `curl`, which runs in `folder`.
    pub fn open(
        host: SlackHost,
        folder: &Path,
        curl: &Path,
    ) -> Result<Slack, SlackCallError> {
        Ok(Slack {
            host,
            folder: folder.to_owned(),
            curl: curl.to_owned(),
            tokens: SlackTokens::read(folder)?,
        })
    }

    /// Where the calls go.
    pub(crate) fn host(&self) -> SlackHost {
        self.host
    }

    /// Who the application is.
    pub fn own(&self) -> Result<SlackSelf, SlackCallError> {
        #[derive(Deserialize)]
        struct Own {
            team_id: String,
            user_id: String,
        }
        let method = "auth.test";
        let own: Own = self.call(&self.tokens.bot, method, &Sent::Nothing)?;
        let id = |source| SlackCallError::Id { method, source };
        let workspace: SlackWorkspace = own.team_id.parse().map_err(id)?;
        let user = SlackPerson::of(&workspace, &own.user_id).map_err(id)?;
        Ok(SlackSelf { workspace, user })
    }

    /// The address of a new connection.
    pub(crate) fn connection(&self) -> Result<String, SlackCallError> {
        #[derive(Deserialize)]
        struct Opened {
            url: String,
        }
        let opened: Opened =
            self.call(&self.tokens.app, "apps.connections.open", &Sent::Nothing)?;
        Ok(opened.url)
    }

    /// What `method` answers for `asked`.
    pub(crate) fn read<T: DeserializeOwned>(
        &self,
        method: &'static str,
        asked: &[(&str, &str)],
    ) -> Result<T, SlackCallError> {
        self.call(&self.tokens.bot, method, &Sent::Query(asked))
    }

    /// Has `method` do what `told` says.
    pub(crate) fn write<T: DeserializeOwned>(
        &self,
        method: &'static str,
        told: &impl Serialize,
    ) -> Result<T, SlackCallError> {
        let json = serde_json::to_string(told)
            .map_err(|source| SlackCallError::Answer { method, source })?;
        self.call(&self.tokens.bot, method, &Sent::Json(json))
    }

    fn call<T: DeserializeOwned>(
        &self,
        token: &Token,
        method: &'static str,
        sent: &Sent<'_>,
    ) -> Result<T, SlackCallError> {
        let mut url = self.host.url(method);
        let request = match sent {
            Sent::Query(asked) => {
                for (at, (name, value)) in asked.iter().enumerate() {
                    url.push(if at == 0 { '?' } else { '&' });
                    url.push_str(name);
                    url.push('=');
                    url.extend(utf8_percent_encode(value, NON_ALPHANUMERIC));
                }
                "GET"
            }
            Sent::Json(_) | Sent::Nothing => "POST",
        };
        let mut asked = CurlCall::to(&url, TIMEOUT)
            .by(&self.curl)
            .text("request", request)
            .text("header", &token.header())
            .number("max-filesize", LONGEST);
        if let Sent::Json(json) = sent {
            let kind = "Content-Type: application/json; charset=utf-8";
            asked = asked.text("header", kind).text("data-raw", json);
        }
        let body = self.run(method, asked)?;
        let read = |source| SlackCallError::Answer { method, source };
        let verdict: Verdict = serde_json::from_slice(&body).map_err(read)?;
        match verdict.ok {
            true => serde_json::from_slice(&body).map_err(read),
            false => Err(SlackCallError::Refused {
                method,
                error: verdict.error,
            }),
        }
    }

    /// The file at `path`, of `most` bytes at most. No redirect is followed, so the token goes to no other place.
    pub(crate) fn fetch(
        &self,
        path: FilePath<'_>,
        most: u64,
    ) -> Result<Vec<u8>, SlackCallError> {
        let (url, protocol) = self.host.file(path);
        let asked = CurlCall::to(&url, FILE_TIMEOUT)
            .by(&self.curl)
            .flag("globoff")
            .text("proto", protocol)
            .text("header", &self.tokens.bot.header())
            .number("max-filesize", most);
        self.run(FILE, asked)
    }

    /// The body that `asked` brings, where its status says that it is one.
    fn run(
        &self,
        method: &'static str,
        asked: CurlCall,
    ) -> Result<Vec<u8>, SlackCallError> {
        let command = asked
            .text("write-out", ENDING)
            .command(Duration::from_secs(5))
            .cwd(&self.folder)
            .env(Env(BTreeMap::new()));
        let done = System::default()
            .run(&command)
            .map_err(|source| SlackCallError::Curl { method, source })?;
        if done.code == Some(TOO_LARGE) {
            return Err(SlackCallError::Larger { method });
        }
        if !done.succeeded() {
            let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
            return Err(SlackCallError::Unreached { method, said });
        }
        let mut body = done.stdout;
        let end = body.iter().rposition(|byte| *byte == b'\n');
        let ending = end.map_or_else(Vec::new, |end| body.split_off(end));
        let ending = String::from_utf8_lossy(&ending);
        let (status, after) =
            ending.trim().split_once(' ').unwrap_or((ending.trim(), ""));
        match status {
            "200" => Ok(body),
            "429" => {
                let after = after.trim().parse().map_or(WAIT, Duration::from_secs);
                Err(SlackCallError::Busy { method, after })
            }
            status => {
                let said = format!("status {status}");
                Err(SlackCallError::Unreached { method, said })
            }
        }
    }
}
