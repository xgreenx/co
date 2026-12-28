//! `co page live`: the newest commit of the page whose checks passed goes live. Each run goes on from where things
//! stand, as GitHub, the main checkout and the page's server say: it writes the request that names the commit, merges it
//! once its approvals are in, pulls it, and asks the server for it.

use std::{
    env,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    System,
    company::MAIN,
};
use co_github::{
    Commit,
    CommitError,
    GitHub,
    GitHubError,
    Landed,
    Proof,
    PullRequest,
    crowd::ALONE,
};
use co_store::{
    order::Subtask,
    store::Store,
};
use co_web::Served;

use super::{
    CompanyDaemon,
    FOLDER,
    beside::ACTS,
    web::{
        PAGE,
        Page,
        WEB,
        Web,
    },
};
use crate::{
    Context,
    cmd::{
        msg::Print as _,
        settings::{
            Read,
            Setting,
        },
    },
    git_in::GitIn,
};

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
pub struct LiveArgs {
    /// The row of a task that its request is for, such as T-0001/Menu: the call that opens the request links it there, with
    /// its caller as the author, and prints the questions on it.
    #[arg(long)]
    row: Option<Subtask>,
}

impl LiveArgs {
    /// Goes on from where the page stands, in the company of `ctx`.
    pub(crate) fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let main = ctx.company.main_checkout()?;
        let github = ctx.company.owners_github()?;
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
            row: self.row,
        };
        live.run(ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A request for main that is to be opened.
pub struct Offer<'a> {
    /// The repository.
    pub repo: &'a Repo,
    /// Its branch, which is pushed.
    pub branch: &'a str,
    /// Its title.
    pub title: &'a str,
    /// Its text.
    pub body: &'a str,
    /// Why it is joined with no other request.
    pub alone: &'a str,
}

/// Why a request that brings a version or a page stands alone.
pub(crate) const GOES_LIVE: &str = "what goes live is merged by itself.";

impl Offer<'_> {
    /// The text the call sends: its own, and why it is joined with no other request, however many are ready.
    pub fn text(&self) -> String {
        format!("{}\n\n{ALONE} {}\n", self.body.trim_end(), self.alone)
    }

    /// The words of the gh call that opens it, [`Offer::text`] on standard input: as a draft, for its author answers the
    /// questions on it first.
    pub fn call(&self) -> Vec<String> {
        let Offer {
            repo,
            branch,
            title,
            ..
        } = self;
        let args = [
            "pr",
            "create",
            "--draft",
            "--repo",
            repo.as_str(),
            "--base",
            &MAIN,
        ];
        let named = ["--head", branch, "--title", title, "--body-file", "-"];
        args.into_iter().chain(named).map(str::to_owned).collect()
    }
}

/// An open request, as its author has it before them.
pub struct Offered<'a> {
    /// The request.
    pub pr: &'a PullRequestRef,
    /// Its branch.
    pub branch: &'a str,
    /// Its head.
    pub head: &'a Sha,
}

impl Offered<'_> {
    /// Links it to `row` and says on `out` what its author still answers; without a row, how to do both.
    pub(crate) fn asks(
        &self,
        requests: &dyn Requests,
        row: Option<&Subtask>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let Offered { pr, branch, head } = self;
        let by_hand = |task: &str, row: &str| {
            format!(
                "`co pr link {task} {pr} --row {row} --head {head} --branch {branch}`"
            )
        };
        match row {
            Some(row) => {
                let asked = requests.link(self, row).map_err(|why| {
                    Refusal::new(format!(
                        "{pr} is open and not linked: {why}\n{} links it",
                        by_hand(row.task.as_str(), &row.row)
                    ))
                })?;
                out.print(format_args!("{asked}"))?;
            }
            None => out.print(format_args!(
                "{} prints the questions on it\n",
                by_hand("<task>", "<row>")
            ))?,
        }
        out.print(format_args!(
            "it is a draft: once each question is answered, `gh pr ready {pr}` opens it to its reviewers\n"
        ))
    }
}

/// Where the request that names the page's commit is opened and merged.
pub trait Requests {
    /// Who sees `repo`, in GitHub's word.
    fn visibility(&self, repo: &Repo) -> Result<String, Refusal>;
    /// Opens `offer`.
    fn open(&self, offer: &Offer<'_>) -> Result<PullRequestRef, Refusal>;
    /// Links `offered` to `row` with the caller as its author: what `co pr link` prints, the questions on it.
    fn link(&self, offered: &Offered<'_>, row: &Subtask) -> Result<String, Refusal>;
    /// Merges `pr` at `head`, refused while an approval is missing.
    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal>;
}

/// The company's own: gh as its shim runs it, and `co pr merge`.
pub(crate) struct CompanyRequests<'a> {
    /// The folder in which they run: the main checkout, or one that holds the branch of a request.
    pub(crate) main: &'a Path,
    /// The environment gh and co run with.
    pub(crate) env: &'a Env,
}

impl Requests for CompanyRequests<'_> {
    fn visibility(&self, repo: &Repo) -> Result<String, Refusal> {
        let route = format!("repos/{repo}");
        let gh = [
            "gh-app",
            "gh",
            "api",
            "--method=GET",
            "--jq=.visibility",
            &route,
        ];
        let said = self.ran(Command::new(
            [CompanyRequests::own()?]
                .into_iter()
                .chain(gh.map(str::to_owned)),
            CALL,
        ))?;
        Ok(String::from_utf8_lossy(&said.stdout).trim().to_owned())
    }

