//! Kimi's report of its plan's usage. The CLI prints none outside its interactive `/usage` panel, so the read starts
//! `kimi web --json` on a free loopback port and asks it for what that panel reads, with the bearer token the server
//! made for this run alone. The server signs its request to Kimi with the member's own sign-in, which never leaves it.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use co_core::{LimitWindow, PlanLimit};
use jiff::Timestamp;
use serde::Deserialize;

use crate::usage::{Asked, ReadUsage, USAGE_WITHIN, UsageRead};
use crate::{AdapterError, Vendor};

/// The route of `kimi web` its `/usage` panel reads.
const ROUTE: &str = "/api/v1/oauth/usage";

/// How many header lines the server's answer may carry.
const HEADERS: usize = 32;

/// The origin a loopback `kimi web` serves, before its port.
const LOOPBACK: &str = "http://127.0.0.1:";

/// The line `kimi web --json` prints once it listens: where it serves, and the bearer token its routes take, made for
/// this run. Kimi takes the next port when the one it was given is busy, and names it here.
#[derive(Deserialize)]
struct Ready {
    origin: String,
    token: String,
}

impl Ready {
    /// The loopback port it serves on; none for any other origin, which the token never goes to.
    fn port(&self) -> Option<u16> {
        self.origin.strip_prefix(LOOPBACK)?.parse().ok()
    }
}

/// Every answer of `kimi web`'s routes.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    msg: String,
    data: Option<Managed>,
}

/// The usage route's data: the plan's quota, or with a `kind` other than `ok` why there is none.
#[derive(Deserialize)]
struct Managed {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    message: String,
    quota: Option<Quota>,
}

/// The plan's quota: its limits; the booster wallet beside them is not read.
#[derive(Deserialize)]
struct Quota {
    usages: Usages,
}

/// The plan's limits: 5 hours, 7 days, and the month's, in all and for code.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usages {
    limit5h: Option<Window>,
    limit7d: Option<Window>,
    month_total: Option<Window>,
    month_code: Option<Window>,
}

/// One limit: the share of it used, and when it resets.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_ratio: Option<f64>,
    reset_at: Option<String>,
}

impl Window {
    /// The limit it states over `group` in `window`; none without a share.
    fn limit(&self, group: &str, window: LimitWindow) -> Option<PlanLimit> {
        Some(PlanLimit {
            group: group.to_owned(),
            window,
            used: self.used_ratio?,
            reset: self
                .reset_at
                .as_deref()
                .and_then(|reset| reset.parse::<Timestamp>().ok()),
        })
    }
}

/// `kimi web`'s answer for the plan's usage.
pub struct WebUsage {
    pub(crate) executable: PathBuf,
}

impl WebUsage {
    /// The plan's limits in `answer`, the usage route's body: 5 hours first, then 7 days, then the month's.
    pub fn limits(answer: &str) -> Result<Vec<PlanLimit>, String> {
        let envelope: Envelope = serde_json::from_str(answer).map_err(|error| error.to_string())?;
        let Some(managed) = envelope.data else {
            return Err(format!("kimi web answered no usage: {}", envelope.msg));
        };
        if managed.kind != "ok" {
            return Err(format!("kimi answered no usage: {}", managed.message));
        }
        let usages = managed.quota.ok_or("kimi's answer names no quota")?.usages;
        Ok([
            (&usages.limit5h, "", LimitWindow::FiveHours),
            (&usages.limit7d, "", LimitWindow::Week),
            (&usages.month_total, "", LimitWindow::Month),
            (&usages.month_code, "code", LimitWindow::Month),
        ]
        .into_iter()
        .filter_map(|(found, group, window)| found.as_ref()?.limit(group, window))
        .collect())
    }

    /// The body of `GET` [`ROUTE`] on the server at `port`, asked with `token`.
    fn ask(port: u16, token: &str) -> Result<String, String> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut stream = TcpStream::connect_timeout(&address, USAGE_WITHIN).map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(USAGE_WITHIN))
            .and_then(|()| stream.set_write_timeout(Some(USAGE_WITHIN)))
            .map_err(|error| error.to_string())?;
        // HTTP/1.0, so the server answers with one plain body and closes.
        let request =
            format!("GET {ROUTE} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|error| error.to_string())?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).map_err(|error| error.to_string())?;
        let mut headers = [httparse::EMPTY_HEADER; HEADERS];
        let mut response = httparse::Response::new(&mut headers);
        let httparse::Status::Complete(head) = response.parse(&answer).map_err(|error| error.to_string())? else {
            return Err("the server's answer ended inside its head".to_owned());
        };
        let body = String::from_utf8_lossy(&answer[head..]).trim().to_owned();
        match response.code {
            Some(200) => Ok(body),
            code => Err(format!("the server answered {code:?}")),
        }
    }
}

impl ReadUsage for WebUsage {
    fn read(&self, home: &Path, env: &[(&'static str, String)]) -> Result<UsageRead, AdapterError> {
        let failed = |why: String| AdapterError::Usage {
            vendor: Vendor::Kimi,
            why,
        };
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|error| failed(format!("no loopback port is free: {error}")))?
            .port();
        let argv: [OsString; 5] = [
            self.executable.clone().into(),
            "web".into(),
            "--json".into(),
            "--port".into(),
            port.to_string().into(),
        ];
        let server = Asked::start(Vendor::Kimi, &argv, home, env)?;
        let ready: Ready = serde_json::from_str(&server.line()?)
            .map_err(|error| failed(format!("kimi web's first line names no bearer token: {error}")))?;
        let served = ready.port().ok_or_else(|| {
            failed(format!(
                "kimi web serves {:?}, not this machine's loopback",
                ready.origin
            ))
        })?;
        let answer = WebUsage::ask(served, &ready.token).map_err(failed)?;
        drop(server);
        let limits = WebUsage::limits(&answer).map_err(failed)?;
        Ok(UsageRead { limits, answer })
    }
}
