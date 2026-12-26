//! `co slack key`: the application's three secrets go from the owner's hand into its folder.

use std::{
    fmt::Display,
    fs::{
        self,
        Permissions,
    },
    io,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::ExitCode,
};

use co_core::Refusal;
use co_reader::{
    API_KEY,
    ApiKey,
};
use co_slack::{
    APP_TOKEN,
    BOT_TOKEN,
    SlackToken,
};
use co_sys::OwnFolder as _;

use super::application::refused;
use crate::{
    Context,
    cmd::{
        msg::Print as _,
        page::secret::typed,
    },
};

/// The application's secrets as somebody typed them; none for one that stays as it is.
pub struct SlackKeys {
    /// Its token that opens the connection.
    app: Option<SlackToken>,
    /// Its token that reads and posts.
    bot: Option<SlackToken>,
    /// The key that pays for its answers.
    key: Option<ApiKey>,
}

impl SlackKeys {
    /// Asks for each at the terminal and keeps it in the application's folder, in place of an earlier one.
    pub(crate) fn renew(ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let folder = ctx.company.home()?.slack_dir();
        ctx.out
            .print("An empty line keeps the secret that is there.\n")?;
        let keys = SlackKeys::asked(&folder, |what| typed(&what, ctx.out))?;
        keys.write(&folder)
            .map_err(|error| refused(&format_args!("{}: {error}", folder.display())))?;
        ctx.out
            .print("kept: the application takes them when it next starts\n")?;
        Ok(ExitCode::SUCCESS)
    }

    /// The secrets that `ask` answers, each checked before the next is asked for. An empty answer stands for the one
    /// that `folder` holds.
    pub fn asked(
        folder: &Path,
        mut ask: impl FnMut(&str) -> Result<String, Refusal>,
    ) -> Result<SlackKeys, Refusal> {
        let mut new = |what, file| {
            let text = ask(what)?;
            match text.trim().is_empty() {
                false => Ok(Some(text)),
                true if folder.join(file).is_file() => Ok(None),
                true => Err(refused(&format_args!("{file}: there is none yet to keep"))),
            }
        };
        let app = new("The application's app-level token, xapp-…", APP_TOKEN)?;
        let app = app
            .map(|text| SlackToken::app(&text))
            .transpose()
            .map_err(wrong)?;
        let bot = new("Its bot token, xoxb-…", BOT_TOKEN)?;
        let bot = bot
            .map(|text| SlackToken::bot(&text))
            .transpose()
            .map_err(wrong)?;
        let key = new("The API key that pays for its answers", API_KEY)?;
        let key = key
            .map(|text| text.parse::<ApiKey>())
            .transpose()
            .map_err(wrong)?;
        Ok(SlackKeys { app, bot, key })
    }

    /// Writes them into `folder`, which this account alone may open from then on.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        folder.make_own()?;
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
        for token in [&self.app, &self.bot].into_iter().flatten() {
            token.keep(folder)?;
        }
        self.key.iter().try_for_each(|key| key.keep(folder))
    }
}

/// The refusal of a secret, for `error`.
fn wrong(error: impl Display) -> Refusal {
    refused(&error)
}
