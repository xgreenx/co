//! Codex's report of its plan's usage: `codex app-server` asked over its stdio for `account/rateLimits/read`, the
//! request its own status panel answers from. Codex signs the request with the member's sign-in in its home.

use std::{
    ffi::OsString,
    path::Path,
};

use co_core::{
    LimitWindow,
    PlanLimit,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    AdapterError,
    Vendor,
    usage::{
        Asked,
        NoUsage,
        ReadUsage,
        UsageRead,
    },
};

/// The request's id; the server answers it by the same.
const READ: u32 = 1;

/// Minutes in the windows a plan line shows: five hours and seven days. A longer one counts as the month's.
const FIVE_HOURS: u64 = 5 * 60;
const WEEK: u64 = 7 * 24 * 60;

/// A request or notice to the server.
#[derive(Serialize)]
struct Request<'a, P> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u32>,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<P>,
}

/// `initialize`'s params: who asks.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Initialize<'a> {
    client_info: ClientInfo<'a>,
}

#[derive(Serialize)]
struct ClientInfo<'a> {
    name: &'a str,
    version: &'a str,
}

/// Any line the server prints, by the request it answers; none for a notice.
#[derive(Deserialize)]
struct Numbered {
    id: Option<u32>,
}

/// The server's answer to the read.
#[derive(Deserialize)]
struct Answer {
    result: Option<RateLimitsRead>,
    error: Option<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(default)]
    message: String,
}

/// The answer to `account/rateLimits/read`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitsRead {
    rate_limits: Snapshot,
}

/// The plan's limits: the shorter window first, then the longer.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    limit_name: Option<String>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

/// One limit: the share of it used in percent, its span in minutes, and when it resets.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f64,
    window_duration_mins: Option<u64>,
    resets_at: Option<Reset>,
}

/// When a limit resets: seconds since 1970, or an RFC 3339 time.
#[derive(Deserialize)]
#[serde(untagged)]
enum Reset {
    Seconds(i64),
    Text(String),
}

impl Reset {
    fn at(&self) -> Option<Timestamp> {
        match self {
            Reset::Seconds(seconds) => Timestamp::from_second(*seconds).ok(),
            Reset::Text(text) => text.parse().ok(),
        }
    }
}

impl Window {
    /// The limit it states over `group`; none for a window of no span.
    fn limit(&self, group: &str) -> Option<PlanLimit> {
        let window = match self.window_duration_mins? {
            0 => return None,
            minutes if minutes <= FIVE_HOURS => LimitWindow::FiveHours,
            minutes if minutes <= WEEK => LimitWindow::Week,
            _ => LimitWindow::Month,
        };
        Some(PlanLimit {
            group: group.to_owned(),
            window,
            used: self.used_percent / 100.0,
            reset: self.resets_at.as_ref().and_then(Reset::at),
        })
    }
}

/// `codex app-server`'s answer for the plan's usage.
pub struct ServerUsage {
    pub(crate) executable: String,
    pub(crate) switches: Vec<String>,
}

impl ServerUsage {
    /// The plan's limits in `answer`, the server's line answering the read; the shorter window first.
    pub fn limits(answer: &str) -> Result<Vec<PlanLimit>, NoUsage> {
        let answer: Answer = serde_json::from_str(answer)?;
        if let Some(failure) = answer.error {
            return Err(NoUsage::Refused(failure.message));
        }
        let snapshot = answer.result.ok_or(NoUsage::Unnamed("limits"))?.rate_limits;
        let group = snapshot.limit_name.unwrap_or_default();
        Ok([&snapshot.primary, &snapshot.secondary]
            .into_iter()
            .filter_map(|window| window.as_ref()?.limit(&group))
            .collect())
    }

    /// One request as a line of the server's stdin.
    #[expect(clippy::expect_used, reason = "strings and numbers always serialize")]
    fn line<P: Serialize>(id: Option<u32>, method: &str, params: Option<P>) -> String {
        serde_json::to_string(&Request { id, method, params })
            .expect("a request of strings and numbers serializes")
    }
}

impl ReadUsage for ServerUsage {
    fn read(
        &self,
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<UsageRead, AdapterError> {
        let failed = |why| AdapterError::Usage {
            vendor: Vendor::Codex,
            why,
        };
        let mut argv: Vec<OsString> = vec!["app-server".into()];
        argv.extend(self.switches.iter().map(OsString::from));
        let mut server =
            Asked::start(Vendor::Codex, (self.executable.as_ref(), &argv), home, env)?;
        let hello = Initialize {
            client_info: ClientInfo {
                name: "co",
                version: env!("CARGO_PKG_VERSION"),
            },
        };
        server.write(&ServerUsage::line(Some(0), "initialize", Some(hello)))?;
        server.write(&ServerUsage::line::<()>(None, "initialized", None))?;
        server.write(&ServerUsage::line::<()>(
            Some(READ),
            "account/rateLimits/read",
            None,
        ))?;
        let answer = loop {
            let line = server.line()?;
            if serde_json::from_str::<Numbered>(&line)
                .is_ok_and(|numbered| numbered.id == Some(READ))
            {
                break line;
            }
        };
        drop(server);
        let limits = ServerUsage::limits(&answer).map_err(failed)?;
        Ok(UsageRead { limits, answer })
    }
}
