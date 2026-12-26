//! What brings the versions of `co` by itself does in the company: it starts `co version next`, and offers the request
//! of a version in the daemon's own name.

use std::{
    env,
    fs,
    fs::File,
    io,
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{
        Command as Process,
        Stdio,
    },
    sync::Arc,
};

use co_core::{
    Env,
    Refusal,
    Repo,
    company::REPOSITORY,
};
use co_github::{
    Gh,
    GitHub as _,
};
use co_messages::{
    envelope::MergeAsk,
    messages::record::ByItself,
    msg::notices::WatcherSends,
};
use co_store::order::Subtask;
use co_watch::{
    followmain::MainNews,
    offers::OfferNews,
    train::{
        Drives,
        Opened,
        Train,
    },
};

use super::{
    Daemon,
    common::Common,
    pressing::LiveLooks,
    serves::Serves,
};
use crate::cmd::update::{
    BUILDS,
    live::CompanyRequests,
    pin::{
        LOCKED,
        PIN,
    },
    proofs::Proofs,
    version::{
        Trials,
        Way,
    },
};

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
    /// What has the main checkout follow main, which each call holds back.
    pub follow: Arc<MainNews>,
    /// The company's repository, whose main branch names the version.
    pub company: Repo,
    /// What has the lines judged again that merge by themselves.
    pub merges: OfferNews,
}

impl Drives for LiveDrives {
    /// In a group of its own, since the update that it brings starts the daemon anew.
    fn start(&self) -> io::Result<()> {
        if let Some(folder) = self.log.parent() {
            fs::create_dir_all(folder)?;
        }
        let says = File::create(&self.log)?;
        let call = Process::new(env::current_exe()?)
            .args(["version", "next", "--by-itself"])
            .current_dir(&self.main)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(says.try_clone()?)
            .stderr(says)
            .spawn()?;
        Arc::clone(&self.follow).after(call)
    }

    fn offer(
        &self,
        Opened {
            pr,
            head,
            passed,
            laid,
        }: &Opened,
    ) -> Result<(), Refusal> {
        let set = self.looks.settings();
        self.looks.company(&set).link_own(&self.row, pr)?;
        let trial: String = passed
            .iter()
            .map(|command| format!("\n- `{command}`"))
            .collect();
        let merges = match laid.is_empty() {
            true => format!(
                "It merges by itself once every review is in; `co pr hold {pr}` keeps it from that."
            ),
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
        let tested_on = self.github.merge_base(&pr.repo, MAIN, head.as_str());
        let unnamed = set
            .config
            .approvals
            .merge
            .unnamed_runs(&pr.repo, &files, &text);
        let line = MergeAsk {
            pr: pr.clone(),
            sha: head.to_string(),
            tested_on: tested_on.map_err(Refusal::of)?.to_string(),
            joint: false,
            unnamed: Some(unnamed),
            // The pin is all that such a request changes, or it does not merge by itself.
            by_itself: laid.is_empty().then(|| ByItself { after: Vec::new() }),
        };
        self.sends.merge_line(&line, &text).map_err(Refusal::of)?;
        let env = Env::current();
        CompanyRequests {
            main: &self.main,
            env: &env,
        }
        .ready(pr)
    }

    fn looked(&self) {
        self.merges.base_moved(&self.company);
    }
}

impl Daemon {
    /// The duty that brings the versions, which what the routes heard rings; none over a copy of the store, nor where `version.toml`
    /// leaves them to the members.
    pub(crate) fn train(
        &self,
        common: &Common<'_>,
        sends: WatcherSends,
    ) -> Result<Option<Train<LiveDrives>>, Refusal> {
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
            follow: Arc::clone(&common.main),
            company: REPOSITORY.parse()?,
            merges: common.merges.clone(),
        };
        let last_call = Way::last_call(&builds);
        let unlaid = |e| Refusal::new(format!("{}: {e}", last_call.display()));
        Train::of(drives, last_call.clone(), common.train_heard.clone())
            .map(Some)
            .map_err(unlaid)
    }
}
