//! The company's GitHub App: installation tokens and git's credential helper. A token that writes is scoped to one
//! repository; one that reads reaches every repository of an account and may write nothing.
//!
//! A token lives one hour and is minted once in it: it goes only to standard output and to git's credential cache,
//! the memory of a process of this user, never to a log or a file. The App's private key signs a JWT with the
//! system's `openssl`; GitHub is asked with the system's `curl`, its headers and body on standard input, out of the
//! process list. The key's path comes from `app.toml` at run time.

use std::{
    collections::BTreeMap,
    convert::Infallible,
    ffi::OsString,
    fmt,
    fs::{
        self,
        File,
    },
    io::{
        self,
        ErrorKind,
        Read as _,
        Write,
    },
    net::Shutdown,
    os::unix::{
        fs::MetadataExt,
        net::UnixStream,
    },
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::LazyLock,
    time::Duration,
};

use base64::{
    Engine,
    engine::general_purpose::URL_SAFE_NO_PAD,
};
use co_core::{
    Account,
    Acts,
    ActsError,
    Build,
    Clock,
    Command,
    CommandRunner,
    ConfigError,
    Env,
    IfThere as _,
    Refuses,
    Repo,
    RunError,
    System,
    SystemClock,
    company::OWNER,
};
use indexmap::IndexMap;
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    errno::Errno,
    fcntl::{
        Flock,
        FlockArg,
    },
    unistd::{
        Uid,
        getuid,
    },
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use thiserror::Error;

use crate::{
    path::PosixPath,
    python::Pattern,
};

mod deliveries;
pub mod handed;

pub use deliveries::{
    Asked,
    Signals,
    Waits,
};

/// GitHub's API.
pub const API: &str = "https://api.github.com";
/// A kept token has at least this much of its hour left, for the push or the command that takes it.
pub const LEFT: SignedDuration = SignedDuration::from_secs(600);
/// How long GitHub has to answer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long curl then has to end by itself.
const CURL_ENDS: Duration = Duration::from_secs(5);
/// How long the cache has to answer.
const CACHE: Duration = Duration::from_secs(5);
/// The longest a token takes: a look into the cache, the signature, GitHub's answer, and the token put into the cache.
const LONGEST: Duration = CACHE
    .saturating_add(TIMEOUT)
    .saturating_add(TIMEOUT)
    .saturating_add(CURL_ENDS)
    .saturating_add(CACHE);
/// The system's own programs, which alone see the key, a JWT or a token: Python's `os.defpath` on macOS.
const SYSTEM_PATH: &str = "/bin:/usr/bin";

/// The environment of a program that is given a secret: the system's PATH alone.
fn system_env() -> Env {
    Env(BTreeMap::from([(
        OsString::from("PATH"),
        OsString::from(SYSTEM_PATH),
    )]))
}

/// What git's credential protocol says of a login by the App's `token`.
fn login(token: &str) -> String {
    format!("username=x-access-token\npassword={token}\n")
}
const API_VERSION: &str = "2022-11-28";
/// How far back the App's JWT says it was issued, for a clock behind GitHub's.
const JWT_BACKDATED: SignedDuration = SignedDuration::from_secs(60);
/// How long from now the App's JWT lives: nine minutes, inside GitHub's ten.
const JWT_LIVES: SignedDuration = SignedDuration::from_secs(540);

static REPO: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"[\w.-]+/[\w.-]+").plain(true));

