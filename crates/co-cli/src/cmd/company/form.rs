//! The form of a review: `co pr take` writes it, `co verdict <link>` hands it in.

use std::{
    collections::BTreeSet,
    fmt,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use co_core::{
    Beginning as _,
    ChangeName,
    Decision,
    DecisionId,
    IfThere as _,
    NamesChange as _,
    OfPath as _,
    PullRequestRef,
    Refusal,
    RoleKey,
    Scope,
    Sha,
    Subject,
    TaskId,
};
use co_github::{
    GitHub,
    PullRequest,
    Source,
    Words,
};
use co_messages::queue::{
    QueueCheck,
    Stop,
};
use co_review::{
    answers::ToReview,
    findings::Findings,
    form::{
        Approves,
        DraftWords,
        Filled,
        Form as _,
        FormAt,
        FormError,
        Moved,
        ReviewForm,
    },
    live::{
        Live,
        Reads,
    },
    reading::Reading,
    verdict::Reviewer,
};
use co_store::{
    roster::Roster,
    store::Store,
    task::Task,
};

use super::{
    Keys,
    rounds::Questions,
    verdict::{
        Asking,
        Given,
        Judged,
        Leaves,
        Said,
        VerdictReads,
    },
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        hook::{
            post::Conversation,
            seen::{
                LOOKS,
                Seen,
            },
        },
        msg::Print as _,
    },
};

/// A form as it lies in its file.
pub struct Written {
    /// The file.
    pub path: PathBuf,
    /// Why a trace of the change may be missing in it; empty where none is.
    pub lacks: String,
    form: ReviewForm,
    /// Whether it was there before, of the same commit, and its reviewer has the change.
    pub again: bool,
    /// The number and the place of each of its findings whose file a push changed since it was written.
    moved: Vec<(usize, String)>,
}

impl Written {
    /// The commit that the review is of.
    pub fn head(&self) -> &Sha {
        &self.form.head
    }

    /// Writes into it that its reviewer is given `scope` of the change.
    pub fn gives(&mut self, scope: Scope) -> Result<(), Refusal> {
        self.form.gives(scope)?;
        Ok(self.form.write(&self.path)?)
    }

    /// The call that approves the request without an edit of the form; none where the form alone takes what is left.
    pub fn line(&self) -> Option<String> {
        self.form.line()
    }

    /// The number of the round that a question opened; none before the first hand-in.
    pub fn open_round(&self) -> Option<usize> {
        self.form.open_round().filter(|round| *round > 1)
    }

    /// A line for each finding whose file a push changed since the form was written.
    pub fn look_again(&self) -> String {
        let look = |(number, place): &(usize, String)| {
            format!("look again at finding {number}, whose file changed: {place}\n")
        };
        self.moved.iter().map(look).collect()
    }
}

/// The forms of the member that this session is.
pub struct Forms<'p> {
    place: &'p crate::Company<'p>,
    store: &'p Store,
    /// The member's work folder.
    folder: PathBuf,
    /// The position that the review is given for; none for its own.
    on_behalf: Option<String>,
    /// The request that the member reviews apart from its own work on it, and the role: its self-review has a form too.
    apart: Option<(PullRequestRef, RoleKey)>,
}

