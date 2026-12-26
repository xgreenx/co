//! `co msg send`: a message's text, its addresses and its merge line, and what the send prints.

use super::asking::asks;
use super::asks::Unexpected;
use super::changed::UnreadSetting;
use super::{ANSWER, EmptyPlaces, Mail, Opener, Print as _, StaysOpen};
use clap::Args;
use co_core::company::OWNER_WORD;
use co_core::daemon::ask;
use co_core::{AskedMethod, Group, LONGEST_TEXT, MANAGER, MergeTable, PullRequestRef, Refusal, Repo, Sha};
use co_github::{FileDiff, GitHubError, RequiredChecks};
use co_messages::envelope::{ByItself, Kind, MergeAsk, MessageId, Outgoing, SendRoute, SentTo};
use co_messages::files::{Attached, Described, FileKind, Picked};
use co_messages::messages::record::What;
use co_messages::queue::{QueueCheck, Resolve, ResolveRoute, Resolved};
use co_store::called::called;
use co_store::task::Turn;
use jiff::Timestamp;
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;
use std::fs;
use std::io::{self, Read as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::slice;
use std::str::FromStr;

/// Where a message's text comes from: a file, or standard input for `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyFile {
    /// Standard input.
    Stdin,
    /// A file.
    Path(PathBuf),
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
        };
        read.map_err(|e| Refusal::new(format!("cannot read --body-file {self}: {e}")))
    }
}

/// The branch a merge line's head merges into, its repository's main, by its full ref so a tag of that name cannot
/// answer for it.
const MAIN: &str = "refs/heads/main";

/// `co msg send`.
#[derive(Debug, Args)]
pub struct Send {
    /// A session name or local_… id, a role, or manager.
    pub to: String,
    /// The message; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
    /// An FYI: it needs no answer, so it never keeps the recipient busy nor stays an open ask, and it rides with the
    /// recipient's next prompt. With `--re`, an acknowledgement: it closes the ask and rides with the asker's next
    /// wake; an answer that unblocks the asker goes without it, and prompts.
    #[arg(long)]
    pub notice: bool,
    /// A review sent to `reviewer` may go to a free performance engineer when no reviewer is free.
    #[arg(long)]
    pub no_deadline: bool,
    /// The message to you, `M-…`, this one answers: an open ask leaves your queue, and `to` must name its sender. The
    /// answer asks nothing back, unless `--ask` does. One `to` never sent you is answered by a new message.
    #[arg(long, conflicts_with = "no_deadline")]
    pub re: Option<MessageId>,
    /// With `--re`: the answer asks one back, such as new work, and stays open for its reader until answered.
    #[arg(long, requires = "re", conflicts_with = "notice")]
    pub ask: bool,
    /// With `--re`, to `owner`: a file that goes with the answer, 50 MB at most, up to 10 of them. They see a picture,
    /// open a PDF or a text, and save any other. It is taken from your own work folder; a text is refused where the
    /// page may not show what it says, and nobody reads the others: look at each yourself.
    #[arg(long, requires = "re", value_name = "PATH")]
    pub file: Vec<PathBuf>,
    /// A merge line: the pull request to merge, sent as `merge <link> at <sha>`, `tested on <commit>`, `merges by
    /// <method>` and `checks: <how they stand>` above the body: the main commit the head last merged in, read from
    /// GitHub, the method approvals.toml gives the repository or a merge commit with `--joint`, and the head's required
    /// checks. A line more names each test run approvals.toml asks for the files the pull request changes and the body
    /// does not name, and, sent from the branch's folder, each changed settings file of the company that does not read. You alone read which reviews it still needs, your own approve left out, and for a joint request
    /// those of each pull request the body links whose head it holds. Its merge answers it and tells you with a notice
    /// that rides, or prompts when another head was merged.
    #[arg(long, requires = "sha", conflicts_with_all = ["notice", "re", "no_deadline"])]
    pub merge: Option<PullRequestRef>,
    /// With `--merge`: the head to merge.
    #[arg(long, requires = "merge")]
    pub sha: Option<String>,
    /// With `--merge`: it is a joint request, which merges by a merge commit whatever the repository's method, so the
    /// pull requests it joins count as merged.
    #[arg(long, requires = "merge")]
    pub joint: bool,
    /// With `--merge`: nothing else has to happen before the merge, but for each `--after`. The line says so above the
    /// body.
    #[arg(long, requires = "merge", conflicts_with = "joint")]
    pub by_itself: bool,
    /// With `--by-itself`: a pull request that has to merge first; name each one.
    #[arg(long, requires = "by_itself")]
    pub after: Vec<PullRequestRef>,
}