/// Why no token: the App's config, a key it cannot use, a repository it does not reach, or GitHub's refusal.
#[derive(Debug, Error)]
pub enum AppError {
    /// `app.toml` does not read or parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// `app.toml`'s key starts with a `~` that names no home.
    #[error("app.toml's key {key} names no home: {source}")]
    Home {
        /// The key's path as written.
        key: String,
        /// Why the home does not resolve.
        source: nix::Error,
    },
    /// No file at the key's path.
    #[error("no App key at {}: {OWNER} downloads a private key on the App's page and puts it there", .0.display())]
    NoKey(PathBuf),
    /// The key's path cannot be read.
    #[error("{}: {source}", key.display())]
    KeyUnread {
        /// The key's path.
        key: PathBuf,
        /// Why it cannot be read.
        source: io::Error,
    },
    /// The key is a link, a folder or any other kind of file.
    #[error("{} is not a regular file; the App key is a plain file, never a link", .0.display())]
    KeyNotFile(PathBuf),
    /// The key belongs to another user.
    #[error("{} belongs to another user; the App key is this user's own", .0.display())]
    KeyOwner(PathBuf),
    /// Others may read or write the key.
    #[error("{} has mode {mode:o}; chmod 600 it", key.display())]
    KeyMode {
        /// The key's path.
        key: PathBuf,
        /// Its mode.
        mode: u32,
    },
    /// openssl could not sign the JWT with the key.
    #[error("openssl could not sign with {}: {said}", key.display())]
    Sign {
        /// The key's path.
        key: PathBuf,
        /// Why: openssl's error, or why it did not run.
        said: String,
    },
    /// A repository asked is not `owner/name`.
    #[error("a repository is `owner/name`, not '{0}'")]
    NotRepo(String),
    /// The App is not installed on the repository's owner.
    #[error("the App is installed on {}, not {owner}", .installed.join(", "))]
    NotInstalled {
        /// The repository's owner.
        owner: String,
        /// The accounts it is installed on, in `app.toml`'s order.
        installed: Vec<String>,
    },
    /// git's credential request names no repository.
    #[error(
        "git named no repository: run `git config credential.https://github.com.useHttpPath true` in the clone"
    )]
    NoPath,
    /// curl did not run to its end.
    #[error("{method} {url}: {source}")]
    Curl {
        /// The request's method.
        method: String,
        /// The request's URL.
        url: String,
        /// Why curl did not run.
        source: RunError,
    },
    /// curl got no whole answer from GitHub: no network, no connection or no end in time.
    #[error("{method} {url}: {said}")]
    Unreached {
        /// The request's method.
        method: String,
        /// The request's URL.
        url: String,
        /// curl's error.
        said: String,
    },
    /// GitHub refused the request.
    #[error("{method} {url}: {said}")]
    Refused {
        /// The request's method.
        method: String,
        /// The request's URL.
        url: String,
        /// curl's error and GitHub's message.
        said: String,
    },
    /// GitHub's answer is not what the request expects.
    #[error("{method} {url}: GitHub's answer is no {expected}: {source}")]
    Answer {
        /// The request's method.
        method: String,
        /// The request's URL.
        url: String,
        /// What the answer should be.
        expected: &'static str,
        /// Why it is not.
        source: serde_json::Error,
    },
    /// GitHub scoped the token to other repositories than the one asked.
    #[error("GitHub scoped the token to {scope}, not {repo}; refusing it")]
    Scope {
        /// The repositories it reaches, as Python lists them, or every repository.
        scope: String,
        /// The repository asked.
        repo: String,
    },
    /// GitHub granted other permissions than the token was asked for.
    #[error("GitHub granted {:?}, not {:?}; refusing it", .granted.0, .wanted.0)]
    Grant {
        /// What it granted.
        granted: Box<Permissions>,
        /// What it grants for the ask.
        wanted: Box<Permissions>,
    },
    /// GitHub's token names no end.
    #[error("GitHub's token names no expires_at")]
    NoEnd,
    /// A JSON text the App writes does not serialize.
    #[error("{what}: {source}")]
    Json {
        /// The text: the JWT, or the token request.
        what: &'static str,
        /// Why it does not.
        source: serde_json::Error,
    },
    /// The table of who does each act doesn't read, so nobody can tell whose login git gets.
    #[error(
        "whose login git gets is unknown: {0}. `co update` puts the company's committed table in its place"
    )]
    Acts(String),
    /// git's request could not be read, or the answer written.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// GitHub gave the daemon no answer.
    #[error("the co daemon got no token: {0}")]
    Unanswered(String),
    /// The daemon hands out no token.
    #[error("the co daemon hands out no token: {0}")]
    NotHanded(String),
}

impl AppError {
    /// Whether GitHub gave no answer, so that another try may bring a token.
    pub fn unanswered(&self) -> bool {
        matches!(
            self,
            AppError::Curl { .. } | AppError::Unreached { .. } | AppError::Unanswered(_)
        )
    }
}

impl Refuses for AppError {}

/// What a token for one repository may do there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// git's: push and fetch.
    Push,
    /// Write on its issues and pull requests, and read its code.
    Talk,
    /// Both.
    Everything,
}

impl Scope {
    /// Each of them.
    pub const ALL: [Scope; 3] = [Scope::Push, Scope::Talk, Scope::Everything];

    /// The permissions a request for such a token asks for.
    pub fn asks(self) -> Permissions {
        Permissions::of(match self {
            Scope::Push => &[("contents", "write")],
            Scope::Talk => &[
                ("contents", "read"),
                ("issues", "write"),
                ("pull_requests", "write"),
            ],
            Scope::Everything => &[
                ("contents", "write"),
                ("issues", "write"),
                ("pull_requests", "write"),
            ],
        })
    }

    /// The name the cache keeps such a token of `repo` under. No repository's name holds a second slash.
    fn kept_as(self, repo: &str) -> String {
        match self {
            Scope::Push => format!("{repo}/push"),
            Scope::Talk => format!("{repo}/talk"),
            Scope::Everything => repo.to_owned(),
        }
    }
}

