//! Whether a session that starts now gets the tools of an MCP server on this machine.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    RunError,
};
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

/// Claude Code's own file, in the home, with the entry of each server.
const ENTRIES: &str = ".claude.json";
/// Claude Code's settings, in the home.
const SETTINGS: &str = ".claude/settings.json";
/// How long the server has to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// The server, and what a session needs to reach it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct McpServer {
    written: Written,
    /// The host of its address.
    host: String,
}

/// The settings as they are written.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    /// The name of its entry.
    entry: String,
    /// Its address.
    url: String,
    /// The program that gives its headers, a path in the main checkout.
    helper: String,
    /// The HTTP status it answers a request without those headers with.
    answers: u16,
    /// Other entries that have to be there.
    #[serde(default)]
    beside: Vec<String>,
    /// How each part is mended, which ends what is told.
    mend: String,
}

/// An address that names no host.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is no address of an MCP server, such as \"http://127.0.0.1:9020/mcp\"")]
pub struct NoAddress(String);

impl TryFrom<Written> for McpServer {
    type Error = NoAddress;

    fn try_from(written: Written) -> Result<McpServer, NoAddress> {
        let rest = ["http://", "https://"]
            .iter()
            .find_map(|scheme| written.url.strip_prefix(scheme));
        let host = rest.and_then(|rest| rest.split([':', '/']).next());
        match host.filter(|host| !host.is_empty()) {
            Some(host) => Ok(McpServer {
                host: host.to_owned(),
                written,
            }),
            None => Err(NoAddress(written.url)),
        }
    }
}

/// Why nobody can tell whether a session gets the server.
#[derive(Debug, thiserror::Error)]
pub enum McpServerError {
    /// A file of Claude Code's was not read.
    #[error("~/{file}: {source}")]
    Unread {
        /// The file.
        file: &'static str,
        /// Why.
        source: io::Error,
    },
    /// A file of Claude Code's has another shape. What it holds may be a key, so only the place is told.
    #[error("~/{file} does not read at line {line}, column {column}")]
    Shape {
        /// The file.
        file: &'static str,
        /// Where.
        line: usize,
        /// Where in the line.
        column: usize,
    },
    /// The program that asks the server did not run.
    #[error(transparent)]
    Ask(#[from] RunError),
}

/// What is read of [`ENTRIES`].
#[derive(Default, Deserialize)]
struct Entries {
    #[serde(default, rename = "mcpServers")]
    servers: BTreeMap<String, Entry>,
}

/// A server's entry.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    r#type: Option<String>,
    url: Option<String>,
    headers_helper: Option<String>,
}

/// What is read of [`SETTINGS`].
#[derive(Default, Deserialize)]
struct ClaudeSettings {
    #[serde(default)]
    env: Proxied,
}

/// The variable that keeps a host from the proxy.
#[derive(Default, Deserialize)]
struct Proxied {
    #[serde(rename = "NO_PROXY")]
    direct: Option<String>,
}

impl McpServer {
    /// The document `file` of `home`; an empty one where it is not there.
    fn read<T: DeserializeOwned + Default>(
        home: &Path,
        file: &'static str,
    ) -> Result<T, McpServerError> {
        let text = fs::read_to_string(home.join(file)).if_there();
        let Some(text) =
            text.map_err(|source| McpServerError::Unread { file, source })?
        else {
            return Ok(T::default());
        };
        serde_json::from_str(&text).map_err(|error| McpServerError::Shape {
            file,
            line: error.line(),
            column: error.column(),
        })
    }

    /// The HTTP status it answers a request without its headers with; `000` where nothing answers.
    fn status(&self, runner: &dyn CommandRunner, env: &Env) -> Result<String, RunError> {
        let most = ANSWER.as_secs().to_string();
        // -q first: no ~/.curlrc, which could send the call elsewhere.
        let argv = ["curl", "-q", "--silent", "--max-time", &most];
        let shows = [
            "--output",
            "/dev/null",
            "--write-out",
            "%{http_code}",
            &self.written.url,
        ];
        let argv = argv.into_iter().chain(shows).map(str::to_owned);
        let done = runner.run(&Command::new(argv, ANSWER * 2).env(env.clone()))?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// A line for each part that a session of `home` lacks to reach it, its helper in the checkout `main`; empty where
    /// it lacks none.
    pub(crate) fn lacking(
        &self,
        home: &Path,
        main: &Path,
        runner: &dyn CommandRunner,
        env: &Env,
    ) -> Result<String, McpServerError> {
        let McpServer { written, host } = self;
        let Written {
            entry: name,
            url,
            answers,
            ..
        } = written;
        let helper = main.join(&written.helper).display().to_string();
        let Entries { servers } = McpServer::read(home, ENTRIES)?;
        let settings: ClaudeSettings = McpServer::read(home, SETTINGS)?;
        let status = self.status(runner, env)?;

        let mut lines = Vec::new();
        let stands = servers.get(name).is_some_and(|entry| {
            entry.r#type.as_deref() == Some("http")
                && entry.url.as_ref() == Some(url)
                && entry.headers_helper.as_ref() == Some(&helper)
        });
        if !stands {
            lines.push(format!(
                "- The entry `{name}` in `~/{ENTRIES}` is missing, or is not of type http at {url} with the helper {helper}."
            ));
        }
        for other in written
            .beside
            .iter()
            .filter(|other| !servers.contains_key(*other))
        {
            lines.push(format!(
                "- The entry `{other}` is missing in `~/{ENTRIES}`."
            ));
        }
        let direct = settings.env.direct.unwrap_or_default();
        if !direct.split(',').any(|direct| direct.trim() == host) {
            lines.push(format!(
                "- `NO_PROXY` in the `env` of `~/{SETTINGS}` lacks `{host}`, so no session reaches `{name}`."
            ));
        }
        if status != answers.to_string() {
            lines.push(format!(
                "- `{name}` answers {status} at {url}, not {answers}."
            ));
        }
        if lines.is_empty() {
            return Ok(String::new());
        }
        lines.insert(
            0,
            "A session that starts now lacks a part of the MCP servers:".to_owned(),
        );
        lines.push(written.mend.clone());
        Ok(lines.join("\n"))
    }
}