impl<'p> Forms<'p> {
    /// Refused for a session that is no standing member: it has no folder to keep one in.
    pub fn of(
        place: &'p crate::Company<'p>,
        store: &'p Store,
        on_behalf: Option<String>,
    ) -> Result<Forms<'p>, Refusal> {
        let roster = Roster::of(store)?;
        let co = place.acting(store)?;
        let member = co.standing(&roster)?.name.clone();
        let apart = match on_behalf {
            Some(_) => None,
            None => co.review_apart()?,
        };
        Ok(Forms {
            place,
            store,
            folder: place.home()?.work().join(member),
            on_behalf,
            apart,
        })
    }

    /// Where the form of the review of `pr` lies.
    pub fn path(&self, pr: &PullRequestRef) -> PathBuf {
        let apart = self.apart.as_ref().filter(|(of, _)| of == pr);
        let position = self.on_behalf.as_deref();
        let position = position.or(apart.map(|(_, role)| role.as_str()));
        ReviewForm::path(&self.folder, pr, position)
    }

    /// Writes the `words` said of `pr`, a draft that `task` links, into a form of its review: its file. Refused where one lies
    /// there, since what it holds stands nowhere else.
    pub(crate) fn begin(
        &self,
        task: &TaskId,
        pr: &PullRequestRef,
        words: DraftWords,
    ) -> Result<PathBuf, Refusal> {
        let path = self.path(pr);
        if path.exists() {
            return Err(Refusal::new(format!(
                "your review lies in the form {}: write them there",
                path.display()
            )));
        }
        let form = words.form(task.clone(), pr, self.on_behalf.as_deref())?;
        form.write(&path)?;
        Ok(path)
    }

    /// Takes the form away that was begun while `pr` was a draft: a verdict stands in its place.
    pub(crate) fn end_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        let path = self.path(pr);
        match ReviewForm::of(&path, pr) {
            Ok(form) if form.draft => {
                fs::remove_file(&path).of(&path).map_err(Refusal::of)
            }
            Ok(_) | Err(FormError::Absent(_)) => Ok(()),
            Err(broken) => Err(broken.into()),
        }
    }

    /// Whether no form of the review of `pr` lies there.
    pub(crate) fn is_absent(&self, pr: &PullRequestRef) -> bool {
        !self.path(pr).exists()
    }

    /// The folder in which the change of `pr` lies as its reviewer reads it.
    pub fn text(&self, pr: &PullRequestRef) -> PathBuf {
        ReviewForm::text(&self.path(pr))
    }

    /// The file that holds what `conversation` has read of `pr`: one for whoever runs it, its author or a peer.
    pub fn kept(
        &self,
        pr: &PullRequestRef,
        conversation: &Conversation,
    ) -> Result<PathBuf, Refusal> {
        let looks = self.place.home()?.cache(LOOKS).join(conversation.as_str());
        Ok(match ReviewForm::path(&self.folder, pr, None).file_name() {
            Some(name) => looks.join(name),
            None => looks,
        })
    }

    /// The form of the review of `read` at its head, made anew with what is filled in already and is still asked.
    pub fn written(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<Written, Refusal> {
        let pr = &read.reference;
        let path = self.path(pr);
        let old = match ReviewForm::of(&path, pr) {
            Ok(form) => Some(form),
            Err(FormError::Absent(_)) => None,
            Err(broken) => return Err(broken.into()),
        };
        let (fresh, mut asked) = self.fresh(read, (github, source))?;
        let again = old
            .as_ref()
            .is_some_and(|old| old.head == read.head_sha && old.is_given());
        let (form, moved) = match old {
            Some(old) => {
                let moved = (old.head != read.head_sha)
                    .then(|| Moved::between(github, pr, (&old.head, &read.head_sha)));
                let findings = moved.as_ref().map(|moved| old.moved(moved));
                asked.to_answer = self.place.acting(self.store)?.numbered_before(
                    asked.to_answer,
                    (&fresh.task, pr),
                    (&old.head, &read.head_sha),
                    self.on_behalf.as_deref(),
                )?;
                let form = fresh.keeping(old, &asked.to_answer, moved.as_ref())?;
                (form, findings.unwrap_or_default())
            }
            None => (fresh, Vec::new()),
        };
        form.write(&path)?;
        Ok(Written {
            path,
            lacks: asked.lacks,
            form,
            again,
            moved,
        })
    }

    /// A form of the review of `read` at its head in which nothing is filled in, and what it asks.
    fn fresh(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<(ReviewForm, ToReview), Refusal> {
        let pr = &read.reference;
        let mut co = self.place.acting(self.store)?;
        let on_behalf = self.on_behalf.as_deref();
        let task = co.reviewer(pr, on_behalf)?.task.id;
        let asking = Asking {
            place: self.place,
            co: &co,
            github,
            source,
            read,
            on_behalf,
        };
        let asked = asking.asked(&task.parse().map_err(Refusal::of)?)?;
        let reads = Reads {
            github,
            config: self.place.config()?,
            approvals: &co.stored_reviews(github),
        };
        let live = Live::read(&reads, pr, Some(&read.head_sha));
        let Some(live) = live.as_ref().and_then(|live| live.at(&read.head_sha)) else {
            return Err(Refusal::new(format!(
                "the files that {pr} changes at {} do not read",
                read.head_sha
            )));
        };
        let linted = live
            .base_sha
            .clone()
            .and_then(|base| self.place.lints_say(pr, base, read.head_sha.clone()));
        let at = FormAt {
            pr,
            head: &read.head_sha,
            live,
            linted: linted.as_ref(),
            on_behalf,
        };
        let asked = asked.unwrap_or_default();
        let clone = Given::clone_here(&pr.repo);
        let mut form = co.review_form(github, at, &asked.to_answer, clone)?;
        form.draft = read.unready();
        Ok((form, asked))
    }
}

/// What a reviewer reads once its verdict is recorded, one comment or one entry of the thread.
struct Told {
    part: Part,
    /// Its first line, which no other one has.
    heading: String,
    text: String,
}

/// Where a reviewer reads it, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// Before all others: a person's words, or a decision of the owner, on a file that a finding stands at.
    OnFinding,
    /// What people of the repository wrote.
    Comments,
    /// The thread.
    Thread,
}

