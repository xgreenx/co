//! `co slack key`: the application's three secrets go from the owner's hand into its folder.

use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::Path;
use std::process::ExitCode;

use co_core::Refusal;
use co_reader::ApiKey;
use co_slack::SlackTokens;

use super::application::refused;
use crate::Context;
use crate::cmd::msg::Print as _;
use crate::cmd::page::secret::typed;

/// The application's secrets, each of its kind.
pub struct SlackKeys {
    /// Its tokens in Slack.
    pub tokens: SlackTokens,
    /// The key that pays for its answers.
    pub key: ApiKey,
}

impl SlackKeys {
    /// Asks for each at the terminal.
    pub(super) fn typed(ctx: &mut Context<'_>) -> Result<SlackKeys, Refusal> {
        let mut ask = |what: &str| typed(&what, ctx.out).map_err(|error| refused(&error));
        let app = ask("The application's app-level token, xapp-…")?;
        let bot = ask("Its bot token, xoxb-…")?;
        let key = ask("The API key that pays for its answers")?;
        Ok(SlackKeys {
            tokens: SlackTokens::of(&app, &bot).map_err(|error| refused(&error))?,
            key: key.parse().map_err(|error| refused(&error))?,
        })
    }

    /// Keeps them in the application's folder, in place of earlier ones.
    pub(super) fn keep(&self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let folder = ctx.company.home()?.slack_dir();
        self.write(&folder)
            .map_err(|error| refused(&format_args!("{}: {error}", folder.display())))?;
        ctx.out
            .print("kept: the application takes them when it next starts\n")?;
        Ok(ExitCode::SUCCESS)
    }

    /// Writes them into `folder`, which this account alone may open from then on.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
        self.tokens.keep(folder)?;
        self.key.keep(folder)
    }
}