/// A token's permissions, each name with its access, in the order written; two are equal whatever their order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Permissions(pub IndexMap<String, String>);

impl Permissions {
    /// What GitHub grants a request for these, which adds `metadata: read` to every token: a token granted any other is
    /// refused.
    pub fn granted(mut self) -> Permissions {
        self.0.insert("metadata".to_owned(), "read".to_owned());
        self
    }

    /// What a token that only reads asks for, and all GitHub grants it.
    pub fn reading() -> Permissions {
        Permissions::of(&[
            ("actions", "read"),
            ("checks", "read"),
            ("contents", "read"),
            ("issues", "read"),
            ("metadata", "read"),
            ("pull_requests", "read"),
        ])
    }

    /// The permissions `pairs` name, in their order.
    pub fn of(pairs: &[(&str, &str)]) -> Permissions {
        Permissions(
            pairs
                .iter()
                .map(|(name, access)| ((*name).to_owned(), (*access).to_owned()))
                .collect(),
        )
    }
}

/// A request for an installation token: the repositories it reaches, by name, and the permissions it asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenAsk {
    /// Each repository's name, without its owner; none asks for every repository of the installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repositories: Option<Vec<String>>,
    /// What the token may do.
    pub permissions: Permissions,
}

/// GitHub's answer to a request for an installation token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallationToken {
    /// The token.
    pub token: String,
    /// The repositories it reaches; none means every repository of the installation.
    #[serde(default)]
    pub repositories: Vec<Scoped>,
    /// What it may do.
    #[serde(default)]
    pub permissions: Permissions,
    /// When it ends.
    pub expires_at: Option<Timestamp>,
}

/// A repository a token is scoped to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scoped {
    /// Its `owner/name`.
    pub full_name: String,
}

/// A JSON Web Token's head: RS256.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JwtHead {
    /// The signing algorithm.
    pub alg: String,
    /// The token's type.
    pub typ: String,
}

/// The App's JWT claims: issued a minute ago, for ten minutes, by the App.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// When it was issued, in Unix seconds: a minute back, for a clock behind GitHub's.
    pub iat: i64,
    /// When it ends, in Unix seconds.
    pub exp: i64,
    /// The App's id.
    pub iss: String,
}

/// `app.toml`: the App's id, the path of its private key, and its installation per account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    /// The App's id, the JWT's issuer.
    pub id: u64,
    /// The private key's path.
    pub key: PathBuf,
    /// The App's installation per account, by lowercase owner, in the file's order; a repository of any other
    /// account gets no token.
    pub installations: IndexMap<String, u64>,
}

#[derive(Deserialize)]
struct AppToml {
    id: u64,
    key: String,
    /// Each owner in the file's order, which the refusal of an owner lists.
    installations: IndexMap<String, u64>,
}

impl AppConfig {
    /// The config in `build`'s `app.toml`, as pinned where it pinned it, its key's `~` expanded.
    pub fn load(build: &Build) -> Result<AppConfig, AppError> {
        let raw: AppToml = build.read("app.toml")?;
        let key = PosixPath(&raw.key)
            .expanduser()
            .map_err(|source| AppError::Home {
                key: raw.key.clone(),
                source,
            })?;
        Ok(AppConfig {
            id: raw.id,
            key: PathBuf::from(key),
            installations: raw
                .installations
                .into_iter()
                .map(|(owner, i)| (owner.to_lowercase(), i))
                .collect(),
        })
    }

    /// Whether the company of `build` has an App, as who does each act goes by it; where that does not read, it stays
    /// a company with an App.
    pub fn named(build: &Build) -> bool {
        Acts::app_named(build).unwrap_or(true)
    }
}

/// The App's private key, usable only as this user's own plain file at mode 600.
#[derive(Clone, Copy, Debug)]
pub struct AppKey<'a>(pub &'a Path);

impl<'a> AppKey<'a> {
    /// The key, once it is a plain file of `owner` at mode 600.
    pub fn usable(self, owner: Uid) -> Result<UsableKey<'a>, AppError> {
        let key = || self.0.to_owned();
        let Some(info) = fs::symlink_metadata(self.0)
            .if_there()
            .map_err(|source| AppError::KeyUnread { key: key(), source })?
        else {
            return Err(AppError::NoKey(key()));
        };
        if !info.file_type().is_file() {
            return Err(AppError::KeyNotFile(key()));
        }
        if info.uid() != owner.as_raw() {
            return Err(AppError::KeyOwner(key()));
        }
        let mode = info.mode() & 0o7777;
        if mode != 0o600 {
            return Err(AppError::KeyMode { key: key(), mode });
        }
        Ok(UsableKey(self.0))
    }
}

