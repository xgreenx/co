//! `co msg send`: a message's text, its addresses and its merge line, and what the send prints.

use super::{
    ANSWER,
    EmptyPlaces,
    Mail,
    Opener,
    Print as _,
    StaysOpen,
    asks::Unexpected,
    changed::UnreadSetting,
};
use clap::Args;
use co_core::{
    ChangeName,
    Group,
    LONGEST_TEXT,
    MANAGER,
    MergeTable,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    company::OWNER_WORD,
    daemon::ask,
};
use co_github::{
    Answers,
    FileDiff,
    GitHub,
    GitHubError,
    RequiredChecks,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        ByItself,
        Kind,
        MergeAsk,
        MessageId,
        OVERDUE,
        Outgoing,
        SendRoute,
        SentTo,
    },
    files::{
        Attached,
        Described,
        FileKind,
        LARGEST,
        MOST,
        Picked,
    },
    messages::record::What,
    msg::acted::{
        AskedAct,
        Named,
    },
    queue::{
        QueueCheck,
        Resolve,
        ResolveRoute,
        Resolved,
    },
};
use co_review::{
    asked_row::AskedRow,
    merge::{
        Joint,
        MergeWay,
    },
};
use co_store::{
    action::Action,
    called::called,
    order::Subtask,
    task::Turn,
};
use co_sys::Bytes;
use jiff::Timestamp;
use std::{
    convert::Infallible,
    fmt,
    fs,
    io::{
        self,
        Read as _,
    },
    path::PathBuf,
    process::ExitCode,
    slice,
    str::FromStr,
};

/// Where a message's text comes from: a file, or standard input for `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyFile {
    /// Standard input.
    Stdin,
    /// A file.
    Path(PathBuf),
    /// This text, which a command of `co` wrote.
    Text(String),
}

impl FromStr for BodyFile {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<BodyFile, Self::Err> {
        Ok(match text {
            "-" => BodyFile::Stdin,
            path => BodyFile::Path(PathBuf::from(path)),
        })
    }
}

impl fmt::Display for BodyFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BodyFile::Stdin => f.write_str("-"),
            BodyFile::Path(path) => write!(f, "{}", path.display()),
            BodyFile::Text(_) => f.write_str("the form"),
        }
    }
}

impl BodyFile {
    /// What its text says as a `T`.
    pub(crate) fn parsed<T: FromStr<Err: fmt::Display>>(&self) -> Result<T, Refusal> {
        self.read()?.parse().map_err(Refusal::of)
    }

    /// The text it holds.
    pub fn read(&self) -> Result<String, Refusal> {
        let read = match self {
            BodyFile::Stdin => {
                let mut text = String::new();
                io::stdin().read_to_string(&mut text).map(|_| text)
            }
            BodyFile::Path(path) => fs::read_to_string(path),
            BodyFile::Text(text) => Ok(text.clone()),
        };
        read.map_err(|e| Refusal::new(format!("cannot read --body-file {self}: {e}")))
    }
}

