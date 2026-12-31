//! GitHub, asked by `gh`.

use std::{
    io::{
        self,
        Read,
        Write,
    },
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
    sync::mpsc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use percent_encoding::{
    AsciiSet,
    NON_ALPHANUMERIC,
    utf8_percent_encode,
};
use serde::Deserialize;

use crate::project::Refused;

/// What stands as it is in the name of a version within an address.
const TAG: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~');
/// How many versions are looked through.
const LISTED: &str = "100";

/// How GitHub is asked.
#[derive(Clone, Debug)]
pub struct GitHub {
    /// The program `gh`.
    pub program: PathBuf,
    /// The repository, `<owner>/<name>`.
    pub repository: String,
    /// How long it waits after each try but the last.
    pub pauses: Vec<Duration>,
    /// How long one call may take, its answer included.
    pub deadline: Duration,
}

/// A version as `gh release list` names it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Release {
    pub(crate) tag_name: String,
    pub(crate) is_prerelease: bool,
}

/// How one call ended.
enum Said {
    Answer(String),
    NoSuchFile,
    Failed(String),
}

impl GitHub {
    /// GitHub as a job asks it for `repository`.
    pub fn of(repository: String) -> GitHub {
        GitHub {
            program: "gh".into(),
            repository,
            pauses: [5, 20].map(Duration::from_secs).to_vec(),
            deadline: Duration::from_secs(30),
        }
    }

    /// The versions, the newest first.
    pub(crate) fn releases(
        &self,
        tells: &mut dyn Write,
    ) -> Result<Vec<Release>, Refused> {
        let words = [
            "release",
            "list",
            "--repo",
            &self.repository,
            "--exclude-drafts",
            "--limit",
            LISTED,
        ];
        let listed = self.ask(
            &[&words[..], &["--json", "tagName,isPrerelease"]].concat(),
            tells,
        )?;
        serde_json::from_str(&listed.unwrap_or_default()).map_err(Refused::Releases)
    }

    /// The file at `path` as the version `tag` holds it; none where it has no such file.
    pub(crate) fn file(
        &self,
        tag: &str,
        path: &str,
        tells: &mut dyn Write,
    ) -> Result<Option<String>, Refused> {
        let tag = utf8_percent_encode(tag, TAG);
        let asked = format!("repos/{}/contents/{path}?ref={tag}", self.repository);
        self.ask(
            &["api", &asked, "-H", "Accept: application/vnd.github.raw"],
            tells,
        )
    }

    /// What `gh` answers; none where GitHub has no such thing. It `tells` why a try failed.
    fn ask(
        &self,
        words: &[&str],
        tells: &mut dyn Write,
    ) -> Result<Option<String>, Refused> {
        let pauses = self.pauses.iter().map(Some).chain([None]);
        for pause in pauses {
            match self.call(words)? {
                Said::Answer(text) => return Ok(Some(text)),
                Said::NoSuchFile => return Ok(None),
                // Whoever reads may be gone; the try is made all the same.
                Said::Failed(why) => drop(writeln!(tells, "{}", why.trim_end())),
            }
            if let Some(pause) = pause {
                GitHub::rests(*pause);
            }
        }
        let command = words.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        Err(Refused::Silent {
            command,
            tries: self.pauses.len() + 1,
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "GitHub does not tell when it answers again"
    )]
    fn rests(pause: Duration) {
        thread::sleep(pause);
    }

    fn call(&self, words: &[&str]) -> Result<Said, Refused> {
        let mut gh = Command::new(&self.program);
        gh.args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = gh.spawn().map_err(Refused::Gh)?;
        let until = Instant::now() + self.deadline;
        let (out, err) = (
            Piped::of(child.stdout.take()),
            Piped::of(child.stderr.take()),
        );
        let (Some(out), Some(err)) = (out.by(until), err.by(until)) else {
            // One that ended meanwhile is no fault.
            child.kill().ok();
            child.wait().map_err(Refused::Gh)?;
            return Ok(Said::Failed(format!(
                "no answer within {:?}",
                self.deadline
            )));
        };
        let ended = child.wait().map_err(Refused::Gh)?;
        let said = String::from_utf8_lossy(&err.map_err(Refused::Gh)?).into_owned();
        if ended.success() {
            let answer = String::from_utf8(out.map_err(Refused::Gh)?);
            return Ok(
                answer.map_or_else(|error| Said::Failed(error.to_string()), Said::Answer)
            );
        }
        Ok(if said.contains("HTTP 404") {
            Said::NoSuchFile
        } else {
            Said::Failed(said)
        })
    }
}

/// What comes through a pipe of a call, read beside it.
struct Piped(mpsc::Receiver<io::Result<Vec<u8>>>);

impl Piped {
    fn of(pipe: Option<impl Read + Send + 'static>) -> Piped {
        let (whole, read) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let done = pipe.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut bytes));
            // Nobody waits for it once the call took too long.
            whole.send(done.map(|_| bytes)).ok();
        });
        Piped(read)
    }

    /// All of it, where it ends by `until`.
    fn by(self, until: Instant) -> Option<io::Result<Vec<u8>>> {
        self.0
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .ok()
    }
}