/// The App's private key, checked by [`AppKey::usable`]: this user's own plain file at mode 600.
#[derive(Clone, Copy, Debug)]
pub struct UsableKey<'a>(&'a Path);

impl UsableKey<'_> {
    /// The key's path.
    pub fn path(&self) -> &Path {
        self.0
    }
}

/// GitHub's answer to one request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Its JSON, empty for an answer with no body.
    pub body: String,
    /// The next page of a list, on GitHub's API.
    pub next: Option<String>,
}

/// What curl writes after GitHub's body: the answer's `Link` header, on a line of its own.
const LINK: &str = "\\n%header{link}";
/// The `Link` header's mark on the next page's URL.
const NEXT: &str = "rel=\"next\"";

impl Answer {
    /// The answer curl wrote with [`LINK`]. A next page anywhere but on GitHub's API is dropped: the request that
    /// reads it carries the App's bearer.
    fn of(written: &str) -> Answer {
        let (body, link) = written.rsplit_once('\n').unwrap_or((written, ""));
        let next = link
            .split(',')
            .find(|link| link.contains(NEXT))
            .and_then(|link| {
                let (_, url) = link.split_once('<')?;
                let (url, _) = url.split_once('>')?;
                url.strip_prefix(API)?
                    .starts_with('/')
                    .then(|| url.to_owned())
            });
        Answer {
            body: body.to_owned(),
            next,
        }
    }
}

/// What asks GitHub: a method, a URL, headers and a JSON body, answered with GitHub's JSON.
pub trait Http {
    /// GitHub's answer.
    fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<Answer, AppError>;
}

/// The system's curl, which trusts the system's certificates, run with `env` but its PATH.
#[derive(Clone, Debug)]
pub struct Curl {
    env: Env,
}

impl Curl {
    /// curl with this process's environment but its PATH.
    pub fn new() -> Curl {
        Curl::with(Env::current())
    }

    /// curl with `env` but its PATH.
    pub fn with(mut env: Env) -> Curl {
        env.0
            .insert(OsString::from("PATH"), OsString::from(SYSTEM_PATH));
        Curl { env }
    }
}

impl Default for Curl {
    fn default() -> Curl {
        Curl::new()
    }
}

impl Http for Curl {
    fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<Answer, AppError> {
        let mut lines = vec![
            format!("request = {}", CurlQuoted(method)),
            format!("url = {}", CurlQuoted(url)),
            "silent".to_owned(),
            "show-error".to_owned(),
            "fail-with-body".to_owned(),
            format!("max-time = {}", TIMEOUT.as_secs()),
            format!("write-out = {}", CurlQuoted(LINK)),
        ];
        lines.extend(
            headers
                .iter()
                .map(|(k, v)| format!("header = {}", CurlQuoted(&format!("{k}: {v}")))),
        );
        if let Some(body) = body {
            lines.push(format!(
                "header = {}",
                CurlQuoted("Content-Type: application/json")
            ));
            lines.push(format!("data = {}", CurlQuoted(body)));
        }
        // -q first: no ~/.curlrc, whose `verbose` or `trace` would write the JWT and token out.
        let argv = ["curl", "-q", "--config", "-"].map(str::to_owned);
        let command = Command::new(argv, TIMEOUT + CURL_ENDS)
            .env(self.env.clone())
            .input(lines.join("\n") + "\n");
        let (method, url) = (method.to_owned(), url.to_owned());
        let done = match System::default().run(&command) {
            Ok(done) => done,
            Err(source) => {
                return Err(AppError::Curl {
                    method,
                    url,
                    source,
                })
            }
        };
        let answer = Answer::of(&String::from_utf8_lossy(&done.stdout));
        if !done.succeeded() {
            let said = format!("{} {}", done.said(), GitHubMessage(&answer.body));
            let said = said.trim().to_owned();
            return Err(match done.code {
                Some(HTTP_ERROR) => AppError::Refused { method, url, said },
                _ => AppError::Unreached { method, url, said },
            });
        }
        // A DELETE answers 204 with no body.
        if answer.body.trim().is_empty() {
            return Ok(Answer::default());
        }
        if let Err(source) = serde_json::from_str::<IgnoredAny>(&answer.body) {
            return Err(AppError::Answer {
                method,
                url,
                expected: "JSON",
                source,
            });
        }
        Ok(answer)
    }
}

/// curl's exit code for an HTTP status of 400 or more, under `fail-with-body`.
const HTTP_ERROR: i32 = 22;

