//! `page.switches`: whether all work stands still, and whether this machine builds quietly.

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    IfThere as _,
    Refusal,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::members::KeptStaff;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

/// `page.switches`: how the company's own switches stand.
pub struct SwitchesRoute;

impl Route for SwitchesRoute {
    const NAME: &'static str = "page.switches";
    type Ask = ();
    type Answer = Switches;
    const WRITES: bool = false;
}

/// How they stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches {
    /// Since when the owner has all work stopped; none while it goes on.
    pub stopped: Option<At>,
    /// Whether this machine builds quietly; none for a company whose settings name no file for it.
    pub quiet: Option<Quiet>,
}

/// Whether this machine builds one thing at a time, slowly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    /// Since when it does; none at full speed.
    pub since: Option<At>,
}

/// The `page.switches` route's handler.
pub struct Switched {
    /// The members, whose log holds the owner's stop.
    pub staff: Arc<KeptStaff>,
    /// The file the builds go quietly by while it stands, as the settings name it.
    pub quiet: Option<PathBuf>,
}

impl Serves for Switched {
    type Route = SwitchesRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Switches, Refusal> {
        Ok(Switches {
            stopped: self
                .staff
                .read(|_, roster| roster.hold.as_ref().map(|hold| hold.at))?,
            quiet: self.quiet()?,
        })
    }
}

impl Switched {
    /// How quiet stands by its file; refused where the file cannot be looked at.
    fn quiet(&self) -> Result<Option<Quiet>, Refusal> {
        let Some(file) = &self.quiet else {
            return Ok(None);
        };
        let written = fs::metadata(file)
            .and_then(|file| file.modified())
            .if_there()
            .map_err(|error| {
                Refusal::new(format!(
                    "whether the builds go quietly is not read: {error}"
                ))
            })?;
        let Some(written) = written else {
            return Ok(Some(Quiet { since: None }));
        };
        let since = Timestamp::try_from(written).map_err(|error| {
            Refusal::new(format!(
                "since when the builds go quietly is not read: {error}"
            ))
        })?;
        Ok(Some(Quiet {
            since: Some(since.into()),
        }))
    }
}