    fn open(&self, offer: &Offer<'_>) -> Result<PullRequestRef, Refusal> {
        let gh = [
            CompanyRequests::own()?,
            "gh-app".to_owned(),
            "gh".to_owned(),
        ];
        let create =
            Command::new(gh.into_iter().chain(offer.call()), CALL).input(offer.text());
        let said = self.ran(create)?;
        let link = String::from_utf8_lossy(&said.stdout).trim().to_owned();
        link.parse()
            .map_err(|e| Refusal::new(format!("gh pr create answered {link:?}: {e}")))
    }

    fn link(&self, offered: &Offered<'_>, row: &Subtask) -> Result<String, Refusal> {
        let (pr, head) = (offered.pr.to_string(), offered.head.as_str());
        let args = [
            "pr",
            "link",
            row.task.as_str(),
            &pr,
            "--row",
            &row.row,
            "--head",
            head,
            "--branch",
        ];
        let args = args.into_iter().chain([offered.branch]).map(str::to_owned);
        let done = self.ran(Command::new(
            [CompanyRequests::own()?].into_iter().chain(args),
            CALL,
        ))?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal> {
        let args =
            ["pr", "merge", &pr.to_string(), "--at", head.as_str()].map(str::to_owned);
        self.ran(Command::new(
            [CompanyRequests::own()?].into_iter().chain(args),
            MERGE,
        ))
        .map(drop)
    }
}

impl CompanyRequests<'_> {
    /// Opens the draft `pr` to its reviewers; one that is open to them stays so.
    pub(crate) fn ready(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        self.marks(CompanyRequests::own()?, &[&pr.to_string()])
    }

    /// Turns `pr` back into a draft by the program `co`; one that is a draft stays so.
    pub(crate) fn to_draft(&self, co: &str, pr: &PullRequestRef) -> Result<(), Refusal> {
        self.marks(co.to_owned(), &["--undo", &pr.to_string()])
    }

    fn marks(&self, co: String, words: &[&str]) -> Result<(), Refusal> {
        let gh = ["gh-app", "gh", "pr", "ready"].iter().chain(words);
        let gh = gh.map(|&word| word.to_owned());
        self.ran(Command::new([co].into_iter().chain(gh), CALL))
            .map(drop)
    }

