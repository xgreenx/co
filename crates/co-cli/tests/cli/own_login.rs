//! What the leads hear when the App that `app.toml` names gives the daemon no reading token.

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use co_cli::cmd::reading::AppReads;
use co_command::ghapp::{Age, AppError, Mint, Scope};
use co_core::Build;
use co_github::ReadTokens as _;
use co_watch::duty::Duty as _;
use co_watch::ownlogin::{OwnLogin, OwnLoginTold, Refused};
use jiff::Timestamp;

/// An App that answers so on every account.
struct App(fn() -> AppError);

impl Mint for App {
    fn token(&self, _: &str, _: Scope) -> Result<String, AppError> {
        Err(self.0())
    }

    fn reading(&self, _: &str, _: Age) -> Result<String, AppError> {
        Err(self.0())
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// What the leads hear after one read of `acme` with `app`, where the company has an App or `named` none.
fn told(app: fn() -> AppError, named: bool) -> Result<Vec<String>, Box<dyn Error>> {
    let build = tempfile::tempdir()?;
    if named {
        fs::write(build.path().join("app.toml"), "no = [toml")?;
    }
    let refused = Refused::default();
    let reads = AppReads {
        build: Build::at(build.path()),
        app: Arc::new(App(app)),
        refused: refused.clone(),
    };
    assert_eq!(reads.token("acme"), None);
    let tells = OwnLogin { refused }.pass(&mut OwnLoginTold::default(), Timestamp::UNIX_EPOCH)?;
    Ok(tells.into_iter().map(|tell| tell.text).collect())
}

/// Breaks: note no refusal; pass over a key that is gone; tell of an account that the App is not installed on; or of a
/// company without an App.
#[test]
fn a_key_that_is_gone_is_told_and_an_account_without_the_app_is_not() -> Result<(), Box<dyn Error>> {
    let gone = || AppError::NoKey(PathBuf::from("keys/app.pem"));
    let texts = told(gone, true)?;
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(
        texts[0].contains("`acme`") && texts[0].contains("keys/app.pem"),
        "{texts:?}"
    );
    assert_eq!(told(gone, false)?, Vec::<String>::new());
    let elsewhere = || AppError::NotInstalled {
        owner: "acme".to_owned(),
        installed: Vec::new(),
    };
    assert_eq!(told(elsewhere, true)?, Vec::<String>::new());
    assert_eq!(told(|| AppError::NoEnd, true)?.len(), 2);
    Ok(())
}