/// What stands on a request, its comments and its thread, that the conversation of its reviewer has not yet: as much as one
/// output holds, of each part the oldest first.
struct Latest {
    told: Vec<Told>,
    /// How many more there are.
    left: usize,
    /// The file of the thread.
    thread: PathBuf,
    /// Where it is written down what the conversation has; none outside of one.
    seen: Option<Seen>,
    /// What did not read, a line each: its reader looks for itself.
    unread: Vec<String>,
}

impl Latest {
    /// The most characters of all that is printed at once: a command's longer output does not stand whole in a conversation.
    const MOST: usize = 25_000;

    /// Of `pr`, for `reviewer`, whose review holds `findings`. What does not read is named: a verdict waits for no answer of
    /// GitHub's.
    fn of(
        (place, store): (&crate::Company<'_>, &Store),
        github: &impl GitHub,
        (pr, reviewer): (&PullRequestRef, &Reviewer),
        findings: &Findings,
    ) -> Result<Latest, Refusal> {
        let mut unread = Vec::new();
        let spoken = github.spoken(pr).unwrap_or_else(|error| {
            unread.push(format!("What people wrote on {pr} does not read: {error}"));
            Vec::new()
        });
        let approvals = &place.config()?.approvals;
        let comments = spoken.into_iter().map(|one| {
            let note = one.note.cleaned(|text| approvals.secret(text).is_some());
            Told {
                part: match findings.stand_at(&note.text) {
                    true => Part::OnFinding,
                    false => Part::Comments,
                },
                heading: note.heading(),
                text: Words(&note).to_string(),
            }
        });
        let mut told: Vec<Told> = comments.collect();
        let task = &reviewer.task;
        let change = ChangeName::from(pr.clone());
        let named = task
            .first_name(&change.subject())
            .change()
            .unwrap_or(change);
        let thread = store.root().join(&task.id).join(Task::thread_path(&named));
        // The author hears what is asked of it by message.
        if !reviewer.is_author(pr) {
            // It has no file before its first entry.
            let file = fs::read_to_string(&thread).if_there();
            let file = file.unwrap_or_else(|error| {
                unread.push(format!("{} does not read: {error}", thread.display()));
                None
            });
            let file = file.unwrap_or_default();
            let texts = task.thread_texts(&pr.into(), &file).into_iter();
            let others = texts.filter(|(entry, _)| {
                task.voice(entry) != reviewer.voice() || *entry.role() != reviewer.role
            });
            told.extend(others.map(|(_, text)| {
                let decides = DecisionId::named_in(text).next().is_some();
                Told {
                    part: match decides && findings.stand_at(text) {
                        true => Part::OnFinding,
                        false => Part::Thread,
                    },
                    heading: text.lines().next().unwrap_or_default().to_owned(),
                    text: format!("{}\n\n", text.beginning(Latest::MOST)),
                }
            }));
        }
        let conversation = Conversation::of_env(place.env());
        let seen = conversation.zip(place.home().ok());
        let seen = seen.map(|(conversation, home)| Seen::of(home, &conversation));
        if let Some(seen) = &seen {
            let all: Vec<String> = told.iter().map(|one| one.heading.clone()).collect();
            let has = seen.has(&all).unwrap_or_else(|error| {
                tracing::warn!(%error, "what the conversation has of them is not known");
                BTreeSet::new()
            });
            told.retain(|one| !has.contains(&one.heading));
        }
        told.sort_by_key(|one| one.part);
        let all = told.len();
        let mut used = 0;
        let fits = |one: &Told| {
            let before = used;
            used += one.text.chars().count();
            // The first one stands alone where it is longer than all may be.
            before == 0 || used <= Latest::MOST
        };
        let told: Vec<Told> = told.into_iter().take_while(fits).collect();
        Ok(Latest {
            left: all - told.len(),
            told,
            thread,
            seen,
            unread,
        })
    }

    /// Prints it to the reviewer of the request at `link`, whose verdict is recorded, and what that verdict leaves to it.
    fn print(&self, link: &str, out: &mut dyn Write) -> Result<Leaves, Refusal> {
        out.print(self)?;
        if self.told.is_empty() {
            return Ok(match self.unread.is_empty() {
                true => Leaves::Nothing,
                false => Leaves::More,
            });
        }
        if let Some(seen) = &self.seen {
            let headings = self.told.iter().map(|one| one.heading.as_str());
            if let Err(error) = seen.told(headings) {
                tracing::warn!(%error, "what stands on the request is not noted as told");
            }
        }
        if self.left > 0 {
            out.print(format_args!(
                "{} more did not fit: read them on {link} and in {}.\n",
                self.left,
                self.thread.display()
            ))?;
        }
        out.print(format_args!(
            "Your verdict is recorded, and what stands above was not in this conversation. Only where it changes a finding, hand \
             in again: `co verdict {link}` writes the form for that. Else you are done, with no further call.\n"
        ))?;
        Ok(Leaves::More)
    }
}

impl fmt::Display for Latest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for unread in &self.unread {
            writeln!(f, "{unread}. Read it yourself: does your verdict stand?")?;
        }
        for part in self.told.chunk_by(|one, next| one.part == next.part) {
            match part.first().map(|one| one.part) {
                Some(Part::OnFinding) => {
                    writeln!(f, "First, what is said on a file of your findings:")?;
                }
                Some(Part::Comments) => {
                    writeln!(f, "What people of the repository wrote on it:")?;
                }
                Some(Part::Thread) => {
                    writeln!(f, "Its thread, {}:", self.thread.display())?;
                }
                None => {}
            }
            part.iter().try_for_each(|one| f.write_str(&one.text))?;
        }
        Ok(())
    }
}