/// `co msg send`.
#[derive(Clone, Debug, Args)]
pub struct Send {
    /// The piece of work it is about: a row as `T-0001/Menu`, the review of a request in a role as `<link>#developer`, or
    /// with the link of a design alone everybody on that, who writes it and who reads it.
    /// Whoever works on it reads it, now or when somebody takes it on. Else a team lead, or manager.
    /// A question beside any row goes to `<role>/research/T-0001/<row or subject>`; a worker's name
    /// and a role are refused where a chat of that role answers such questions.
    pub to: String,
    /// The message; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
    /// An FYI, which needs no answer.
    #[arg(long, help = Send::notice_help())]
    pub notice: bool,
    /// The message to you, `M-…`, this one answers: an open ask leaves your queue, and `to` must name its sender. The
    /// answer asks nothing back, unless `--ask` or an act says so. One `to` never sent you is answered by a new message.
    #[arg(long)]
    pub re: Option<MessageId>,
    /// It asks for words back: it stays open for its reader until answered, whatever they do meanwhile. A new message says
    /// one of `--ask`, `--notice`, `--merge` and the four acts below. With `--re`, the answer asks one back.
    #[arg(long, conflicts_with_all = ["notice", "merge", "verdict", "link", "take", "end"])]
    pub ask: bool,
    /// Its reader's verdict on this change answers it. It ends once each act that you name is done or can't come any more;
    /// name an act again for each thing.
    #[arg(long, value_name = "change", conflicts_with_all = ["notice", "merge"])]
    pub verdict: Vec<ChangeName>,
    /// Its reader's link of this change, or of a request to this row, answers it.
    #[arg(long, value_name = "change or task/row", conflicts_with_all = ["notice", "merge"])]
    pub link: Vec<Named>,
    /// Its reader's take of this row answers it.
    #[arg(long, value_name = "task/row", conflicts_with_all = ["notice", "merge"])]
    pub take: Vec<Subtask>,
    /// The end of this row answers it, whoever writes it.
    #[arg(long, value_name = "task/row", conflicts_with_all = ["notice", "merge"])]
    pub end: Vec<Subtask>,
    /// The row of yours that waits for the answer, so that `co take` gives you another one meanwhile. Without it, it is the
    /// one that the text names, else the one of a request linked there, else the only one you hold.
    #[arg(long, value_name = "task/row", conflicts_with = "notice")]
    pub row: Option<Subtask>,
    /// With `--re`, to `owner`: a file that goes with the answer.
    #[arg(long, requires = "re", value_name = "PATH", help = Send::file_help())]
    pub file: Vec<PathBuf>,
    /// A merge line: the pull request to merge, sent as `merge <link> at <sha>`, `tested on <commit>`, `merges by
    /// <method>` and `checks: <how they stand>` above the body: the main commit the head last merged in, read from
    /// GitHub, the method that the merge asks for, and the head's required checks. A joint request merges by hand, and
    /// the line says so: its head holds rows of several members, or another request that its description links. A line
    /// more names each test run approvals.toml asks for the files the pull request changes and the body does not
    /// name, and, sent from the branch's folder, each changed settings file of the company that does not read.
    /// You alone read which reviews it still needs, your own approve left out: a joint request's are read at its own
    /// head, and what it joins needs none. Its merge answers it and tells you with a notice that rides, or prompts when
    /// another head was merged.
    #[arg(long, requires = "sha", conflicts_with_all = ["notice", "re"])]
    pub merge: Option<PullRequestRef>,
    /// With `--merge`: the head to merge.
    #[arg(long, requires = "merge")]
    pub sha: Option<String>,
    /// With `--merge`: nothing else has to happen before the merge, but for each `--after`. The line says so above the
    /// body. A joint request merges by hand all the same.
    #[arg(long, requires = "merge")]
    pub by_itself: bool,
    /// With `--by-itself`: a pull request that has to merge first; name each one.
    #[arg(long, requires = "by_itself")]
    pub after: Vec<PullRequestRef>,
}

impl Send {
    /// What `--notice` does, as its help says it.
    fn notice_help() -> String {
        format!(
            "An FYI: it needs no answer, so it never keeps the recipient busy nor stays an open ask, and it rides with the \
             recipient's next prompt. Unread for {} minutes, it wakes a recipient whose session is down. With `--re`, an \
             acknowledgement: it closes the ask and rides with the asker's next wake. An answer to an `--ask` prompts the \
             asker with it too, and any other that unblocks them goes without it; `co msg taken` alone wakes nobody",
            OVERDUE.as_secs() / 60
        )
    }

    /// What `--file` does, as its help says it.
    fn file_help() -> String {
        format!(
            "With `--re`, to `owner`: a file that goes with the answer, {} at most, up to {MOST} of them. They see a picture, \
             open a PDF or a text, and save any other. It is taken from your own work folder; a text is refused where the \
             page may not show what it says, and nobody reads the others: look at each yourself",
            Bytes(LARGEST)
        )
    }

    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// The acts it asks for.
    fn acts(&self) -> Vec<AskedAct> {
        let verdicts = self.verdict.iter().cloned().map(AskedAct::Verdict);
        verdicts
            .chain(self.link.iter().cloned().map(AskedAct::Link))
            .chain(self.take.iter().cloned().map(AskedAct::Take))
            .chain(self.end.iter().cloned().map(AskedAct::End))
            .collect()
    }

    /// What answers it by `--ask` and its acts; none where it has none of them.
    fn answered_by(&self) -> Option<AnsweredBy> {
        let acts = self.acts();
        match self.ask {
            true => Some(AnsweredBy::Words),
            false => (!acts.is_empty()).then_some(AnsweredBy::Acts(acts)),
        }
    }

