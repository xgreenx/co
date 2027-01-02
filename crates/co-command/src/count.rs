//! How many tokens a text takes, as Claude's API counts them. The count is free and runs no model.

use std::{
    ffi::OsStr,
    io::{
        self,
        Write as _,
    },
    path::Path,
    time::Duration,
};

use co_core::{
    CommandRunner,
    Env,
    RunError,
};
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::curl::CurlCall;

/// Where the tokens of a request are counted.
const COUNT: &str = "https://api.anthropic.com/v1/messages/count_tokens";
/// The version of the API that this reads.
const VERSION: &str = "anthropic-version: 2023-06-01";
/// What the API wants beside the token of a sign-in.
const SIGNED_IN: &str = "anthropic-beta: oauth-2025-04-20";
/// The most bytes of a count.
const LONGEST: u64 = 64 * 1024;

/// Why the tokens of a request are not known. It quotes nothing of the request.
#[derive(Debug, Error)]
pub enum Uncounted {
    /// The request did not go to the disk, from which curl reads it.
    #[error("the request did not write: {0}")]
    Disk(#[from] io::Error),
    /// The request or the count is no JSON.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// curl did not run.
    #[error("{0}")]
    Run(#[from] RunError),
    /// The API was not reached, or refused.
    #[error("{0}")]
    Refused(String),
    /// The settings name no sign-in.
    #[error("no sign-in to Claude is set")]
    NoSignIn,
}

/// What the API counted.
#[derive(Deserialize)]
struct Counted {
    input_tokens: u64,
}

/// A text as the one message of a request.
#[derive(Serialize)]
pub struct TextRequest<'t> {
    model: &'t str,
    messages: [UserText<'t>; 1],
}

#[derive(Serialize)]
struct UserText<'t> {
    role: &'static str,
    content: &'t str,
}

impl<'t> TextRequest<'t> {
    /// `text` as `model` would read it.
    pub fn of(model: &'t str, text: &'t str) -> TextRequest<'t> {
        TextRequest {
            model,
            messages: [UserText {
                role: "user",
                content: text,
            }],
        }
    }
}

/// A call that counts the tokens of a request.
pub struct CountCall {
    call: CurlCall,
    within: Duration,
}

impl CountCall {
    /// One that signs in with `header`, by the curl at `program`, and takes `within` at most.
    pub fn signed(header: &str, program: &Path, within: Duration) -> CountCall {
        let call = CurlCall::to(COUNT, within)
            .by(program)
            .flag("fail")
            .text("proto", "=https")
            .text("header", header)
            .text("header", VERSION)
            .text("header", "content-type: application/json")
            .number("max-filesize", LONGEST);
        CountCall { call, within }
    }

    /// One that signs in and goes its way as a claude does that starts with `env`.
    pub fn as_claude(
        env: &Env,
        program: &Path,
        within: Duration,
    ) -> Result<CountCall, Uncounted> {
        let set =
            |name: &str| env.0.get(OsStr::new(name)).map(|set| set.to_string_lossy());
        let token = set("CLAUDE_CODE_OAUTH_TOKEN").ok_or(Uncounted::NoSignIn)?;
        let header = format!("authorization: Bearer {token}");
        let mut count =
            CountCall::signed(&header, program, within).with("header", SIGNED_IN);
        for (name, setting) in
            [("HTTPS_PROXY", "proxy"), ("NODE_EXTRA_CA_CERTS", "cacert")]
        {
            if let Some(value) = set(name) {
                count = count.with(setting, &value);
            }
        }
        Ok(count)
    }

    fn with(self, name: &str, value: &str) -> CountCall {
        CountCall {
            call: self.call.text(name, value),
            ..self
        }
    }

    /// The same with one more try where the first did not go through.
    pub fn twice(self) -> CountCall {
        CountCall {
            call: self.call.number("retry", 1),
            ..self
        }
    }

    /// How many tokens `request` takes, which `runner` asks. It lies in `folder` meanwhile.
    pub fn count(
        self,
        request: &impl Serialize,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<u64, Uncounted> {
        // curl reads the request from here; it goes with `body`.
        let mut body = NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut body, request)?;
        body.flush()?;
        let command = self
            .call
            .text("data-binary", &format!("@{}", body.path().display()))
            // Time for a second try.
            .command(self.within.saturating_add(Duration::from_secs(5)))
            .cwd(folder)
            .env(Env::system());
        let done = runner.run(&command)?;
        if !done.succeeded() {
            let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
            return Err(Uncounted::Refused(said));
        }
        let Counted { input_tokens } = serde_json::from_slice(&done.stdout)?;
        Ok(input_tokens)
    }
}