/// A value in curl's config syntax: in double quotes, its backslashes and quotes escaped.
pub struct CurlQuoted<'a>(pub &'a str);

impl fmt::Display for CurlQuoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\"",
            self.0.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

/// The `message` of a GitHub error body; empty for any other text.
struct GitHubMessage<'a>(&'a str);

/// A GitHub error body.
#[derive(Deserialize)]
struct GitHubError {
    #[serde(default)]
    message: String,
}

impl fmt::Display for GitHubMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let error = serde_json::from_str::<GitHubError>(self.0).ok();
        f.write_str(error.as_ref().map_or("", |e| e.message.as_str()))
    }
}

/// The tokens still valid, in git's credential cache: a process that holds them in memory, answers on a socket only
/// this user reaches, drops each in time and ends with the last. It may end at any time; a token is then minted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenCache {
    /// The cache's socket.
    pub socket: PathBuf,
    /// How long the cache has to answer.
    pub deadline: Duration,
}

impl TokenCache {
    /// The cache answering on `socket`.
    pub fn at(socket: PathBuf) -> TokenCache {
        TokenCache {
            socket,
            deadline: CACHE,
        }
    }

    /// The token kept for `repo`.
    pub fn get(&self, repo: &str) -> Option<String> {
        Fields::of(&self.ask("get", &TokenCache::request(repo, None))).password()
    }

    /// Keeps `token` for `kept`, unless another command is keeping one: two at once can start a cache each, and the
    /// first of those to end removes the socket of the other.
    pub fn put(&self, repo: &str, token: &str, kept: Duration) {
        let Some(folder) = self.socket.parent().and_then(Path::parent) else {
            return;
        };
        let folder = match File::open(folder) {
            Ok(folder) => folder,
            Err(e) => {
                tracing::warn!(path = %folder.display(), error = %e, "gh-app: the token is not kept");
                return;
            }
        };
        match Flock::lock(folder, FlockArg::LockExclusiveNonblock) {
            Ok(locked) => {
                self.store(&TokenCache::request(repo, Some(token)), kept);
                drop(locked);
            }
            Err((_, Errno::EWOULDBLOCK)) => {}
            Err((_, e)) => {
                tracing::warn!(path = %self.socket.display(), error = %e, "gh-app: the token is not kept")
            }
        }
    }

    /// Keeps `token` no longer; a newer one for the repository stays.
    pub fn forget(&self, repo: &str, token: &str) {
        // Git before 2.42 erases the repository's token whatever password the request names.
        if self.get(repo).as_deref() == Some(token) {
            self.ask("erase", &TokenCache::request(repo, Some(token)));
        }
    }

    fn request(repo: &str, token: Option<&str>) -> String {
        let login = token.map_or(String::new(), login);
        format!(
            "protocol=https\nhost=github.com\npath={}\n{login}",
            repo.to_lowercase()
        )
    }

    /// The cache's answer to `action`, asked on its socket as `git credential-cache` asks; nothing where none runs. A
    /// failure warns and answers nothing.
    fn ask(&self, action: &str, request: &str) -> String {
        self.exchange(action, request).unwrap_or_else(|error| {
            tracing::warn!(path = %self.socket.display(), %error, "gh-app: the token cache does not answer");
            String::new()
        })
    }

    fn exchange(&self, action: &str, request: &str) -> io::Result<String> {
        let mut cache = match UnixStream::connect(&self.socket) {
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(String::new());
            }
            connected => connected?,
        };
        cache.set_read_timeout(Some(self.deadline))?;
        cache.set_write_timeout(Some(self.deadline))?;
        // It reads both lines before the request; the time counts for a token it is to keep.
        cache.write_all(format!("action={action}\ntimeout=0\n{request}").as_bytes())?;
        cache.shutdown(Shutdown::Write)?;
        let mut answer = String::new();
        cache.read_to_string(&mut answer)?;
        Ok(answer)
    }

    /// Has git keep the token of `request` for `kept`, and start the cache where none runs; a failure warns.
    fn store(&self, request: &str, kept: Duration) {
        // git runs the program its environment names, and traces where it says: the system's PATH alone reaches it.
        let argv = [
            "git".to_owned(),
            "credential-cache".to_owned(),
            format!("--socket={}", self.socket.display()),
            format!("--timeout={}", kept.as_secs()),
            "store".to_owned(),
        ];
        let command = Command::new(argv, self.deadline)
            .env(system_env())
            .input(request);
        let detail = match System::default().run(&command) {
            Ok(done) if done.succeeded() => return,
            Ok(done) => done.said(),
            Err(error) => error.to_string(),
        };
        tracing::warn!(path = %self.socket.display(), error = %detail, "gh-app: the token is not kept");
    }
}