    /// What a new message with the merge line `merge` asks of its recipients. Refused where it says neither that it asks
    /// nothing nor what answers it.
    fn kind(&self, merge: Option<MergeAsk>) -> Result<Kind, Refusal> {
        if self.notice {
            return Ok(Kind::Notice);
        }
        let by = merge.map(AnsweredBy::Merge).or_else(|| self.answered_by());
        by.map(Kind::Ask).ok_or_else(|| self.untold())
    }

    /// The refusal of a send that does not say what answers it: the same call with each flag that does.
    fn untold(&self) -> Refusal {
        let call = format!("co msg send {} --body-file {}", self.to, self.body_file);
        Refusal::new(format!(
            "not sent: it does not say what answers it. Send it again as one of these:\n\
             - its reader's words answer it: `{call} --ask`\n\
             - it asks nothing: `{call} --notice`\n\
             - its reader's verdict answers it: `{call} --verdict <change>`\n\
             - its reader's link of a request does: `{call} --link <change or task/row>`\n\
             - its reader's take of a row does: `{call} --take <task/row>`\n\
             - the end of a row does: `{call} --end <task/row>`"
        ))
    }

    /// Whether it asks something new, no answer and no merge line.
    pub(crate) fn asks_anew(&self) -> bool {
        !self.notice && self.re.is_none() && self.merge.is_none()
    }

    /// The request whose link alone it goes to; none for an answer and a merge line, which one reader gets.
    pub fn to_request(&self) -> Option<PullRequestRef> {
        let is_one = self.re.is_some() || self.merge.is_some();
        self.to.parse().ok().filter(|_| !is_one)
    }

