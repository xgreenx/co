//! `co page live`: the newest commit of the page whose checks passed goes live. Each run goes on from where things
//! stand, as GitHub, the main checkout and the page's server say: it writes the request that names the commit, merges it
//! once its approvals are in, pulls it, and asks the server for it.

use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_core::{
    Command, CommandRunner as _, Done, Env, GitDir, ORIGIN_MAIN, PrState, PullRequestRef, Refusal, Repo, Sha,
    ShortSha as _, System,
};
use co_github::{Commit, CommitError, GitHub, Landed, PullRequest};
use co_store::store::Store;
use co_web::Served;

use super::beside::ACTS;
use super::web::{Page, WEB, Web};
use super::{CompanyDaemon, FOLDER};
use crate::Context;
use crate::cmd::msg::Print as _;
use crate::cmd::settings::Setting;
use crate::main_head::MainHead;

/// How long one call of git or gh may take.
const CALL: Duration = Duration::from_secs(60);
/// How long a merge may take.
const MERGE: Duration = Duration::from_secs(5 * 60);
/// How long the page's server has until it serves what was pulled: the update fetches the page and restarts it.
const SERVES: Duration = Duration::from_secs(5 * 60);

/// How the branch of each request begins.
const BRANCH: &str = "page-";

/// `co page live`.
#[derive(Debug, Args)]
pub struct LiveArgs {}

impl LiveArgs {
    /// Goes on from where the page stands, in the company of `ctx`.
    pub(crate) fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let main = ctx.company.main_checkout()?;
        let github = ctx.company.github()?;
        let server = CompanyDaemon {
            tasks: Store::company_folder(&main),
        };
        let env = ctx.company.env();
        let requests = CompanyRequests { main: &main, env };
        let live = Live {
            main: main.clone(),
            env,
            github: &github,
            requests: &requests,
            page: &server,
        };
        live.run(ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Where the request that names the page's commit is opened and merged.
pub trait Requests {
    /// Opens the request of `branch` for main of `repo`.
    fn open(&self, repo: &Repo, branch: &str, title: &str, body: &str) -> Result<PullRequestRef, Refusal>;
    /// Merges `pr` at `head`, refused while an approval is missing.
    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal>;
}

/// The company's own: gh as its shim runs it, and `co pr merge`.
struct CompanyRequests<'a> {
    main: &'a Path,
    env: &'a Env,
}

impl Requests for CompanyRequests<'_> {
    fn open(&self, repo: &Repo, branch: &str, title: &str, body: &str) -> Result<PullRequestRef, Refusal> {
        let own = env::current_exe().map_err(|e| Refusal::new(format!("co's own program: {e}")))?;
        let own = own.to_string_lossy();
        let args = [
            own.as_ref(),
            "gh-app",
            "gh",
            "--of-program",
            "pr",
            "create",
            "--repo",
            repo.as_str(),
            "--base",
            "main",
            "--head",
            branch,
        ];
        let argv = args.into_iter().chain(["--title", title, "--body-file", "-"]);
        let create = Command::new(argv.map(str::to_owned), CALL).input(body);
        let said = self.ran(create)?;
        let link = String::from_utf8_lossy(&said.stdout).trim().to_owned();
        link.parse()
            .map_err(|e| Refusal::new(format!("gh pr create answered {link:?}: {e}")))
    }

    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal> {
        let own = env::current_exe().map_err(|e| Refusal::new(format!("co's own program: {e}")))?;
        let own = own.to_string_lossy().into_owned();
        let args = ["pr", "merge", &pr.to_string(), "--at", head.as_str()].map(str::to_owned);
        self.ran(Command::new([own].into_iter().chain(args), MERGE)).map(drop)
    }
}

impl CompanyRequests<'_> {
    fn ran(&self, command: Command<'_>) -> Result<Done, Refusal> {
        let command = command.cwd(self.main).env(self.env.clone());
        Ok(System::default().run(&command).and_then(Done::checked)?)
    }
}

