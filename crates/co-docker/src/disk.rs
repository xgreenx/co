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

/// A look at the root of a container that may do nothing: it lies on Docker's disk.
const SPACE: [&str; 15] = [
    "run",
    "--rm",
    "--pull=never",
    "--network=none",
    "--read-only",
    "--user",
    "65534",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
    "--entrypoint",
    "/bin/df",
    TRIMMER,
    "--block-size=1",
    "--output=size,avail",
    "/",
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
    /// The image it runs from is not here.
    #[error(transparent)]
    NoImage(#[from] NoImage),
    /// It ended without the number of bytes.
    #[error("fstrim named no bytes: {0:?}")]
    Unread(String),
}

/// [`TRIMMER`] is not on this machine, and nothing fetches it by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "the image that Docker's disk is looked at and trimmed from is not here: `docker pull {TRIMMER}` fetches it"
)]
pub struct NoImage;

/// The disk within Docker's machine, as its own system counts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    /// What it holds in all.
    pub disk: Size,
    /// What a program may still write to it.
    pub free: Size,
}

/// What `df` prints of it: a line of names, then the bytes of the disk and those that are free.
impl FromStr for Space {
    type Err = NoSize;

    fn from_str(printed: &str) -> Result<Space, NoSize> {
        let no_size = || NoSize(printed.to_owned());
        let mut bytes = printed
            .lines()
            .nth(1)
            .ok_or_else(no_size)?
            .split_whitespace()
            .map(|bytes| bytes.parse().map(Size::of_bytes).map_err(|_| no_size()));
        let mut next = || bytes.next().ok_or_else(no_size)?;
        Ok(Space {
            disk: next()?,
            free: next()?,
        })
    }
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

impl Size {
    /// The size of so many bytes.
    fn of_bytes(bytes: u64) -> Size {
        Size(bytes as f64 / 1e9)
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
    /// The space on its disk; none while Docker is off.
    pub fn space(&self) -> Result<Option<Space>, DockerError> {
        let printed = match self.call(SPACE, LOOK) {
            Ok(done) => done.stdout,
            // A Docker that answers nothing else is off; one that does has a fault to tell.
            Err(_) if self.kernel().is_err() => return Ok(None),
            Err(_) if self.lacks_trimmer() => return Err(NoImage.into()),
            Err(error) => return Err(error.into()),
        };
        Ok(Some(String::from_utf8_lossy(&printed).parse()?))
    }

    /// What it keeps, by type. What images share counts for each of them, a layer that an image and the build cache share in
    /// both, and the containers' logs in neither: the types add up to more than the disk has.
    pub fn kept(&self) -> Result<Vec<Kept>, DockerError> {
        let argv = ["system", "df", "--format", "{{json .}}"];
        let printed = self.call(argv, LOOK)?.stdout;
        let kept = serde_json::Deserializer::from_slice(&printed).into_iter();
        Ok(kept.collect::<Result<_, _>>()?)
    }

    /// Whether Docker answers that it has no [`TRIMMER`]: it lists none, and fails where it answers nothing.
    fn lacks_trimmer(&self) -> bool {
        let argv = ["image", "ls", "--quiet", "--no-trunc", TRIMMER];
        self.call(argv, LOOK)
            .is_ok_and(|done| done.stdout.trim_ascii().is_empty())
    }

    /// Gives the machine the space that Docker no longer uses, given up on after `within`, and answers how many bytes
    /// that was.
    pub fn give_back(&self, within: Duration) -> Result<u64, TrimError> {
        let printed = match self.call(TRIM.map(str::to_owned), within) {
            Ok(done) => done.stdout,
            Err(_) if self.lacks_trimmer() => return Err(NoImage.into()),
            Err(error) => return Err(error.into()),
        };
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