    /// Runs it once for each of `all`, and names whom it did not reach. Refused where it reached nobody.
    pub fn run_for(
        self,
        all: &[Action],
        mail: &mut Mail<'_>,
    ) -> Result<ExitCode, Refusal> {
        let text = BodyFile::Text(self.body_file.read()?);
        let mut missed = Vec::new();
        for action in all {
            let one = Send {
                to: action.to_string(),
                body_file: text.clone(),
                ..self.clone()
            };
            if let Err(why) = one.run(mail) {
                missed.push(format!("- {action}: {}\n", why.reason()));
            }
        }
        if missed.len() == all.len() {
            return Err(Refusal::new(format!(
                "it reached nobody on the design:\n{}",
                missed.concat()
            )));
        }
        if !missed.is_empty() {
            mail.out
                .print(format_args!("not reached:\n{}", missed.concat()))?;
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let asks = self.answered_by();
        let held = asks.is_some() || self.merge.is_some();
        if self.row.is_some() && !held {
            return Err(Refusal::new(
                "--row tells which row waits for an answer, and this message asks for none: add --ask, or the act that answers it",
            ));
        }
        let text = self.body_file.read()?;
        let files = self.stored(mail)?;
        let (mut merge, checks) = self.merge_ask(mail.github)?.unzip();
        let landing = match merge.as_mut().zip(checks) {
            Some((merge, checks)) => {
                let table = (mail.merges)()?;
                let own = mail.from.owns(&merge.pr.repo);
                let files = match own || table.asks_runs(&merge.pr.repo) {
                    true => Some((mail.github)()?.pr_files(&merge.pr)),
                    false => None,
                };
                let settings = match &files {
                    Some(Ok(files)) if own => mail.from.unread(files, &merge.sha),
                    _ => Vec::new(),
                };
                let unnamed = Unnamed::of(&table, &merge.pr.repo, files, &text);
                merge.unnamed = unnamed.asked().map(<[String]>::to_vec);
                let head = checks.head().cloned().or_else(|| merge.sha.parse().ok());
                Some(Landing {
                    tested_on: merge.tested_on.clone(),
                    way: head.map(|head| (mail.way)(&merge.pr, &head)).transpose()?,
                    by_itself: merge.by_itself.clone(),
                    checks,
                    unnamed,
                    settings,
                })
            }
            None => None,
        };
        let to_merge = merge
            .as_ref()
            .zip(landing.as_ref())
            .map(|(merge, landing)| {
                let head = landing
                    .checks
                    .head()
                    .cloned()
                    .or_else(|| merge.sha.parse().ok());
                (merge.pr.clone(), head)
            });
        let aimless = merge.is_some() && What::said(&text).is_none();
        let unasked = merge
            .is_none()
            .then(|| Unasked::of(&self.to, &text))
            .flatten();
        let mut waits = AskedRow::NoneHeld;
        let (sent, told) = match self.re {
            Some(item) => {
                if held {
                    waits = self.waits(mail, &text)?;
                }
                let answer = Resolve::Re {
                    item,
                    to: self.to.clone(),
                    text,
                    notice: self.notice,
                    ask: asks,
                    files: files.iter().cloned().map(Picked::from).collect(),
                    about: waits.told().cloned(),
                };
                let resolved = ask::<ResolveRoute>(mail.daemon, &answer, ANSWER)?;
                let told = match &resolved {
                    Resolved::Plain(_) => Some(Told::New { item, to: &self.to }),
                    Resolved::Sent(_) | Resolved::Parked(_) => None,
                };
                (resolved.sent().map_err(Unexpected::Parked)?, told)
            }
            None => {
                let text = match merge.as_ref().zip(landing.as_ref()) {
                    Some((MergeAsk { pr, sha, .. }, landing)) => {
                        format!("merge {pr} at {sha}\n{landing}{text}")
                    }
                    None => text,
                };
                if held {
                    waits = self.waits(mail, &text)?;
                }
                let outgoing = Outgoing {
                    kind: self.kind(merge)?,
                    address: self.to.clone(),
                    text,
                    about: waits.told().cloned(),
                };
                let told = aimless.then_some(Told::Aimless);
                (ask::<SendRoute>(mail.daemon, &outgoing, ANSWER)?, told)
            }
        };
        mail.out.print(Sent {
            address: &self.to,
            sent: &sent,
        })?;
        for file in files.iter().filter(|file| file.kind != FileKind::Text) {
            mail.out.print(format_args!(
                "with {}: nobody looked in it for a key or a name\n",
                Described(file)
            ))?;
        }
        if let Some(told) = told {
            mail.out.print(told)?;
        }
        mail.out.print(waits)?;
        if let Some(unasked) = unasked {
            mail.out.print(unasked)?;
        }
        if let Some(landing) = landing {
            mail.out.print(&landing)?;
            if landing.checks.hold() {
                mail.out.print(format_args!(
                    "the {} can't merge this yet\n",
                    called(MANAGER)
                ))?;
            }
        }
        if let Some((pr, head)) = to_merge {
            mail.out
                .print(Vacant::read(&pr, head.as_ref(), mail.places))?;
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Which row of the sender's waits for the answer to `text`. One that is not known keeps no ask from its reader, but
    /// for one that `--row` names.
    fn waits(&self, mail: &Mail<'_>, text: &str) -> Result<AskedRow, Refusal> {
        match (mail.rows)(self.row.clone(), &self.acts(), text) {
            Err(error) if self.row.is_none() => {
                tracing::warn!(%error, "co msg send: which row waits for the answer is not known");
                Ok(AskedRow::NoneHeld)
            }
            // No act can end such an ask.
            Ok(AskedRow::Unplanned(row)) => {
                Err(Refusal::new(format!("not sent: {row} is no row of a plan")))
            }
            row => row,
        }
    }

    /// The files `--file` names, stored for the answer.
    fn stored(&self, mail: &Mail<'_>) -> Result<Vec<Attached>, Refusal> {
        if self.file.is_empty() {
            return Ok(Vec::new());
        }
        if self.to != OWNER_WORD {
            return Err(Refusal::new(format!(
                "--file goes with an answer to {OWNER_WORD} alone: tell {} the path in your words",
                self.to
            )));
        }
        (mail.outbox)()?.store_all(&self.file, mail.daemon)
    }

    /// The merge line `--merge` and `--sha` ask, with how the checks of its head stand, and the commit that this was tested
    /// on: the merge base of the head and the branch that it goes into, as GitHub holds them now. None without `--merge`.
    fn merge_ask(
        &self,
        github: &Opener<'_>,
    ) -> Result<Option<(MergeAsk, HeadChecks)>, Refusal> {
        let Some((pr, sha)) = self.merge.clone().zip(self.sha.clone()) else {
            return Ok(None);
        };
        if self.after.contains(&pr) {
            return Err(Refusal::new(format!(
                "{pr} cannot wait for its own merge: --after names another one."
            )));
        }
        let github = github()?;
        let (base, checks) = HeadChecks::of(&*github, &pr, &sha);
        let tested_on = base
            .map_or_else(|| github.repo_default_branch(&pr.repo), Ok)
            // By its full name, for which no tag can answer.
            .and_then(|base| {
                github.merge_base(&pr.repo, &format!("refs/heads/{base}"), &sha)
            })
            .map(String::from)
            .map_err(|e| {
                Refusal::new(format!(
                    "cannot read the commit {sha} was tested on, its merge base with the branch of {} that it goes into: {e}",
                    pr.repo
                ))
            })?;
        let merge = MergeAsk {
            pr,
            sha,
            tested_on,
            unnamed: None,
            by_itself: self.by_itself.then(|| ByItself {
                after: self.after.clone(),
            }),
        };
        Ok(Some((merge, checks)))
    }
}

/// What a sender reads under the line of its send.
enum Told<'a> {
    /// A merge line that doesn't say what gets better and for whom.
    Aimless,
    /// `to` never sent the sender `item`.
    New { item: MessageId, to: &'a str },
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Told::Aimless => writeln!(
                f,
                "it doesn't say what gets better and for whom. Where the merge is the owner's, it joins the owner's list \
                 only with one plain sentence of at most {LONGEST_TEXT} characters that holds no link:\n{}",
                What::EXAMPLE
            ),
            Told::New { item, to } => writeln!(
                f,
                "{item} is no message of {to}'s to you, so it went as a new message"
            ),
        }
    }
}

/// A text sent without `--merge` whose first line that isn't empty opens as a merge line does, `merge <link>`: nothing
/// merges by it, and its writer would wait. A quoted line opens with `>` and is none.
struct Unasked<'a> {
    /// Whom it went to.
    to: &'a str,
    /// The pull request it names.
    pr: PullRequestRef,
    /// The head it names after `at`; none where it names none.
    sha: Option<String>,
}

