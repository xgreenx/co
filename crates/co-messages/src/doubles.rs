//! What a suite puts in the daemon's place where a message is sent or an act pressed: GitHub, the finder of credentials
//! and the look at who hears.

use co_core::{
    PullRequestRef,
    Refusal,
    RunRef,
};
use co_github::RunStand;

use crate::{
    messages::record::{
        Ending,
        Settling,
    },
    msg::wait::{
        Heard,
        Hearing,
    },
    send::{
        Secrets,
        Settlements,
    },
};

/// GitHub where every pull request is open and no run has started.
#[derive(Debug)]
pub struct OpenPrs;

impl Settlements for OpenPrs {
    fn settled(&self, _: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        Ok(None)
    }

    fn settling(&self, _: &PullRequestRef) -> Result<Option<Settling>, Refusal> {
        Ok(None)
    }

    fn run(&self, _: &RunRef) -> Result<RunStand, Refusal> {
        Ok(RunStand::default())
    }
}

/// A look at who hears that nothing may ask for: a send asks only while a wait is parked.
#[derive(Debug)]
pub struct Unasked;

impl Hearing for Unasked {
    #[expect(
        clippy::panic,
        reason = "a suite that parks no wait fails where one is asked for"
    )]
    fn look(&self) -> Box<dyn Heard + '_> {
        panic!("asked who hears with no wait parked")
    }
}

/// No text holds a credential.
#[derive(Debug)]
pub struct NoSecret;

impl Secrets for NoSecret {
    fn secret(&self, _: &str) -> Option<String> {
        None
    }
}

/// A text with the word `password` holds a credential.
#[derive(Debug)]
pub struct Password;

impl Secrets for Password {
    fn secret(&self, text: &str) -> Option<String> {
        text.contains("password").then(|| "pass…".to_owned())
    }
}

/// A text with `ghp_planted` holds a credential.
#[derive(Debug)]
pub struct Planted;

impl Secrets for Planted {
    fn secret(&self, text: &str) -> Option<String> {
        text.contains("ghp_planted").then(|| "ghp_…".to_owned())
    }
}