/// The `key=value` lines of git's credential protocol, the last of a key winning.
pub(crate) struct Fields(BTreeMap<String, String>);

impl Fields {
    pub(crate) fn of(text: &str) -> Fields {
        Fields(
            text.lines()
                .filter_map(|line| line.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        )
    }

    fn field(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The password the request carries, when not empty.
    fn password(&self) -> Option<String> {
        self.field("password")
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
    }

    /// The repository a credential request names on github.com over HTTPS; none for any other host or protocol.
    pub(crate) fn github_repo(&self) -> Result<Option<String>, AppError> {
        if self.field("protocol") != Some("https")
            || self.field("host") != Some("github.com")
        {
            return Ok(None);
        }
        let path = self.field("path").unwrap_or("");
        let path = path.strip_suffix(".git").unwrap_or(path);
        if !REPO.is_match(path) {
            return Err(AppError::NoPath);
        }
        Ok(Some(path.to_owned()))
    }
}

impl InstallationToken {
    /// The token, refused unless it may do exactly what `wanted` says.
    fn with(self, wanted: Permissions) -> Result<InstallationToken, AppError> {
        if self.permissions != wanted {
            return Err(AppError::Grant {
                granted: Box::new(self.permissions),
                wanted: Box::new(wanted),
            });
        }
        Ok(self)
    }

    /// How long the cache keeps the token: from `now` until [`LEFT`] before it ends, in whole seconds cut toward zero
    /// as Python's `int` cuts them; none once that time has passed.
    pub fn kept_for(&self, now: Timestamp) -> Result<Duration, AppError> {
        let ends = self.expires_at.ok_or(AppError::NoEnd)?;
        let left = ends
            .duration_since(now)
            .checked_sub(LEFT)
            .map_or(0, |left| left.as_secs());
        Ok(Duration::from_secs(u64::try_from(left).unwrap_or(0)))
    }
}

/// Which reading token a call takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Age {
    /// The kept one, with at least ten minutes left, else a new one.
    Kept,
    /// A new one, whose whole hour is left: for a call that goes on asking with the one it starts with.
    New,
}

/// What a read gets on an account the App is not installed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elsewhere {
    /// No token: another login reads.
    Nothing,
    /// The reading token of an account it is installed on, which reads there what everybody may.
    Public,
}

/// What mints the App's tokens for the shim: the App, or a double in a test.
pub trait Mint {
    /// An installation token for `owner/name` alone that may do what `scope` says, with at least ten minutes left.
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError>;

    /// A token that reads every repository of `account` and writes nothing, kept under the account's name, which names
    /// no repository: neither git nor a write is ever answered with it.
    fn reading(&self, account: &str, age: Age) -> Result<String, AppError>;

    /// Keeps `token` of `repo` no longer; a newer one stays.
    fn forget(&self, repo: &str, token: &str) -> Result<(), AppError>;

    /// The reading token of `account`; what `elsewhere` says on an account the App is not installed on.
    /// Where GitHub or the key refuses, the read runs on the login `gh` holds, as it does without a token.
    fn reads(
        &self,
        account: &str,
        age: Age,
        elsewhere: Elsewhere,
    ) -> Result<Option<String>, AppError> {
        match self.reading(account, age) {
            Ok(token) => Ok(Some(token)),
            Err(AppError::NotInstalled { installed, .. }) => {
                match (elsewhere, installed.first()) {
                    (Elsewhere::Public, Some(other)) => {
                        self.reads(other, age, Elsewhere::Nothing)
                    }
                    _ => Ok(None),
                }
            }
            // Each command would say it at each read; the daemon tells it once a day.
            Err(error @ AppError::NoKey(_)) => Err(error),
            Err(error) => {
                tracing::warn!(account, %error, "gh-app: no reading token, so gh's own login reads");
                Err(error)
            }
        }
    }

    /// git's credential helper `get`: the App's token for the one repository git asks about, where `acts` has the App
    /// push there. git does not tell a push from a fetch, so one login does both.
    ///
    /// It needs `credential.useHttpPath`, so git names the repository. Any other host or protocol gets nothing, nor
    /// does a repository the owner pushes to: git then asks the next helper it is set up with, and in a session, whose
    /// settings drop the owner's, there is none.
    fn credential(
        &self,
        acts: &Result<Acts, ActsError>,
        request: &str,
    ) -> Result<String, AppError> {
        let Some(name) = Fields::of(request).github_repo()? else {
            return Ok(String::new());
        };
        let repo: Repo = name.parse().map_err(|_| AppError::NoPath)?;
        let acts = acts
            .as_ref()
            .map_err(|why| AppError::Acts(why.to_string()))?;
        Ok(match acts.push(&repo) {
            Account::Owner => String::new(),
            Account::App => login(&self.token(&name, Scope::Push)?),
        })
    }