impl<'a> Unasked<'a> {
    /// The merge line that `text`, sent to `to`, seems to be; none where it opens otherwise.
    fn of(to: &'a str, text: &str) -> Option<Unasked<'a>> {
        let line = text
            .lines()
            .map(|line| line.replace("**", ""))
            .find(|line| !line.trim().is_empty())?;
        let mut words = line
            .split_whitespace()
            .map(|word| word.trim_end_matches([',', '.']));
        words
            .next()
            .filter(|word| word.eq_ignore_ascii_case("merge"))?;
        let pr = words.next()?.parse().ok()?;
        let sha = words
            .next()
            .filter(|word| *word == "at")
            .and_then(|_| words.next())
            .map(str::to_owned);
        Some(Unasked { to, pr, sha })
    }
}

impl fmt::Display for Unasked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unasked { to, pr, sha } = self;
        let sha = sha.as_deref().unwrap_or("<head>");
        writeln!(
            f,
            "it opens as a merge line does, and merges nothing: `co msg send {to} --merge {pr} --sha {sha} --body-file -`, \
             without that line, makes it one"
        )
    }
}

/// What a merge line adds to its author's words, for the manager and the author alike.
struct Landing {
    /// The main commit the head's checks ran on.
    tested_on: String,
    /// How it merges; none where nobody tells which whole commit the line names.
    way: Option<MergeWay>,
    /// Its author's word that nothing else has to happen first.
    by_itself: Option<ByItself>,
    /// How the head's required checks stand.
    checks: HeadChecks,
    /// The test runs its author's words leave out.
    unnamed: Unnamed,
    /// The settings files it changes that do not read.
    settings: Vec<UnreadSetting>,
}

impl fmt::Display for Landing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "tested on {}", self.tested_on)?;
        match &self.way {
            Some(MergeWay {
                method,
                joint,
                above,
            }) => {
                let by_hand = match joint {
                    Joint::No => "",
                    Joint::Whole => ", by hand: it is a joint request",
                    Joint::Unmerged => {
                        ", by hand: it is a joint request, and none of those it joins counts as merged: the repository allows no merge commit"
                    }
                };
                write!(f, "merges by {method}{by_hand}")?;
                if let Some(above) = above {
                    write!(
                        f,
                        ", since {above} stands on its branch and keeps its reviews so"
                    )?;
                }
                writeln!(f)
            }
            None => writeln!(f, "how it merges is not read: it names no whole commit"),
        }?;
        if let Some(by_itself) = &self.by_itself {
            writeln!(f, "{by_itself}")?;
        }
        writeln!(f, "checks: {}", self.checks)?;
        write!(f, "{}", self.unnamed)?;
        self.settings
            .iter()
            .try_for_each(|one| writeln!(f, "{one}"))
    }
}

