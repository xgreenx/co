//! `knowledge`: cited decision records per project and repository, and each product repository's playbook.

use std::{
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    PrState,
    PullRequestRef,
    Refusal,
    company::{
        OWNER,
        main_ref,
    },
};
use co_github::{
    Answers,
    GitHub,
};
use co_messages::queue::QueueCheck;
use co_roles::knowledge::{
    Check,
    Checkout,
    Checkouts,
    Finding,
    Gate,
    Knowledge,
    Named,
    Outside,
    Playbooks,
    PrVerdicts,
    State,
    Verdict,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    NO,
};

/// `knowledge`: cited decision records and each product repository's playbook.
#[derive(Debug, Subcommand)]
pub enum KnowledgeArgs {
    /// Layered knowledge: verify records and playbooks, rank similar records, print one repository's playbook.
    Knowledge(KnowledgeCommand),
}

/// The knowledge root and what to do with it.
#[derive(Debug, Args)]
pub struct KnowledgeCommand {
    /// The knowledge root (default: this checkout's `knowledge/`).
    #[arg(long)]
    knowledge: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}

/// What `knowledge` does.
#[derive(Debug, Subcommand)]
enum Action {
    /// Verify every record and playbook; exits 3 on an error.
    Check {
        /// A product checkout to verify citations against.
        #[arg(long = "repo", value_name = "OWNER/REPO=PATH[@REF]")]
        repos: Vec<Named>,
        /// The owner's rule files (JSON lines with id and statement), company layer.
        #[arg(long, value_name = "GLOB")]
        rules: Vec<String>,
        /// Company text to compare records against (docs/decisions.md, CLAUDE.md).
        #[arg(long = "text", value_name = "GLOB")]
        texts: Vec<String>,
        /// A repository the gate cannot clone: its citations are warnings.
        #[arg(long, value_name = "OWNER/REPO")]
        private: Vec<String>,
        /// Refuse edits to records that exist at this ref.
        #[arg(long)]
        base: Option<String>,
        /// A file or commit citation with no checkout to verify against is an error.
        #[arg(long)]
        require_checkouts: bool,
        /// Ask GitHub whether each cited pull request merged.
        #[arg(long)]
        online: bool,
    },
    /// Rank similar records for the knowledge reviewer.
    Pairs {
        /// Only pairs that include a record added since this ref.
        #[arg(long)]
        base: Option<String>,
    },
    /// Print one repository's playbook.
    Load {
        /// A clone of the repository, where its quotes are checked again.
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// `owner/repo`, without a clone or when the clone has no GitHub origin.
        #[arg(long)]
        repo: Option<String>,
        /// Read the playbook as committed at this ref of the knowledge repository: the full name, for git takes a tag
        /// named `origin/main` first, merged or not. The company's main branch without it.
        #[arg(long = "ref")]
        at: Option<String>,
        /// Read the playbook as it is on disk.
        #[arg(long)]
        files: bool,
    },
}

impl Command for KnowledgeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let KnowledgeArgs::Knowledge(args) = self;
        let root = args
            .knowledge
            .unwrap_or_else(|| ctx.company.checkout().join("knowledge"));
        args.command
            .answer(&root, &ctx.company)?
            .print(&mut *ctx.out)
    }
}