/// The way of the page's newest commit into the main checkout and onto its server.
pub struct Live<'a> {
    /// The main checkout.
    pub main: PathBuf,
    /// The environment git runs with.
    pub env: &'a Env,
    /// Where commits, their checks and requests are read.
    pub github: &'a dyn GitHub,
    /// Where the request is opened and merged.
    pub requests: &'a dyn Requests,
    /// The page's server.
    pub page: &'a dyn Page,
}

impl Live<'_> {
    /// Goes as far as it can, saying each step on `out`: to the page's server, or to the request that waits for its
    /// approvals.
    pub fn run(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let (head, named) = self.fetched()?;
        let Some(next) = self.next(&named, out)? else {
            return self.pull(&head, &named, out);
        };
        let newest = &next.newest;
        let ours = GitDir::of(&self.main).and_then(|git| git.origin());
        let ours = ours.ok_or_else(|| Refusal::new("the main checkout's origin is no repository on GitHub"))?;
        let Some(request) = self.asked(&ours, &next)? else {
            let branch = next.branch();
            if self.tip(&self.address()?, &branch)?.is_none() {
                self.push(&head, &next)?;
            }
            let link = self.requests.open(&ours, &branch, &next.title(), &next.body())?;
            return out.print(format_args!(
                "{link} names {newest}\nonce the approvals that `co pr state {link}` asks for are in, run `co page \
                 live` again: it merges the request and brings the page live\n"
            ));
        };
        self.requests.merge(&request.reference, &request.head_sha)?;
        out.print(format_args!("merged {}\n", request.reference))?;
        let (head, named) = self.fetched()?;
        self.pull(&head, &named, out)?;
        if named.rev != newest.rev {
            out.print(format_args!("{newest} is newer: run `co page live` again\n"))?;
        }
        Ok(())
    }

    /// The open request that a run before made for one of the commits of `next`, the newest first: it goes in before a
    /// newer commit gets its own. Refused where the newest commit's was closed.
    fn asked(&self, ours: &Repo, next: &Next) -> Result<Option<PullRequest>, Refusal> {
        let pushed = self.git(&["ls-remote", &self.address()?, &format!("refs/heads/{BRANCH}*")])?;
        let mut closed = None;
        for one in &next.brings {
            let branch = branch(&one.commit);
            if !pushed
                .lines()
                .any(|line| line.ends_with(&format!("refs/heads/{branch}")))
            {
                continue;
            }
            // Without a request, a run before ended right after it pushed the branch.
            if let Ok(request) = self.github.pull_request(Some(&branch), Some(ours), &self.main) {
                if request.state == PrState::Open {
                    return Ok(Some(request));
                }
                if one.commit == next.newest.rev {
                    closed = Some(request.reference);
                }
            }
        }
        closed.map_or(Ok(None), |request| {
            let newest = &next.newest;
            Err(Refusal::new(format!(
                "{request} is no longer open, and main does not name {newest}"
            )))
        })
    }

    /// The commit of origin's main after a fetch now, and the page that it names.
    fn fetched(&self) -> Result<(Sha, Commit), Refusal> {
        self.git(&[
            "fetch",
            "--quiet",
            &self.address()?,
            "+refs/heads/main:refs/remotes/origin/main",
        ])?;
        let head = self.commit(ORIGIN_MAIN)?;
        let page = self.page_at(&head)?;
        Ok((head, page))
    }

    /// The page that `commit` of the main checkout names.
    fn page_at(&self, commit: &Sha) -> Result<Commit, Refusal> {
        let web = self.git(&["show", &format!("{commit}:{WEB}")])?;
        let web: Web = web
            .parse()
            .map_err(|e| Refusal::new(format!("{WEB} at {commit} does not read: {e}")))?;
        Ok(web.into())
    }

    /// The newest commit after `named` whose checks passed; none where `named` is it. Each newer one whose checks have
    /// not is said on `out`.
    fn next(&self, named: &Commit, out: &mut dyn Write) -> Result<Option<Next>, Refusal> {
        let unread = |e| Refusal::new(format!("cannot read what {} merged: {e}", named.repo));
        let tip = self.tip(&named.url(), "main")?;
        let tip = tip.ok_or_else(|| Refusal::new(format!("{} has no main", named.repo)))?;
        let held = self.github.contains(&named.repo, &named.rev, tip.as_str());
        if !held.map_err(unread)? {
            let why = format!("{named} is not on its repository's main, so no commit comes after it");
            return Err(Refusal::new(why));
        }
        let mut brings = self
            .github
            .merged(&named.repo, &tip, Some(&named.rev))
            .map_err(unread)?;
        while let Some(first) = brings.first() {
            let newest = Commit {
                repo: named.repo.clone(),
                rev: first.commit.clone(),
            };
            match newest.prove(self.github) {
                Ok(_) => {
                    let named = named.clone();
                    return Ok(Some(Next { named, newest, brings }));
                }
                Err(e @ CommitError::Unread { .. }) => return Err(e.into()),
                Err(e) => out.print(format_args!("passed over: {e}\n"))?,
            }
            brings.remove(0);
        }
        Ok(None)
    }

    /// Pushes the branch of `next`: one commit on `head` that names the newest commit in [`WEB`] and changes no other
    /// line. It is made of git's objects alone, so nothing in the main checkout moves.
    fn push(&self, head: &Sha, next: &Next) -> Result<(), Refusal> {
        let Next { named, newest, .. } = next;
        let web = self.git(&["show", &format!("{head}:{WEB}")])?;
        if web.matches(named.rev.as_str()).count() != 1 {
            return Err(Refusal::new(format!("{WEB} does not hold {} once", named.rev)));
        }
        let web = web.replace(named.rev.as_str(), newest.rev.as_str());
        let id = |told: String| told.trim().to_owned();
        let mut made = id(self.fed(&["hash-object", "-w", "--stdin"], &web)?);
        // From the file up: each folder is written anew with the new id in the old one's place.
        for (folder, entry) in [(format!("{head}:build"), WEB), (head.to_string(), "build")] {
            let old = id(self.git(&["rev-parse", &format!("{head}:{entry}")])?);
            let tree = self.git(&["ls-tree", "-z", &folder])?;
            let name = entry.rsplit('/').next().unwrap_or(entry);
            let (was, is) = (format!("{old}\t{name}\0"), format!("{made}\t{name}\0"));
            made = id(self.fed(&["mktree", "-z"], &tree.replace(&was, &is))?);
        }
        let who = self.git(&["var", "GIT_COMMITTER_IDENT"])?;
        let who = who.split_inclusive('>').next().unwrap_or_default();
        let message = format!("{}\n\nSigned-off-by: {who}\n", next.title());
        let commit = id(self.fed(&["commit-tree", &made, "-p", head.as_str()], &message)?);
        self.git(&[
            "push",
            "--quiet",
            &self.address()?,
            &format!("{commit}:refs/heads/{}", next.branch()),
        ])
        .map(drop)
    }

    /// Brings `head`, which names `page`, into the main checkout, whose hook starts the update, and waits until the
    /// page's server serves it. Refused where the pull brings more than the page: that restarts every service.
    fn pull(&self, head: &Sha, page: &Commit, out: &mut dyn Write) -> Result<(), Refusal> {
        let here = self.commit("HEAD")?;
        if self.page_at(&here)?.rev != page.rev {
            let branch = self.git(&["branch", "--show-current"])?;
            if branch.trim() != "main" {
                return Err(Refusal::new(format!(
                    "the main checkout is on {:?}, not main",
                    branch.trim()
                )));
            }
            let changed = self.git(&["diff", "--name-only", "-z", here.as_str(), head.as_str(), "--", "build"])?;
            let more: Vec<&str> = changed
                .split_terminator('\0')
                .filter(|file| more_than_page(file))
                .collect();
            if !more.is_empty() {
                let more = more.join(", ");
                return Err(Refusal::new(format!(
                    "the pull brings more than the page, and that restarts every service: {more}. Once a manager \
                     pulled it, run this again"
                )));
            }
            self.git(&["merge", "--ff-only", "--quiet", head.as_str()])?;
            out.print(format_args!("pulled {head}\n"))?;
        }
        match self.page.serves(&page.rev, SERVES)? {
            Served::Commit(serves) if serves == page.rev => out.print(format_args!("live: {page}\n")),
            Served::Commit(serves) => Err(Refusal::new(format!(
                "the page's server serves {serves}, not {page}: `co update`'s log says why"
            ))),
            Served::Unnamed => Err(Refusal::new(format!(
                "the page's server names no commit, so nobody knows whether it serves {page}"
            ))),
            Served::Nobody => Err(Refusal::new("the page's server does not answer")),
        }
    }

    /// The commit that `rev` names in the main checkout.
    fn commit(&self, rev: &str) -> Result<Sha, Refusal> {
        let told = self.git(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
        told.trim().parse().map_err(|e| Refusal::new(format!("{rev}: {e}")))
    }

    /// The commit at the end of `branch` of `remote` now; none without that branch.
    fn tip(&self, remote: &str, branch: &str) -> Result<Option<Sha>, Refusal> {
        let told = self.git(&["ls-remote", remote, &format!("refs/heads/{branch}")])?;
        let tip = told.split_whitespace().next();
        tip.map(|tip| {
            tip.parse()
                .map_err(|e| Refusal::new(format!("{remote}, {branch}: {e}")))
        })
        .transpose()
    }

    /// Where the main checkout's pushes and fetches go: the company's address, checked against its settings.
    fn address(&self) -> Result<String, Refusal> {
        MainHead::address(&self.main, self.env)
    }

    fn git(&self, args: &[&str]) -> Result<String, Refusal> {
        self.fed(args, "")
    }

    /// What git prints in the main checkout, given `input`.
    fn fed(&self, args: &[&str], input: &str) -> Result<String, Refusal> {
        let argv = ["git"].iter().chain(args).map(|&arg| arg.to_owned());
        let git = Command::new(argv, CALL)
            .cwd(&self.main)
            .env(self.env.clone())
            .input(input);
        let failed = |why: String| Refusal::new(format!("git {}: {why}", args.join(" ")));
        let done = System::default().run(&git).and_then(Done::checked);
        String::from_utf8(done.map_err(|e| failed(e.to_string()))?.stdout).map_err(|e| failed(e.to_string()))
    }
}

