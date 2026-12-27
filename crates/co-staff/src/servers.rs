//! `wake.toml`: what a woken member's claude starts with.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    Build,
    ConfigError,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The file's name in the build folder.
const FILE: &str = "wake.toml";

/// `wake.toml`: the tool servers a wake hands to claude, by name. Every process of the Mac's user can read a claude's
/// arguments, so a server's token comes from its `headers_helper` and never stands here, in a `url` neither.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WakeServers {
    #[serde(default, rename = "server")]
    servers: BTreeMap<String, WakeServer>,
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

    /// Their names.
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