    /// This program.
    pub(crate) fn own() -> Result<String, Refusal> {
        let own = env::current_exe()
            .map_err(|e| Refusal::new(format!("co's own program: {e}")))?;
        Ok(own.to_string_lossy().into_owned())
    }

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
    /// The row of a task that the request is for.
    pub row: Option<Subtask>,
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
        let ours = self.here().repository()?;
        let Some(request) = self.asked(&ours, &next)? else {
            let branch = next.branch();
            if self.here().tip(&self.here().address()?, &branch)?.is_none() {
                self.push(&head, &next)?;
            }
            let offer = Offer {
                repo: &ours,
                branch: &branch,
                title: &next.title(),
                body: &next.body(),
                alone: GOES_LIVE,
            };
            let link = self.requests.open(&offer)?;
            out.print(format_args!("{link} names {newest}\n"))?;
            let tip = self.here().tip(&self.here().address()?, &branch)?;
            let head =
                tip.ok_or_else(|| Refusal::new(format!("origin has no {branch}")))?;
            let offered = Offered {
                pr: &link,
                branch: &branch,
                head: &head,
            };
            offered.asks(self.requests, self.row.as_ref(), out)?;
            return out.print(format_args!(
                "once the approvals that `co pr state {link}` asks for are in, run `co page \
                 live` again: it merges the request and brings the page live\n"
            ));
        };
        self.requests.merge(&request.reference, &request.head_sha)?;
        out.print(format_args!("merged {}\n", request.reference))?;
        let (head, named) = self.fetched()?;
        self.pull(&head, &named, out)?;
        if named.rev != newest.rev {
            out.print(format_args!(
                "{newest} is newer: run `co page live` again\n"
            ))?;
        }
        Ok(())
    }

    /// The open request that a run before made for one of the commits of `next`, the newest first: it goes in before a
    /// newer commit gets its own. Refused where the newest commit's was closed.
    fn asked(&self, ours: &Repo, next: &Next) -> Result<Option<PullRequest>, Refusal> {
        let pushed = self.here().git(&[
            "ls-remote",
            &self.here().address()?,
            &format!("refs/heads/{BRANCH}*"),
        ])?;
        let mut closed = None;
        for one in &next.brings {
            let branch = one.commit.page_branch();
            if !pushed
                .lines()
                .any(|line| line.ends_with(&format!("refs/heads/{branch}")))
            {
                continue;
            }
            // Without a request, a run before ended right after it pushed the branch.
            if let Ok(request) =
                self.github
                    .pull_request(Some(&branch), Some(ours), &self.main)
            {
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
        let head = self.here().fetched()?;
        let page = self.page_at(&head)?;
        Ok((head, page))
    }

    /// The page that `commit` of the main checkout names.
    fn page_at(&self, commit: &Sha) -> Result<Commit, Refusal> {
        let web = self.here().git(&["show", &format!("{commit}:{WEB}")])?;
        let web: Web = web
            .parse()
            .map_err(|e| Refusal::new(format!("{WEB} at {commit} does not read: {e}")))?;
        Ok(web.into())
    }

    /// The newest commit after `named` that [`Commit::prove_early`] proves; none where `named` is it. Each newer one that
    /// it does not prove is said on `out`. None either where nothing of the page changed since `named`, which `out` hears:
    /// the next commit that changes it brings the others along.
    fn next(&self, named: &Commit, out: &mut dyn Write) -> Result<Option<Next>, Refusal> {
        let unread =
            |e| Refusal::new(format!("cannot read what {} merged: {e}", named.repo));
        let tip = self.here().tip(&named.url(), "main")?;
        let tip =
            tip.ok_or_else(|| Refusal::new(format!("{} has no main", named.repo)))?;
        let held = self.github.contains(&named.repo, &named.rev, tip.as_str());
        if !held.map_err(unread)? {
            let why = format!(
                "{named} is not on its repository's main, so no commit comes after it"
            );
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
            match newest.prove_early(self.github) {
                Ok(proof) => {
                    if !self.changes_the_page(named, &newest).map_err(unread)? {
                        out.print(format_args!(
                            "{newest} changes nothing of the page since {}: no request\n",
                            named.rev
                        ))?;
                        return Ok(None);
                    }
                    let named = named.clone();
                    return Ok(Some(Next {
                        named,
                        newest,
                        proof,
                        brings,
                    }));
                }
                Err(e @ CommitError::Unread { .. }) => return Err(e.into()),
                Err(e) => out.print(format_args!("passed over: {e}\n"))?,
            }
            brings.remove(0);
        }
        Ok(None)
    }

    /// Whether a file of the page differs between `named` and the `newest` commit after it. A compare too long for GitHub to
    /// tell whole counts as one that does.
    fn changes_the_page(
        &self,
        named: &Commit,
        newest: &Commit,
    ) -> Result<bool, GitHubError> {
        let compared = self
            .github
            .whole_compare(&named.repo, &named.rev, &newest.rev);
        match compared {
            Ok(compare) => Ok(compare.paths().iter().any(|path| path.starts_with(PAGE))),
            Err(GitHubError::Capped { .. }) => Ok(true),
            Err(error) => Err(error),
        }
    }

    /// Pushes the branch of `next`: one commit on `head` that names the newest commit in [`WEB`] and changes no other
    /// line. It is made of git's objects alone, so nothing in the main checkout moves.
    fn push(&self, head: &Sha, next: &Next) -> Result<(), Refusal> {
        let Next { named, newest, .. } = next;
        let web = self.here().git(&["show", &format!("{head}:{WEB}")])?;
        if web.matches(named.rev.as_str()).count() != 1 {
            return Err(Refusal::new(format!(
                "{WEB} does not hold {} once",
                named.rev
            )));
        }
        let web = web.replace(named.rev.as_str(), newest.rev.as_str());
        let id = |told: String| told.trim().to_owned();
        let mut made = id(self.here().fed(&["hash-object", "-w", "--stdin"], &web)?);
        // From the file up: each folder is written anew with the new id in the old one's place.
        for (folder, entry) in
            [(format!("{head}:build"), WEB), (head.to_string(), "build")]
        {
            let old = id(self
                .here()
                .git(&["rev-parse", &format!("{head}:{entry}")])?);
            let tree = self.here().git(&["ls-tree", "-z", &folder])?;
            let name = entry.rsplit('/').next().unwrap_or(entry);
            let (was, is) = (format!("{old}\t{name}\0"), format!("{made}\t{name}\0"));
            made = id(self
                .here()
                .fed(&["mktree", "-z"], &tree.replace(&was, &is))?);
        }
        let who = self.here().git(&["var", "GIT_COMMITTER_IDENT"])?;
        let who = who.split_inclusive('>').next().unwrap_or_default();
        let message = format!("{}\n\nSigned-off-by: {who}\n", next.title());
        let commit = id(self
            .here()
            .fed(&["commit-tree", &made, "-p", head.as_str()], &message)?);
        self.here()
            .git(&[
                "push",
                "--quiet",
                &self.here().address()?,
                &format!("{commit}:refs/heads/{}", next.branch()),
            ])
            .map(drop)
    }

    /// Brings `head`, which names `page`, into the main checkout, whose hook starts the update, and waits until the
    /// page's server serves it. Refused where the pull brings more than the page: that restarts every service.
    fn pull(
        &self,
        head: &Sha,
        page: &Commit,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let here = self.here().commit("HEAD")?;
        if self.page_at(&here)?.rev != page.rev {
            let branch = self.here().git(&["branch", "--show-current"])?;
            if branch.trim() != MAIN {
                return Err(Refusal::new(format!(
                    "the main checkout is on {:?}, not {MAIN}",
                    branch.trim()
                )));
            }
            let changed = self.here().git(&[
                "diff",
                "--name-only",
                "-z",
                here.as_str(),
                head.as_str(),
                "--",
                "build",
            ])?;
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
            self.here()
                .git(&["merge", "--ff-only", "--quiet", head.as_str()])?;
            out.print(format_args!("pulled {head}\n"))?;
        }
        match self.page.serves(&page.rev, SERVES)? {
            Served::Commit(serves) if serves == page.rev => {
                out.print(format_args!("live: {page}\n"))
            }
            Served::Commit(serves) => Err(Refusal::new(format!(
                "the page's server serves {serves}, not {page}: `co update`'s log says why"
            ))),
            Served::Unnamed => Err(Refusal::new(format!(
                "the page's server names no commit, so nobody knows whether it serves {page}"
            ))),
            Served::Nobody => Err(Refusal::new("the page's server does not answer")),
        }
    }

    /// The main checkout, as git reads and writes it.
    fn here(&self) -> GitIn<'_> {
        GitIn::of(&self.main, self.env)
    }
}