/// How the required checks of a merge line's head stand.
enum HeadChecks {
    /// As GitHub has them, at the pull request's whole head.
    Read { head: Sha, checks: RequiredChecks },
    /// The pull request is at this other head.
    Moved(Sha),
    /// GitHub did not show the pull request.
    Unshown,
    /// GitHub did not answer.
    Unread(GitHubError),
}

impl HeadChecks {
    /// Those of the head `sha` of `pr`, by one read of it, and the branch that it goes into where it was read.
    fn of(
        github: &dyn GitHub,
        pr: &PullRequestRef,
        sha: &str,
    ) -> (Option<String>, HeadChecks) {
        let read = github.checks(slice::from_ref(pr)).and_then(Answers::whole);
        let ci = match read {
            Ok(mut read) => match read.remove(pr) {
                Some(ci) => ci,
                None => return (None, HeadChecks::Unshown),
            },
            Err(e) => return (None, HeadChecks::Unread(e)),
        };
        let checks = match ci.head.as_str().starts_with(sha) {
            true => HeadChecks::Read {
                checks: ci.required_checks(),
                head: ci.head,
            },
            false => HeadChecks::Moved(ci.head),
        };
        (Some(ci.base), checks)
    }

    /// The pull request's whole head, where it is the one the merge line names.
    fn head(&self) -> Option<&Sha> {
        match self {
            HeadChecks::Read { head, .. } => Some(head),
            HeadChecks::Moved(_) | HeadChecks::Unshown | HeadChecks::Unread(_) => None,
        }
    }

    /// Whether they keep the pull request from merging now; a head without checks merges where no rule requires one.
    fn hold(&self) -> bool {
        match self {
            HeadChecks::Read { checks, .. } => match checks {
                RequiredChecks::Passed => false,
                RequiredChecks::Absent(required) => !required.is_empty(),
                RequiredChecks::Failed(_)
                | RequiredChecks::Untested(_)
                | RequiredChecks::Running(_) => true,
            },
            HeadChecks::Moved(_) | HeadChecks::Unshown | HeadChecks::Unread(_) => true,
        }
    }
}

impl fmt::Display for HeadChecks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeadChecks::Read { checks, .. } => write!(f, "{checks}"),
            HeadChecks::Moved(head) => {
                write!(f, "not read: the pull request is at {head}")
            }
            HeadChecks::Unshown => {
                f.write_str("not read: GitHub shows no such pull request")
            }
            HeadChecks::Unread(e) => write!(f, "not read: {e}"),
        }
    }
}

/// What a merge line's text leaves out of the test runs approvals.toml asks for the files it changes.
enum Unnamed {
    /// Nothing asks for the files of the repository.
    Unasked,
    /// The runs it does not name; none where it names each.
    Runs(Vec<String>),
    /// GitHub did not list the files, so no one compared them.
    Unread(GitHubError),
}

impl Unnamed {
    /// What `text` leaves out for `files`, those a pull request of `repo` changes; none where they were not asked for.
    fn of(
        table: &MergeTable,
        repo: &Repo,
        files: Option<Result<Vec<FileDiff>, GitHubError>>,
        text: &str,
    ) -> Unnamed {
        match files {
            None => Unnamed::Unasked,
            Some(Ok(files)) => {
                let paths: Vec<&str> = files.iter().flat_map(FileDiff::paths).collect();
                Unnamed::Runs(table.unnamed_runs(repo, &paths, text))
            }
            Some(Err(e)) => Unnamed::Unread(e),
        }
    }

    /// The runs it does not name, where the table asks some of the repository and the files were read.
    fn asked(&self) -> Option<&[String]> {
        match self {
            Unnamed::Runs(runs) => Some(runs),
            Unnamed::Unasked | Unnamed::Unread(_) => None,
        }
    }
}

impl fmt::Display for Unnamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unnamed::Unasked => Ok(()),
            Unnamed::Runs(runs) => runs.iter().try_for_each(|run| {
                writeln!(
                    f,
                    "does not hold the words `{run}`, the run approvals.toml asks for the files it changes"
                )
            }),
            Unnamed::Unread(e) => {
                writeln!(
                    f,
                    "may lack a run approvals.toml asks for: cannot read the files it changes: {e}"
                )
            }
        }
    }
}

/// How the reviews of one pull request stand at its head, its author's own approve left out.
enum Vacant {
    /// These groups have no approve; none where each has one.
    Groups(Vec<Group>),
    /// No approve counts there, so nothing says which it needs.
    NoApprove,
    /// They did not read.
    Unread(Refusal),
}

