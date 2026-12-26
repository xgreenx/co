//! What brings the versions of `co` by itself does in the company: it starts `co version next`, and offers the request
//! of a version in the daemon's own name.

use std::fs::File;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::{env, fs, io, thread};

use co_core::{Env, Refusal};
use co_github::{Gh, GitHub as _};
use co_messages::envelope::MergeAsk;
use co_messages::messages::record::ByItself;
use co_messages::msg::notices::WatcherSends;
use co_store::order::Subtask;
use co_watch::train::{Drives, Opened, Train};

use super::Daemon;
use super::common::Common;
use super::pressing::LiveLooks;
use super::serves::Serves;
use crate::cmd::update::BUILDS;
use crate::cmd::update::live::CompanyRequests;
use crate::cmd::update::number::NUMBERED;
use crate::cmd::update::pin::{LOCKED, PIN};
use crate::cmd::update::proofs::Proofs;
use crate::cmd::update::version::{Trials, Way};

/// What the last call said, in the folder of the trials.
const LOG: &str = "next.log";
/// The branch that each request goes into.
const MAIN: &str = "main";

/// What the duty over the versions does, by the daemon's own means.
pub struct LiveDrives {
    /// The row of a task that each request is for.
    pub row: Subtask,
    /// The company, whose tasks link the request.
    pub looks: LiveLooks,
    /// Where the commit is read that a request was tried on.
    pub github: Arc<Gh>,
    /// What sends its merge line.
    pub sends: WatcherSends,
    /// The main checkout.
    pub main: PathBuf,
    /// The log of the last call.
    pub log: PathBuf,
}

impl Drives for LiveDrives {
    /// In a group of its own, since the update that it brings starts the daemon anew.
    fn start(&self) -> io::Result<()> {
        if let Some(folder) = self.log.parent() {
            fs::create_dir_all(folder)?;
        }
        let says = File::create(&self.log)?;
        let mut call = Process::new(env::current_exe()?)
            .args(["version", "next", "--by-itself"])
            .current_dir(&self.main)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(says.try_clone()?)
            .stderr(says)
            .spawn()?;
        // Read once it ends, so that it leaves no dead entry while the daemon lives.
        thread::Builder::new()
            .name("co version next".to_owned())
            .spawn(move || call.wait())
            .map(drop)
    }

    fn offer(&self, opened @ Opened { pr, passed, laid, .. }: &Opened) -> Result<(), Refusal> {
        let trial: String = passed.iter().map(|command| format!("\n- `{command}`")).collect();
        let merges = match laid.is_empty() {
            true => format!("It merges by itself once every review is in; `co pr hold {pr}` keeps it from that."),
            false => format!(
                "A manager merges it once every review is in, for it changes more than the pin, the texts that this \
                 version lays: {}.",
                laid.join(", ")
            ),
        };
        let text = format!(
            "**The next version of co waits for its reviews:** {pr}\nWhat: every member works with the newest version of \
             co.\n{merges}\nIts trial passed:\n- its program on a store of its own{trial}"
        );
        let files: Vec<&str> = [PIN, LOCKED]
            .into_iter()
            .chain(laid.iter().map(String::as_str))
            .collect();
        // The pin is all that such a request changes, or it does not merge by itself.
        let by_itself = laid.is_empty().then(|| ByItself { after: Vec::new() });
        self.offers(opened, &files, &text, by_itself)
    }

    fn number(&self, opened: &Opened) -> Result<(), Refusal> {
        let pr = &opened.pr;
        let text = format!(
            "**The next number of co's releases waits for its reviews:** {pr}\nWhat: whoever takes co from its releases \
             gets what main has got since the last number.\nA manager merges it once every review is in: the merge \
             publishes the release."
        );
        self.offers(opened, &NUMBERED, &text, None)
    }
}

impl LiveDrives {
    /// Links `opened`, a request that changes `files`, sends its merge line `text`, by which it merges as `by_itself` says or
    /// by a manager, and opens it to its reviewers.
    fn offers(
        &self,
        Opened { pr, head, .. }: &Opened,
        files: &[&str],
        text: &str,
        by_itself: Option<ByItself>,
    ) -> Result<(), Refusal> {
        let set = self.looks.settings();
        self.looks.company(&set).link_own(&self.row, pr)?;
        let tested_on = self.github.merge_base(&pr.repo, MAIN, head.as_str());
        let unnamed = set.config.approvals.merge.unnamed_runs(&pr.repo, files, text);
        let line = MergeAsk {
            pr: pr.clone(),
            sha: head.to_string(),
            tested_on: tested_on.map_err(Refusal::of)?.to_string(),
            joint: false,
            unnamed: Some(unnamed),
            by_itself,
        };
        self.sends.merge_line(&line, text).map_err(Refusal::of)?;
        let env = Env::current();
        CompanyRequests {
            main: &self.main,
            env: &env,
        }
        .ready(pr)
    }
}

impl Daemon {
    /// The duty that brings the versions, which what the routes heard rings; none over a copy of the store, nor where `version.toml`
    /// leaves them to the members.
    pub(crate) fn train(&self, common: &Common<'_>, sends: WatcherSends) -> Result<Option<Train<LiveDrives>>, Refusal> {
        if self.serves != Serves::Company {
            return Ok(None);
        }
        let Some(next) = Trials::of(&self.build)?.next else {
            return Ok(None);
        };
        let builds = self.home.work().join(BUILDS);
        let github = self.github();
        let drives = LiveDrives {
            row: next.row,
            looks: self.looks(&common.room, &github, Arc::clone(&common.staff) as _),
            github,
            sends,
            main: self.main.clone(),
            log: Proofs::folder_in(&builds).join(LOG),
        };
        let last_call = Way::last_call(&builds);
        let unlaid = |e| Refusal::new(format!("{}: {e}", last_call.display()));
        Train::of(drives, last_call.clone(), common.train_heard.clone())
            .map(Some)
            .map_err(unlaid)
    }
}