/// Whether a change of `file` reaches more than the page: the version of `co`, its acts, or settings that a service reads
/// only at its start. A table that is not among the settings counts as one of those.
fn more_than_page(file: &str) -> bool {
    let settings = file.strip_prefix("build/").is_some_and(|name| {
        let known = Setting::ALL.into_iter().find(|setting| setting.file() == name);
        known.map_or(!name.contains('/') && name.ends_with(".toml"), Setting::at_start)
    });
    let holds = |folder: &str| file.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'));
    file != WEB && (settings || holds(FOLDER) || holds(ACTS))
}

/// The branch of the request that names `page`.
fn branch(page: &Sha) -> String {
    format!("{BRANCH}{}", page.short_sha())
}

/// The page's next step: from the commit that main names to the newest one whose checks passed.
struct Next {
    named: Commit,
    newest: Commit,
    /// What merged between the two, newest first.
    brings: Vec<Landed>,
}

impl Next {
    /// The branch of the request, one for each commit: two runs at once meet there.
    fn branch(&self) -> String {
        branch(&self.newest.rev)
    }

    fn title(&self) -> String {
        format!("chore(web): serve the page at {}", self.newest.rev.short_sha())
    }

    fn body(&self) -> String {
        let Next { named, newest, brings } = self;
        let brings: String = brings.iter().map(|one| format!("  - {one}\n")).collect();
        let (url, rev, old) = (newest.url(), &newest.rev, &named.rev);
        format!(
            "The page gets its newest checked version.\n\n**Changes**\n- `{WEB}` names {url}/commit/{rev} in place of \
             `{old}`.\n- It brings, newest first:\n{brings}\n**Verified**\n- The commit comes after the old one on \
             `main`, and its checks passed there: `co page live` asked GitHub.\n\n**Not verified**\n- The page in a \
             browser. `co update` asks the page's server for this commit and goes back to the old one without the \
             right answer.\n"
        )
    }
}