impl Vacant {
    /// The reviews that `pr` lacks at `head`; none for `head` where the line names a short one and GitHub
    /// showed none that begins with it. The line is sent by now, so a failed read is told and refuses nothing.
    fn read(pr: &PullRequestRef, head: Option<&Sha>, places: &EmptyPlaces<'_>) -> Vacant {
        let Some(head) = head else {
            let why =
                "the line names a short head, and GitHub showed none that begins with it";
            return Vacant::Unread(Refusal::new(why));
        };
        match places(pr, head) {
            Ok(Some(groups)) => Vacant::Groups(groups),
            Ok(None) => Vacant::NoApprove,
            Err(why) => Vacant::Unread(why),
        }
    }
}

/// What the author reads of it; nothing where no review is missing.
impl fmt::Display for Vacant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Vacant::Groups(groups) if groups.is_empty() => Ok(()),
            Vacant::Groups(groups) => {
                writeln!(f, "still empty: {}; ask one", Turn::positions(groups))
            }
            Vacant::NoApprove => {
                writeln!(f, "still empty: no approve counts at the head")
            }
            Vacant::Unread(why) => {
                writeln!(f, "cannot tell which reviews are missing: {why}")
            }
        }
    }
}

/// The line `co msg send` prints: the id, the address, who got it, whose session rang, when a quiet window lets it wake
/// the others and who cannot hear it; then a line for each member its limits kept it
/// from, one naming the messages it cites that its sender or a recipient cannot open, and one for the question that its
/// answer leaves open.
pub(crate) struct Sent<'a> {
    /// The address it was sent to.
    pub(crate) address: &'a str,
    /// Who got it.
    pub(crate) sent: &'a SentTo,
}

impl fmt::Display for Sent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = |rang: bool| {
            self.sent
                .to
                .iter()
                .filter(move |r| r.rang || !rang)
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        write!(f, "sent {} to {}", self.sent.id, self.address)?;
        match (&self.sent.action, self.sent.to.is_empty()) {
            (Some(_), true) => match self.sent.comes.as_slice() {
                [] => f.write_str(": nobody works on it now, so it waits there")?,
                [one] => write!(
                    f,
                    ": nobody works on it now. {one} goes on with it once free, and hears of it before where a command \
                     in the background keeps their chat"
                )?,
                several => {
                    let names: Vec<&str> =
                        several.iter().map(|name| name.as_str()).collect();
                    write!(
                        f,
                        ": nobody works on it now. The first free one of {} goes on with it, or hears of it where a \
                         command in the background keeps their chat",
                        names.join(", ")
                    )?
                }
            },
            (Some(_), false) => write!(f, ": {} works on it", names(false))?,
            (None, true) => {}
            (None, false) => write!(f, ": {}", names(false))?,
        }
        let rang = names(true);
        if !rang.is_empty() {
            write!(f, "; rang the session of {rang}")?;
        }
        for (name, due) in self.sent.to.iter().filter_map(|r| Some((&r.name, r.due?))) {
            write!(
                f,
                "; wakes {name} at {}",
                Timestamp::from(due).strftime("%H:%M:%SZ")
            )?;
        }
        for (name, deaf) in self
            .sent
            .to
            .iter()
            .filter_map(|r| Some((&r.name, r.deaf.as_ref()?)))
        {
            write!(f, "; {name} was {deaf}")?;
        }
        writeln!(f)?;
        if let Some(pr) = &self.sent.draft {
            writeln!(
                f,
                "{pr} is a draft, which nobody reviews: make it ready with `gh pr ready`, and `co` calls its reviewers by \
                 itself."
            )?;
        }
        for over in &self.sent.passed_over {
            writeln!(f, "passed over {over}.")?;
        }
        let unopened = &self.sent.unopened;
        if !unopened.is_empty() {
            let ids = unopened
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let it = if unopened.len() == 1 { "it" } else { "them" };
            writeln!(
                f,
                "it cites {ids}, which you or a recipient cannot open: quote the part they need instead of {it}."
            )?;
        }
        if let Some(question) = self.sent.question {
            writeln!(f, "{}", StaysOpen(question))?;
        }
        if let Some(line) = self.sent.line {
            writeln!(
                f,
                "{line} is a merge line, so it stays open until its pull request merges; an answer without --notice ends it."
            )?;
        }
        Ok(())
    }
}