impl Action {
    /// What the action prints for the knowledge root `root`, and the code it exits with; `company` serves a check's
    /// config and an online read's GitHub.
    fn answer(self, root: &Path, company: &Company<'_>) -> Result<Answer, Refusal> {
        match self {
            Action::Load {
                cwd,
                repo,
                at,
                files,
            } => {
                let source = if files {
                    Checkout::on_disk(root)
                } else {
                    Checkout::at(root, at.unwrap_or_else(|| main_ref().to_owned()))
                };
                let printed = Playbooks::read(&source)
                    .and_then(|books| books.printout(repo.as_deref(), cwd.as_deref()));
                Ok(match printed {
                    Ok(text) => Answer::out(text),
                    // A session must still start when it has no playbook.
                    Err(why) => {
                        Answer::err(format!("knowledge: {why}\n"), ExitCode::SUCCESS)
                    }
                })
            }
            Action::Pairs { base } => {
                let knowledge = Knowledge::load(root, &company.build().role_settings()?)?;
                let new = base
                    .map(|base| knowledge.added(&base))
                    .transpose()
                    .map_err(|why| Refusal::new(format!("co knowledge pairs: {why}")))?;
                let pairs = knowledge.candidates(new.as_ref());
                let listed = pairs.iter().map(|pair| {
                    let (first, second) = (pair.first, pair.second);
                    let named = format!(
                        "{:.2} {}: {} | {}",
                        pair.score, pair.why, first.id, second.id
                    );
                    format!("{named}\n  {}\n  {}\n", first.statement, second.statement)
                });
                Ok(Answer::out(listed.collect()))
            }
            Action::Check {
                repos,
                rules,
                texts,
                private,
                base,
                require_checkouts,
                online,
            } => {
                let knowledge = Knowledge::load(root, &company.build().role_settings()?)?;
                let config = company.config()?;
                let prs = online
                    .then(|| company.github().map(|gh| knowledge.merged(&gh)))
                    .transpose()?;
                let checkouts: Checkouts = repos
                    .into_iter()
                    .map(|named| (named.repo, named.checkout))
                    .collect();
                let outside = Outside::load(&rules, &texts)?;
                let sentences = outside.sentences(&checkouts)?;
                let gate = Gate {
                    checkouts: &checkouts,
                    outside: &sentences,
                    approvals: &config.approvals,
                    online: prs.as_ref(),
                    require_checkouts,
                    ids: outside.citable(),
                    private: private.iter().map(|r| r.to_lowercase()).collect(),
                };
                let mut findings = knowledge.check(&gate);
                if !sentences.iter().any(|s| s.source.starts_with("rule ")) {
                    findings.push(Finding::warning(
                        Check::Rules,
                        &format!("{OWNER}'s rules"),
                        format!("no rule file read: records were not compared with {OWNER}'s rules"),
                    ));
                }
                if let Some(base) = base {
                    match knowledge.edits(&base) {
                        Ok(edits) => findings.extend(edits),
                        Err(why) => findings.push(Finding::error(
                            Check::Base,
                            "--base",
                            why.to_string(),
                        )),
                    }
                }
                let errors = findings.iter().filter(|f| f.fails()).count();
                let live = knowledge
                    .statuses(&checkouts, prs.as_ref())
                    .values()
                    .filter(|s| s.state == State::Live)
                    .count();
                let listed: String = findings.iter().map(|f| format!("{f}\n")).collect();
                let (records, playbooks) =
                    (knowledge.records().len(), knowledge.playbooks().len());
                let warnings = findings.len() - errors;
                Ok(Answer {
                    out: format!(
                        "{listed}{records} records, {live} live, {playbooks} playbooks, {errors} errors, {warnings} warnings\n"
                    ),
                    err: String::new(),
                    code: if errors > 0 {
                        ExitCode::from(NO)
                    } else {
                        ExitCode::SUCCESS
                    },
                })
            }
        }
    }
}

/// What GitHub says of the records.
trait Merged {
    /// GitHub's answer on each pull request the records cite: merged holds, open or closed is stale, and one GitHub
    /// cannot read is unverified.
    fn merged(&self, github: &dyn GitHub) -> PrVerdicts;
}

impl Merged for Knowledge {
    fn merged(&self, github: &dyn GitHub) -> PrVerdicts {
        let links = self.cited_prs();
        let prs: Vec<PullRequestRef> =
            links.iter().filter_map(|link| link.parse().ok()).collect();
        let (states, unread) = Answers::of(github.pr_states(&prs), &prs).apart();
        PrVerdicts::new(links.into_iter().map(|link| {
            let pr = link.parse::<PullRequestRef>().ok();
            let why = pr.as_ref().and_then(|pr| unread.why(pr));
            let verdict = match (pr.as_ref().and_then(|pr| states.get(pr)), why) {
                (Some(PrState::Merged), _) => Verdict::Ok,
                (Some(state), _) => Verdict::Stale(format!("{link} is {state}")),
                (None, Some(why)) => Verdict::Unverified(why.to_string()),
                (None, None) => Verdict::Unverified(format!("{link} cannot be read")),
            };
            (link.to_owned(), verdict)
        }))
    }
}

/// What a command prints on standard output and error, and the code it exits with.
struct Answer {
    out: String,
    err: String,
    code: ExitCode,
}

impl Answer {
    /// `out` on standard output; exits 0.
    fn out(out: String) -> Answer {
        Answer {
            out,
            err: String::new(),
            code: ExitCode::SUCCESS,
        }
    }

    /// `err` on standard error; exits `code`.
    fn err(err: String, code: ExitCode) -> Answer {
        Answer {
            out: String::new(),
            err,
            code,
        }
    }

    /// Prints it to `out` and standard error, to the code it exits with.
    fn print(self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        self.write(out)
            .map_err(|e| Refusal::new(format!("cannot write the answer: {e}")))?;
        Ok(self.code)
    }

    fn write(&self, out: &mut dyn Write) -> io::Result<()> {
        out.write_all(self.out.as_bytes())?;
        out.flush()?;
        io::stderr().lock().write_all(self.err.as_bytes())
    }
}
