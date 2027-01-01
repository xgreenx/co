//! `wake.toml`: what a woken member's claude starts with.

use std::{
    collections::BTreeMap,
    fmt,
    sync::LazyLock,
};

use co_core::{
    Build,
    ConfigError,
};
use indexmap::IndexMap;
use serde::{
    Deserialize,
    Serialize,
};

/// The file's name in the build folder.
const FILE: &str = "wake.toml";

/// What every company's wakes have.
#[expect(
    clippy::expect_used,
    reason = "every test of a wake reads the file, which no user can change"
)]
static SHIPPED: LazyLock<WakeServers> = LazyLock::new(|| {
    toml::from_str(include_str!("wake.toml")).expect("the file of this folder reads")
});

/// The name of a tool of claude.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
struct Tool(String);

/// A name with another one behind it, or an option.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is no tool's name: letters, digits, `_` and `-`, the first one a letter")]
struct NoTool(String);

impl TryFrom<String> for Tool {
    type Error = NoTool;

    fn try_from(name: String) -> Result<Tool, NoTool> {
        let plain = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        match plain && name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            true => Ok(Tool(name)),
            false => Err(NoTool(name)),
        }
    }
}

/// `wake.toml`: the tools a wake starts without, and the tool servers it hands to claude, by name. Every process of the
/// Mac's user can read a claude's arguments, so a server's token comes from its `headers_helper` and never stands here, in a
/// `url` neither.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WakeServers {
    #[serde(default, rename = "server")]
    servers: BTreeMap<String, WakeServer>,
    /// Whether a wake starts without the tool.
    #[serde(default)]
    unused_tools: IndexMap<Tool, bool>,
}

/// An MCP server that runs already and answers over HTTP.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct WakeServer {
    url: String,
    /// The command that prints the request headers; claude reads `${HOME}` in it.
    headers_helper: Option<String>,
}

/// The text claude's `--mcp-config` takes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct McpConfig<'s> {
    mcp_servers: BTreeMap<&'s str, Entry<'s>>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Entry<'s> {
    #[serde(rename_all = "camelCase")]
    Http {
        url: &'s str,
        #[serde(skip_serializing_if = "Option::is_none")]
        headers_helper: Option<&'s str>,
    },
}

impl WakeServers {
    /// The servers in `build`; none without the file.
    pub fn of(build: &Build) -> Result<WakeServers, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// The tools of claude that a wake starts without: those of every company, but for what this one says of a tool.
    pub fn unused_tools(&self) -> Vec<&str> {
        let mut tools: IndexMap<&Tool, bool> = IndexMap::new();
        for file in [&*SHIPPED, self] {
            tools.extend(
                file.unused_tools
                    .iter()
                    .map(|(tool, unused)| (tool, *unused)),
            );
        }
        let unused = tools.into_iter().filter(|(_, unused)| *unused);
        unused.map(|(Tool(name), _)| name.as_str()).collect()
    }

    /// The servers' names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.servers.keys().map(String::as_str)
    }

    /// Whether a wake is handed no server.
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }
}

impl<'s> From<&'s WakeServer> for Entry<'s> {
    fn from(server: &'s WakeServer) -> Entry<'s> {
        Entry::Http {
            url: &server.url,
            headers_helper: server.headers_helper.as_deref(),
        }
    }
}

/// The JSON claude's `--mcp-config` takes.
impl fmt::Display for WakeServers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mcp_servers = self
            .servers
            .iter()
            .map(|(name, server)| (name.as_str(), server.into()))
            .collect();
        let text =
            serde_json::to_string(&McpConfig { mcp_servers }).map_err(|_| fmt::Error)?;
        f.write_str(&text)
    }
}