    /// git's credential helper `erase`: GitHub refused the token of `request`, so it is kept no longer.
    fn erase(&self, request: &str) -> Result<(), AppError> {
        let fields = Fields::of(request);
        match (fields.github_repo()?, fields.password()) {
            (Some(repo), Some(token)) => self.forget(&repo, &token),
            _ => Ok(()),
        }
    }
}

/// The App, asking GitHub through `H` at the time `C` tells.
#[derive(Debug)]
pub struct App<H = Curl, C = SystemClock> {
    /// Its config.
    pub config: AppConfig,
    /// The cache of its tokens, beside the key.
    pub cache: TokenCache,
    http: H,
    clock: C,
}

impl App {
    /// The App `config` names, asking GitHub with the system's curl.
    pub fn new(config: AppConfig) -> App {
        App::with(config, Curl::new(), SystemClock)
    }
}

impl<H: Http, C: Clock> App<H, C> {
    /// The App `config` names, asking GitHub through `http` at the time `clock` tells.
    pub fn with(config: AppConfig, http: H, clock: C) -> App<H, C> {
        let folder = config.key.parent().unwrap_or(Path::new("/"));
        let cache = TokenCache::at(folder.join("tokens").join("socket"));
        App {
            config,
            cache,
            http,
            clock,
        }
    }

    /// The installation of `repo`'s owner, once the repository is `owner/name`.
    fn installation(&self, repo: &str) -> Result<u64, AppError> {
        if !REPO.is_match(repo) {
            return Err(AppError::NotRepo(repo.to_owned()));
        }
        self.installed_on(repo.split('/').next().unwrap_or(repo))
    }

    /// The installation on the account `owner`.
    fn installed_on(&self, owner: &str) -> Result<u64, AppError> {
        match self.config.installations.get(&owner.to_lowercase()) {
            Some(installation) => Ok(*installation),
            None => Err(AppError::NotInstalled {
                owner: owner.to_owned(),
                installed: self.config.installations.keys().cloned().collect(),
            }),
        }
    }

    /// The App's key, once it is this user's own plain file at mode 600.
    pub fn key(&self) -> Result<UsableKey<'_>, AppError> {
        AppKey(&self.config.key).usable(getuid())
    }

    /// GitHub's answer for a new token of `repo` alone, asked with a JWT `key` signs, refused unless it is scoped to
    /// exactly that repository and grants exactly what `scope` asks.
    fn mint(
        &self,
        repo: &str,
        scope: Scope,
        installation: u64,
        key: UsableKey<'_>,
    ) -> Result<InstallationToken, AppError> {
        let name = repo.split_once('/').map_or(repo, |(_, name)| name);
        let ask = TokenAsk {
            repositories: Some(vec![name.to_owned()]),
            permissions: scope.asks(),
        };
        let granted = self.granted(&ask, installation, key)?;
        let reaches: Vec<String> = granted
            .repositories
            .iter()
            .map(|r| r.full_name.to_lowercase())
            .collect();
        if reaches != [repo.to_lowercase()] {
            let scope = if reaches.is_empty() {
                "every repository".to_owned()
            } else {
                format!("['{}']", reaches.join("', '"))
            };
            return Err(AppError::Scope {
                scope,
                repo: repo.to_owned(),
            });
        }
        granted.with(scope.asks().granted())
    }

    /// The token GitHub answers `ask` with, asked with a JWT `key` signs.
    fn granted(
        &self,
        ask: &TokenAsk,
        installation: u64,
        key: UsableKey<'_>,
    ) -> Result<InstallationToken, AppError> {
        let headers = self.headers(&format!("Bearer {}", self.jwt(key)?));
        let body = serde_json::to_string(ask).map_err(|source| AppError::Json {
            what: "the token request",
            source,
        })?;
        let url = format!("{API}/app/installations/{installation}/access_tokens");
        let answer = self.http.call("POST", &url, &headers, Some(&body))?;
        serde_json::from_str(&answer.body).map_err(|source| AppError::Answer {
            method: "POST".to_owned(),
            url: url.clone(),
            expected: "token",
            source,
        })
    }

    fn headers(&self, authorization: &str) -> [(&'static str, String); 3] {
        [
            ("Authorization", authorization.to_owned()),
            ("Accept", "application/vnd.github+json".to_owned()),
            ("X-GitHub-Api-Version", API_VERSION.to_owned()),
        ]
    }

    /// The App's JSON Web Token, valid nine minutes, signed with its private `key`.
    pub fn jwt(&self, key: UsableKey<'_>) -> Result<String, AppError> {
        let key = key.path();
        let now = self.clock.now().as_second();
        let head = JwtHead {
            alg: "RS256".to_owned(),
            typ: "JWT".to_owned(),
        };
        let claims = Claims {
            iat: now - JWT_BACKDATED.as_secs(),
            exp: now + JWT_LIVES.as_secs(),
            iss: self.config.id.to_string(),
        };
        let json = |part: Result<String, serde_json::Error>| {
            part.map(|text| URL_SAFE_NO_PAD.encode(text))
                .map_err(|source| AppError::Json {
                    what: "the JWT",
                    source,
                })
        };
        let head = json(serde_json::to_string(&head))?;
        let claims = json(serde_json::to_string(&claims))?;
        let signing = format!("{head}.{claims}");
        let argv = ["openssl", "dgst", "-sha256", "-sign"]
            .map(str::to_owned)
            .into_iter();
        let argv = argv.chain([key.display().to_string()]);
        let command = Command::new(argv, TIMEOUT)
            .env(system_env())
            .input(signing.as_bytes());
        let signed = System::default()
            .run(&command)
            .map_err(|e| AppError::Sign {
                key: key.to_owned(),
                said: e.to_string(),
            })?;
        if !signed.succeeded() {
            return Err(AppError::Sign {
                key: key.to_owned(),
                said: signed.said(),
            });
        }
        Ok(format!(
            "{signing}.{}",
            URL_SAFE_NO_PAD.encode(&signed.stdout)
        ))
    }
}