/// A review whose form is not there: it was handed in, or never written.
pub struct Anew {
    pub(crate) pr: PullRequestRef,
    pub(crate) on_behalf: Option<String>,
}

impl Anew {
    /// Writes the form of another verdict of the member of `place`, where its last one is of the live head, and says how it is
    /// handed in; else says that there is none.
    pub(crate) fn written(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: &VerdictReads<'_, impl GitHub>,
    ) -> Refusal {
        self.lay(place, store, reads)
            .unwrap_or_else(|refused| refused)
    }

    fn lay(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: &VerdictReads<'_, impl GitHub>,
    ) -> Result<Refusal, Refusal> {
        let Anew { pr, on_behalf } = self;
        let forms = Forms::of(place, store, on_behalf)?;
        let absent = || Refusal::of(FormError::Absent(forms.path(&pr)));
        let last = {
            let co = place.acting(store)?;
            let reviewer = co.reviewer(&pr, forms.on_behalf.as_deref())?;
            let thread = reviewer.task.thread(&(&pr).into());
            let own = thread.iter().rev().find(|entry| {
                entry.verdict().is_some()
                    && reviewer.task.voice(entry) == reviewer.voice()
                    && *entry.role() == reviewer.role
            });
            own.and_then(|entry| entry.sha().cloned())
        };
        let Some(last) = last else {
            return Err(absent());
        };
        let github = reads.github;
        let now = github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
        if now.head_sha != last {
            return Err(absent());
        }
        let form = forms.written(&now, (github, &reads.source))?;
        Ok(Refusal::new(format!(
            "your verdict on {pr} at {last} is recorded, and stands. The form of another one is written: {}. Its `prior` holds each \
             finding of yours that is open. Fill it in, then `co verdict {pr} --last`; with nothing to change, leave it.",
            form.path.display()
        )))
    }
}