/// Whether a change of `file` reaches more than the page: the version of `co`, its acts, or settings that a service reads
/// only at its start. A table that is not among the settings counts as one of those.
fn more_than_page(file: &str) -> bool {
    let settings = file.strip_prefix("build/").is_some_and(|name| {
        let known = Setting::ALL
            .into_iter()
            .find(|setting| setting.file() == name);
        known.map_or(!name.contains('/') && name.ends_with(".toml"), |setting| {
            setting.when_read() != Read::AtEachUse
        })
    });
    let holds = |folder: &str| {
        file.strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    file != WEB && (settings || holds(FOLDER) || holds(ACTS))
}

/// A commit that the page is to be served at.
trait PageBranch {
    /// The branch of the request that names it.
    fn page_branch(&self) -> String;
}

impl PageBranch for Sha {
    fn page_branch(&self) -> String {
        format!("{BRANCH}{}", self.short_sha())
    }
}

/// The page's next step: from the commit that main names to the newest one whose checks passed.
struct Next {
    named: Commit,
    newest: Commit,
    /// On what the newest one is proven.
    proof: Proof,
    /// What merged between the two, newest first.
    brings: Vec<Landed>,
}

impl Next {
    /// The branch of the request, one for each commit: two runs at once meet there.
    fn branch(&self) -> String {
        self.newest.rev.page_branch()
    }

    fn title(&self) -> String {
        format!(
            "chore(web): serve the page at {}",
            self.newest.rev.short_sha()
        )
    }

    fn body(&self) -> String {
        let Next {
            named,
            newest,
            proof,
            brings,
        } = self;
        let left = match proof {
            Proof::Main => "",
            Proof::Request(_) => {
                "- Its checks on `main`, which go on. Where they fail, a revert in the page's repository and `co page live` \
                 after it bring the page before back.\n"
            }
        };
        let brings: String = brings.iter().map(|one| format!("  - {one}\n")).collect();
        let (url, rev, old) = (newest.url(), &newest.rev, &named.rev);
        format!(
            "The page gets its newest checked version.\n\n**Changes**\n- `{WEB}` names {url}/commit/{rev} in place of \
             `{old}`.\n- It brings, newest first:\n{brings}\n**Verified**\n- The commit comes after the old one on \
             `main`: `co page live` asked GitHub.\n- How it was tested: {proof}.\n\n**Not verified**\n{left}- The page in a \
             browser. `co update` asks the page's server for this commit and goes back to the old one without the \
             right answer.\n"
        )
    }
}