impl<H: Http, C: Clock> App<H, C> {
    /// The token the cache keeps under `name`, where `age` takes a kept one, else the one `mint` gives, kept there
    /// from now on.
    fn kept_or(
        &self,
        name: &str,
        age: Age,
        mint: impl FnOnce() -> Result<InstallationToken, AppError>,
    ) -> Result<String, AppError> {
        if age == Age::Kept
            && let Some(kept) = self.cache.get(name)
        {
            return Ok(kept);
        }
        let granted = mint()?;
        self.cache
            .put(name, &granted.token, granted.kept_for(self.clock.now())?);
        Ok(granted.token)
    }
}

impl<H: Http, C: Clock> Mint for App<H, C> {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        let installation = self.installation(repo)?;
        let key = self.key()?;
        self.kept_or(&scope.kept_as(repo), Age::Kept, || {
            self.mint(repo, scope, installation, key)
        })
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        let installation = self.installed_on(account)?;
        let key = self.key()?;
        self.kept_or(account, age, || {
            let ask = TokenAsk {
                repositories: None,
                permissions: Permissions::reading(),
            };
            self.granted(&ask, installation, key)?
                .with(Permissions::reading())
        })
    }

    fn forget(&self, repo: &str, token: &str) -> Result<(), AppError> {
        for scope in Scope::ALL {
            self.cache.forget(&scope.kept_as(repo), token);
        }
        Ok(())
    }
}

/// The App this build's `app.toml` names, read at each mint as the Python shim's `_mint` reads it: a config that
/// does not load refuses that mint alone.
impl Mint for Build {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        App::new(AppConfig::load(self)?).token(repo, scope)
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        App::new(AppConfig::load(self)?).reading(account, age)
    }

    fn forget(&self, repo: &str, token: &str) -> Result<(), AppError> {
        App::new(AppConfig::load(self)?).forget(repo, token)
    }
}

/// What git asks its credential helper to do. gitcredentials(7) has a helper ignore any other operation, which leaves
/// room for git to add one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// The credential for the request.
    Get,
    /// git used the credential and it worked.
    Store,
    /// GitHub refused the credential.
    Erase,
    /// An operation this helper does not know, by its name.
    Other(String),
}

impl FromStr for Operation {
    type Err = Infallible;

    fn from_str(name: &str) -> Result<Operation, Infallible> {
        Ok(match name {
            "get" => Operation::Get,
            "store" => Operation::Store,
            "erase" => Operation::Erase,
            other => Operation::Other(other.to_owned()),
        })
    }
}

impl Operation {
    /// Answers git's `request` on `out` with the tokens of `mint`; `acts` says who pushes.
    pub fn answer(
        &self,
        mint: &impl Mint,
        acts: &Result<Acts, ActsError>,
        request: &str,
        out: &mut dyn Write,
    ) -> Result<(), AppError> {
        match self {
            Operation::Get => {
                Ok(out.write_all(mint.credential(acts, request)?.as_bytes())?)
            }
            Operation::Erase => mint.erase(request),
            // store: the token git used was kept when it was minted.
            Operation::Store | Operation::Other(_) => Ok(()),
        }
    }
}
