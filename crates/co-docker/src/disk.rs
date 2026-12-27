//! Docker's own disk. What is deleted in it stays taken from the machine until Docker gives the space back.

use std::{
    fmt,
    str::FromStr,
    time::Duration,
};

use co_core::RunError;
use serde::{
    Deserialize,
    Serialize,
};

use crate::containers::{
    Docker,
    DockerError,
    LOOK,
};

/// How long the giving back may take where nothing waits on it.
pub const UNHURRIED: Duration = Duration::from_secs(600);

/// The image `fstrim` runs from.
pub const TRIMMER: &str =
    "rust@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578";

/// `fstrim` over Docker's folder: it tells the disk below which blocks are free, and changes no file. Only an image that
/// is here already runs, without a network, over a folder it cannot write to, with the one right the call needs.
const TRIM: [&str; 17] = [
    "run",
    "--rm",
    "--pull=never",
    "--network=none",
    "--read-only",
    "--user",
    "0",
    "--cap-drop=ALL",
    "--cap-add=SYS_ADMIN",
    "--security-opt=no-new-privileges",
    "--mount",
    "type=bind,source=/var/lib/docker,target=/disk,readonly",
    "--entrypoint",
    "/usr/sbin/fstrim",
    TRIMMER,
    "--verbose",
    "/disk",
];

/// What came back from Docker to the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaveBack {
    /// So many bytes.
    Bytes(u64),
    /// Nothing, and why.
    Nothing(String),
}

/// Why Docker gave nothing back.
#[derive(Debug, thiserror::Error)]
pub enum TrimError {
    /// The call failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// It ended without the number of bytes.
    #[error("fstrim named no bytes: {0:?}")]
    Unread(String),
}

/// What Docker keeps of one type.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Kept {
    /// The type, as Docker names it: `Images`, `Containers`, `Local Volumes`, `Build Cache`.
    #[serde(rename = "Type")]
    pub kind: String,
    /// How much it is.
    pub size: Size,
}

/// A size as Docker counts it, in GB of 10^9 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Size(pub f64);

/// Text that is no size of Docker's.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is no size as Docker writes it")]
pub struct NoSize(String);

impl FromStr for Size {
    type Err = NoSize;

    /// The size Docker writes, such as `9.253MB`.
    fn from_str(text: &str) -> Result<Size, NoSize> {
        let no_size = || NoSize(text.to_owned());
        let unit = text
            .find(|sign: char| sign.is_ascii_alphabetic())
            .ok_or_else(no_size)?;
        let (number, unit) = text.split_at(unit);
        let gb = match unit {
            "B" => 1e-9,
            "kB" => 1e-6,
            "MB" => 1e-3,
            "GB" => 1.0,
            "TB" => 1e3,
            _ => return Err(no_size()),
        };
        number
            .parse()
            .map(|number: f64| Size(number * gb))
            .map_err(|_| no_size())
    }
}

impl TryFrom<String> for Size {
    type Error = NoSize;

    fn try_from(text: String) -> Result<Size, NoSize> {
        text.parse()
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1}", self.0)
    }
}

impl Docker<'_> {
    /// What it keeps, by type; none while Docker is off. A layer that an image and the build cache share counts in both,
    /// and the containers' logs in neither.
    pub fn kept(&self) -> Result<Option<Vec<Kept>>, DockerError> {
        let printed = match self.call(["system", "df", "--format", "{{json .}}"], LOOK) {
            Ok(done) => done.stdout,
            // A Docker that answers nothing else is off; one that does has a fault to tell.
            Err(_) if self.kernel().is_err() => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let kept = serde_json::Deserializer::from_slice(&printed).into_iter();
        Ok(Some(kept.collect::<Result<_, _>>()?))
    }

    /// Gives the machine the space that Docker no longer uses, given up on after `within`, and answers how many bytes
    /// that was.
    pub fn give_back(&self, within: Duration) -> Result<u64, TrimError> {
        let printed = self.call(TRIM.map(str::to_owned), within)?.stdout;
        let printed = String::from_utf8_lossy(&printed);
        // `/disk: 46.9 GiB (50320146432 bytes) trimmed`
        let bytes = printed
            .split_once('(')
            .and_then(|(_, rest)| rest.split_once(" bytes)"));
        bytes
            .and_then(|(bytes, _)| bytes.parse().ok())
            .ok_or_else(|| TrimError::Unread(printed.trim().to_owned()))
    }
}

impl From<Result<u64, TrimError>> for GaveBack {
    fn from(given: Result<u64, TrimError>) -> GaveBack {
        given.map_or_else(
            |error| GaveBack::Nothing(error.to_string()),
            GaveBack::Bytes,
        )
    }
}