impl Send {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// What it asks of its recipients: a notice with `--notice`, else an ask.
    pub fn kind(&self) -> Kind {
        if self.notice { Kind::Notice } else { Kind::Ask }
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let text = self.body_file.read()?;
        let files = self.stored(mail)?;
        let mut merge = self.merge_ask(mail.github)?;
        let landing = match &mut merge {
            Some(merge) => {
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
                Some(Landing {
                    tested_on: merge.tested_on.clone(),
                    method: match merge.joint {
                        true => AskedMethod::Merge,
                        false => table.method_of(&merge.pr.repo),
                    },
                    by_itself: merge.by_itself.clone(),
                    checks: HeadChecks::of(mail.github, merge)?,
                    unnamed,
                    settings,
                })
            }
            None => None,
        };
        let places = merge.as_ref().zip(landing.as_ref()).map(|(merge, landing)| {
            let head = landing.checks.head().cloned().or_else(|| merge.sha.parse().ok());
            Places::asked(merge, head, &text)
        });
        let aimless = merge.is_some() && What::said(&text).is_none();
        let unasked = merge.is_none().then(|| Unasked::of(&self.to, &text)).flatten();
        let held = !self.notice && (self.ask || self.re.is_none());
        let unheld = !held && self.to != OWNER_WORD && asks(&text);
        let (sent, told) = match self.re {
            Some(item) => {
                let answer = Resolve::Re {
                    item,
                    to: self.to.clone(),
                    text,
                    notice: self.notice,
                    ask: self.ask,
                    files: files.iter().cloned().map(Picked::from).collect(),
                };
                let resolved = ask::<ResolveRoute>(mail.daemon, &answer, ANSWER)?;
                let told = match &resolved {
                    Resolved::Plain(_) => Some(Told::New { item, to: &self.to }),
                    Resolved::Sent(_) if unheld => Some(Told::Unheld { notice: self.notice }),
                    Resolved::Sent(_) | Resolved::Parked(_) => None,
                };
                (resolved.sent().map_err(Unexpected::Parked)?, told)
            }
            None => {
                let text = match merge.as_ref().zip(landing.as_ref()) {
                    Some((MergeAsk { pr, sha, .. }, landing)) => format!("merge {pr} at {sha}\n{landing}{text}"),
                    None => text,
                };
                let outgoing = Outgoing {
                    kind: self.kind(),
                    address: self.to.clone(),
                    text,
                    no_deadline: self.no_deadline,
                    merge,
                };
                let told = match (aimless, unheld) {
                    (true, _) => Some(Told::Aimless),
                    (false, true) => Some(Told::Unheld { notice: true }),
                    (false, false) => None,
                };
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
        if let Some(unasked) = unasked {
            mail.out.print(unasked)?;
        }
        if let Some(landing) = landing {
            mail.out.print(&landing)?;
            if landing.checks.hold() {
                mail.out
                    .print(format_args!("the {} can't merge this yet\n", called(MANAGER)))?;
            }
        }
        if let Some(places) = places {
            mail.out.print(places.read(mail.github, mail.places))?;
        }
        Ok(ExitCode::SUCCESS)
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

    /// The merge line `--merge` and `--sha` ask, with the main commit its head was tested on: the merge base of the
    /// head and its repository's main as GitHub holds them now. None without `--merge`.
    fn merge_ask(&self, github: &Opener<'_>) -> Result<Option<MergeAsk>, Refusal> {
        let Some((pr, sha)) = self.merge.clone().zip(self.sha.clone()) else {
            return Ok(None);
        };
        if self.after.contains(&pr) {
            return Err(Refusal::new(format!(
                "{pr} cannot wait for its own merge: --after names another one."
            )));
        }
        let tested_on = github()?
            .merge_base(&pr.repo, MAIN, &sha)
            .map(String::from)
            .map_err(|e| {
                Refusal::new(format!(
                    "cannot read the main commit {sha} was tested on, its merge base with {}'s {MAIN}: {e}",
                    pr.repo
                ))
            })?;
        Ok(Some(MergeAsk {
            pr,
            sha,
            tested_on,
            joint: self.joint,
            unnamed: None,
            by_itself: self.by_itself.then(|| ByItself {
                after: self.after.clone(),
            }),
        }))
    }
}

/// What the sender of an answer reads under the line of its send.
enum Told<'a> {
    /// It asks something, and its reader owes it no answer; whether it went as a notice.
    Unheld { notice: bool },
    /// A merge line that doesn't say what gets better and for whom.
    Aimless,
    /// `to` never sent the sender `item`.
    New { item: MessageId, to: &'a str },
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Told::Unheld { notice: false } => {
                writeln!(f, "this answer asks; its reader is not held to it without --ask")
            }
            Told::Unheld { notice: true } => writeln!(f, "this notice asks; its reader is not held to it"),
            Told::Aimless => writeln!(
                f,
                "it doesn't say what gets better and for whom. Where the merge is the owner's, it joins the owner's list \
                 only with one plain sentence of at most {LONGEST_TEXT} characters that holds no link:\n{}",
                What::EXAMPLE
            ),
            Told::New { item, to } => writeln!(f, "{item} is no message of {to}'s to you, so it went as a new message"),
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
        let mut words = line.split_whitespace().map(|word| word.trim_end_matches([',', '.']));
        words.next().filter(|word| word.eq_ignore_ascii_case("merge"))?;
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
    /// How it merges: by the repository's method in approvals.toml, a joint request by a merge commit.
    method: AskedMethod,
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
        writeln!(f, "tested on {}\nmerges by {}", self.tested_on, self.method)?;
        if let Some(by_itself) = &self.by_itself {
            writeln!(f, "{by_itself}")?;
        }
        writeln!(f, "checks: {}", self.checks)?;
        write!(f, "{}", self.unnamed)?;
        self.settings.iter().try_for_each(|one| writeln!(f, "{one}"))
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
    /// The checks of the head `merge` names, by one read of its pull request.
    fn of(github: &Opener<'_>, merge: &MergeAsk) -> Result<HeadChecks, Refusal> {
        Ok(match github()?.checks(slice::from_ref(&merge.pr)) {
            Ok(mut read) => match read.remove(&merge.pr) {
                Some(ci) if ci.head.as_str().starts_with(&merge.sha) => HeadChecks::Read {
                    checks: ci.required_checks(),
                    head: ci.head,
                },
                Some(ci) => HeadChecks::Moved(ci.head),
                None => HeadChecks::Unshown,
            },
            Err(e) => HeadChecks::Unread(e),
        })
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
                RequiredChecks::Failed(_) | RequiredChecks::Untested(_) | RequiredChecks::Running(_) => true,
            },
            HeadChecks::Moved(_) | HeadChecks::Unshown | HeadChecks::Unread(_) => true,
        }
    }
}

impl fmt::Display for HeadChecks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeadChecks::Read { checks, .. } => write!(f, "{checks}"),
            HeadChecks::Moved(head) => write!(f, "not read: the pull request is at {head}"),
            HeadChecks::Unshown => f.write_str("not read: GitHub shows no such pull request"),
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
    fn of(table: &MergeTable, repo: &Repo, files: Option<Result<Vec<FileDiff>, GitHubError>>, text: &str) -> Unnamed {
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

/// The pull requests a merge line is about: the one it names, or for a joint request those its text links.
struct Places {
    pr: PullRequestRef,
    /// Its head; none where the line names a short one and GitHub showed none that begins with it.
    head: Option<Sha>,
    joint: bool,
    parts: Vec<PullRequestRef>,
}

impl Places {
    fn asked(merge: &MergeAsk, head: Option<Sha>, text: &str) -> Places {
        let linked: BTreeSet<PullRequestRef> = PullRequestRef::linked(text).filter(|_| merge.joint).collect();
        Places {
            pr: merge.pr.clone(),
            head,
            joint: merge.joint,
            parts: linked.into_iter().filter(|part| *part != merge.pr).collect(),
        }
    }

    /// The reviews they lack. The line is sent by now, so a failed read is told and refuses nothing.
    fn read(self, github: &Opener<'_>, places: &EmptyPlaces<'_>) -> Lacking {
        let Some(head) = &self.head else {
            let why = Refusal::new("the line names a short head, and GitHub showed none that begins with it");
            return Lacking(vec![(None, Vacant::Unread(why))]);
        };
        if !self.joint {
            return Lacking(vec![(None, Vacant::of(places(&self.pr, head)))]);
        }
        let heads = match self.heads(github, head) {
            Ok(heads) => heads,
            Err(why) => return Lacking(vec![(None, Vacant::Unread(why))]),
        };
        let lacks = heads.into_iter().map(|(part, head)| {
            let vacant = Vacant::of(places(&part, &head));
            (Some(part), vacant)
        });
        Lacking(lacks.collect())
    }

    /// Its parts that the joint head `joint` holds, each with its head.
    fn heads(&self, github: &Opener<'_>, joint: &Sha) -> Result<Vec<(PullRequestRef, Sha)>, Refusal> {
        let github = github()?;
        let mut read = github.checks(&self.parts)?;
        let mut held = Vec::new();
        for part in self.parts.iter().filter(|part| part.repo == self.pr.repo) {
            let Some(head) = read.remove(part).map(|ci| ci.head) else {
                continue;
            };
            if github.contains(&part.repo, &head, joint.as_str())? {
                held.push((part.clone(), head));
            }
        }
        Ok(held)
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
    fn of(read: Result<Option<Vec<Group>>, Refusal>) -> Vacant {
        match read {
            Ok(Some(groups)) => Vacant::Groups(groups),
            Ok(None) => Vacant::NoApprove,
            Err(why) => Vacant::Unread(why),
        }
    }
}

/// What the author reads of each: a line for one that lacks a review, with its link in a joint request. It is empty for
/// a joint request that holds none its text links.
struct Lacking(Vec<(Option<PullRequestRef>, Vacant)>);

impl fmt::Display for Lacking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            writeln!(
                f,
                "cannot tell which reviews are missing: the text links no request this head holds"
            )?;
        }
        for (part, vacant) in &self.0 {
            let on = part.as_ref().map(|part| format!(" on {part}")).unwrap_or_default();
            match vacant {
                Vacant::Groups(groups) if groups.is_empty() => {}
                Vacant::Groups(groups) => writeln!(f, "still empty{on}: {}; ask one", Turn::positions(groups))?,
                Vacant::NoApprove => writeln!(f, "still empty{on}: no approve counts at the head")?,
                Vacant::Unread(why) => writeln!(f, "cannot tell which reviews are missing{on}: {why}")?,
            }
        }
        Ok(())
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
        if !self.sent.to.is_empty() {
            write!(f, ": {}", names(false))?;
        }
        let rang = names(true);
        if !rang.is_empty() {
            write!(f, "; rang the session of {rang}")?;
        }
        for (name, due) in self.sent.to.iter().filter_map(|r| Some((&r.name, r.due?))) {
            write!(f, "; wakes {name} at {}", Timestamp::from(due).strftime("%H:%M:%SZ"))?;
        }
        for (name, deaf) in self.sent.to.iter().filter_map(|r| Some((&r.name, r.deaf.as_ref()?))) {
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
            let ids = unopened.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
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