/// A form handed in: the verdict that it holds is recorded.
pub struct HandIn {
    path: PathBuf,
    form: ReviewForm,
    /// What the command adds to it.
    pub(crate) said: Said,
}

impl HandIn {
    /// The one of `forms` about `pr`.
    pub(crate) fn of(
        forms: &Forms<'_>,
        pr: &PullRequestRef,
        said: Said,
    ) -> Result<HandIn, Refusal> {
        let path = forms.path(pr);
        let form = ReviewForm::of(&path, pr)?;
        Ok(HandIn { path, form, said })
    }

    /// The same, with what `line` says written into its file first: a refusal, a draft and a push leave it there.
    pub(crate) fn approving(
        forms: &Forms<'_>,
        pr: &PullRequestRef,
        (line, said): (Approves, Said),
    ) -> Result<HandIn, Refusal> {
        let mut form = HandIn::of(forms, pr, said)?;
        form.form.approves(&line)?;
        form.form.write(&form.path)?;
        Ok(form)
    }
}

impl Command for HandIn {
    /// A `changes` stops the work it judges, and an approve steps forward.
    fn queue(&self) -> QueueCheck {
        match self.form.decision() {
            Some(Decision::Changes) => QueueCheck::Stop(Stop::Changes),
            Some(Decision::Approve) | None => QueueCheck::Forward,
        }
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.form.request]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let (pr, head) = (self.form.request.clone(), self.form.head.clone());
        let leaves = Judged::Form(Box::new(self)).on_github(ctx, &checked)?;
        if leaves != Leaves::Round {
            ctx.tells_brief(&pr, &head);
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl HandIn {
    /// Records the verdict and takes the form away; then prints what stands on the request and the conversation lacks. A
    /// review that is asked in rounds records it with the last one: before that its form keeps the round, and the next question
    /// is printed. What the call says beside the form goes into it first, so that no later call has to say it again; a verdict
    /// that is refused takes it out, so that the next call can say it right. Refused naming every gap of the form.
    pub(crate) fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<Leaves, Refusal> {
        let HandIn {
            path,
            mut form,
            said,
        } = self;
        let before = form.clone();
        let beside = said.beside();
        let is_said = !beside.is_empty();
        if is_said {
            form.keeps(beside)?;
            form.write(&path)?;
        }
        let pr = &form.request;
        let link = pr.to_string();
        let now = reads
            .github
            .pull_request(Some(&link), None, Path::new("."))?;
        if now.unready()
            && let Some(refused) = place.acting(store)?.too_early(
                form.task.as_str(),
                pr,
                said.on_behalf.as_deref(),
            )?
        {
            form.draft = true;
            form.write(&path)?;
            return Err(Refusal::new(format!(
                "{refused} Your review stays in its form, {}: `co` tells you once the request is ready.",
                path.display()
            )));
        }
        if now.head_sha != form.head {
            let forms = Forms::of(place, store, said.on_behalf)?;
            let now_written = forms.written(&now, (reads.github, &reads.source))?;
            let gaps = now_written.form.filled().err();
            let gaps = gaps.map(|gaps| gaps.to_string()).unwrap_or_default();
            let again = now_written.look_again();
            // No part of the earlier commit is printed for one of this.
            Reading::remove(&forms.text(pr)).map_err(Refusal::of)?;
            return Err(Refusal::new(format!(
                "no verdict is recorded: {pr} went on from {} to {}. The form {} is brought there and keeps what still \
                 stands. `co pr take {pr}` prints the change as it is now; where it gives no more time, `co pr diff {pr} --since` prints \
                 what changed. Fill in what is empty, then `co verdict {pr} --last` again.\n{again}{gaps}",
                form.head,
                now.head_sha,
                now_written.path.display()
            )));
        }
        let co = place.acting(store)?;
        let reviewer = co.reviewer(pr, said.on_behalf.as_deref())?;
        let questions = Questions {
            pr,
            form: &path,
            beside: form.beside(),
            has_findings: form.has_findings(),
            rounds: place.build().review_rounds(reviewer.role.as_str())?,
        };
        if let Some(open) = form.open_round().filter(|open| said.round != Some(*open))
            && let Some(question) = questions.opens(open)
        {
            out.print(question)?;
            return Ok(Leaves::Round);
        }
        let Filled {
            findings,
            checks,
            critical,
            met,
        } = form.filled().map_err(|gaps| {
            let line = match form.decision() {
                Some(Decision::Changes) => None,
                Some(Decision::Approve) | None => form.line(),
            };
            let line = line.map(|line| {
                format!("\nTo approve, say what is left in one call instead:\n{line}")
            });
            let line = line.unwrap_or_default();
            let read = match form.is_given() {
                true => String::new(),
                false => format!(
                    "\n`co pr take {}` writes `read` with the change that it prints.",
                    form.request
                ),
            };
            Refusal::new(format!(
                "no verdict is recorded: fill in what {} lacks, then `co verdict {}{} --last` again.\n{gaps}{read}{line}",
                path.display(),
                form.request,
                form.names_round()
            ))
        })?;
        let round = form.names_round();
        let mut ended = form.clone();
        let worked = form.round_since().and_then(|since| place.worked(since));
        let rounds = ended.ends_round(place.now(), worked).map_err(|gaps| {
            Refusal::new(format!(
                "the round is not handed in: mend {}, then the same call again.\n{gaps}",
                path.display()
            ))
        })?;
        if let Some(question) = ended.open_round().and_then(|next| questions.opens(next))
        {
            ended.write(&path)?;
            out.print(question)?;
            return Ok(Leaves::Round);
        }
        let latest =
            Latest::of((place, store), reads.github, (pr, &reviewer), &findings)?;
        let decision = form.decision();
        // The reason of an earlier call goes with an approve alone.
        let critical = critical
            .filter(|_| said.critical.is_some() || decision != Some(Decision::Changes));
        let verdict = Given {
            id: form.task,
            subject: Subject::PullRequest(form.request),
            typed: Some(findings),
            has_thread: true,
            rounds,
            said: Said {
                sha: Some(form.head),
                checks: Keys(checks),
                critical,
                clone: form.clone,
                met,
                ..said
            },
        };
        // What refuses it there speaks to who hands in a findings file.
        let anew = match decision {
            Some(Decision::Changes) => String::new(),
            Some(Decision::Approve) | None => format!(
                ", or say it anew with `co verdict {link} approve{round} --last --sha {} --answers -`, a line each on standard input",
                now.head_sha
            ),
        };
        let again = match is_said {
            true => {
                " What this call said beside the form is not kept: say it again, as it is right."
            }
            false => "",
        };
        let held = before.beside();
        let held = match held.is_empty() {
            true => String::new(),
            false => format!(
                " The form holds `{}`, from before: what is wrong of it, change there.",
                held.join("`, `")
            ),
        };
        let mend = format!(
            "Your review stays in its form, {}, which stands for a findings file: mend the answer there and `co verdict {link}{round} --last`{anew}.{again}{held}",
            path.display()
        );
        let leaves = match verdict.write(place, store, reads, out) {
            Ok(leaves) => leaves,
            Err(why) => {
                if is_said {
                    before.write(&path)?;
                }
                return Err(why.and(Refusal::new(mend)));
            }
        };
        // The verdict is recorded, and a form that stays would hand it in twice.
        fs::remove_file(&path).if_there().map_err(|e| {
            Refusal::new(format!(
                "the verdict is recorded, and its form {} stays: {e}",
                path.display()
            ))
        })?;
        let text = ReviewForm::text(&path);
        Reading::remove(&text).map_err(|e| {
            Refusal::new(format!(
                "the verdict is recorded, and the text of the change in {} stays: {e}",
                text.display()
            ))
        })?;
        // Its findings were written before their reviewer read what others say.
        Ok(match latest.print(&link, out)? {
            Leaves::Nothing => leaves,
            more => more,
        })
    }
}
