//! The form of a request: `co pr hand <link>` writes it, and hands it in once its author filled it in.

use std::{
    env,
    fmt,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Decision,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    Subject,
    TaskId,
    daemon::ask,
};
use co_github::{
    GitHub,
    GitHubError,
    PullRequest,
};
use co_lints::{
    Kept,
    Linted,
};
use co_messages::{
    envelope::ShowRoute,
    queue::{
        LastMergeLinesRoute,
        QueueCheck,
    },
};
use co_review::{
    answers::{
        AskedAt,
        Callers,
        CodeChecks,
        NoCallers,
    },
    asked_row::AskedRow,
    company::{
        Company,
        CompanyError,
    },
    form::{
        Form as _,
        FormError,
        Moved,
        Request,
        RequestAt,
        RequestForm,
    },
    lacks::Lacks,
    look::LookWords,
};
use co_store::{
    order::Subtask,
    roster::Roster,
    task::{
        NoCarry,
        Of,
        Task,
        Tasks as _,
    },
};

use super::{
    Keys,
    LinkArgs,
    join::Tools,
    own_words::ToldOnce,
    seat::ToAdd,
    verdict::{
        Given,
        Judged,
        Said,
    },
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        callers::InClone,
        msg::{
            ANSWER,
            BodyFile,
            Msg,
            MsgArgs,
            Print,
            Send,
        },
        run::Queue,
    },
};
use co_review::own_piece::ActOn;

/// Hand in an open PR of yours, from the checkout of its branch. The first call writes a form with all that is still to say
/// of it: its text, how to see each row live, the questions on the change, your own review and the merge. Once you filled it
/// in, the same call hands it in: the text, the link with your answers, your review, the merge line, and then it is ready.
/// Each call names all that is missing before anything is written, what `co` would refuse later included. A call that was
/// cut off goes on where it stopped, and after a push the form is brought to the new head with what still stands. While a
/// push to its branch is still being checked, this waits for its end and then goes on.
#[derive(Debug, Args)]
pub struct HandArgs {
    /// The PR: https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The row it is for, once for each of several of one task; those that it is linked to, else the only one you hold,
    /// without it.
    #[arg(long, value_name = "task/row")]
    row: Vec<Subtask>,
}

/// What a hand-in writes, in this order: a request that is ready lacks none of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The request's text.
    Text,
    /// Its link, with the answers and how to see its rows live.
    Link,
    /// Its author's own review.
    Review,
    /// The merge line.
    Line,
    /// The request goes to its reviewers.
    Ready,
}

/// Where a hand-in writes.
pub trait Writes {
    /// Whether `step` is written already.
    fn stands(&mut self, step: Step) -> Result<bool, Refusal>;
    /// Writes `step`.
    fn write(&mut self, step: Step) -> Result<(), Refusal>;
}

impl Step {
    const ALL: [Step; 5] = [
        Step::Text,
        Step::Link,
        Step::Review,
        Step::Line,
        Step::Ready,
    ];

    /// Writes each step that `to` lacks; the first that is refused ends it, and those before it stand.
    pub fn go(to: &mut impl Writes) -> Result<(), Refusal> {
        for step in Step::ALL {
            if to.stands(step)? {
                continue;
            }
            to.write(step).map_err(|why| {
                Refusal::new(format!(
                    "{step} is not written: {why}\nWhat comes before it stands. The same call goes on from here."
                ))
            })?;
        }
        Ok(())
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Text => "the text",
            Step::Link => "the link",
            Step::Review => "your own review",
            Step::Line => "the merge line",
            Step::Ready => "that it is ready",
        })
    }
}

/// An open request as GitHub has it.
struct Opened {
    read: PullRequest,
    /// Its text.
    body: String,
}

impl Opened {
    fn of(github: &impl GitHub, url: &PullRequestRef) -> Result<Opened, Refusal> {
        let read = Opened::read(github, url)?;
        if read.state != PrState::Open {
            return Err(Refusal::new(format!("{url} is not open")));
        }
        let body = github.issue_text(url)?.body.unwrap_or_default();
        Ok(Opened { read, body })
    }

    fn read(
        github: &impl GitHub,
        url: &PullRequestRef,
    ) -> Result<PullRequest, GitHubError> {
        github.pull_request(Some(&url.to_string()), None, Path::new("."))
    }
}

/// A filled form on its way to GitHub and into the company's store.
struct HandsIn<'c, 'a> {
    ctx: &'c mut Context<'a>,
    checked: Checked<HandArgs>,
    /// Its file.
    path: PathBuf,
    form: RequestForm,
    filled: Request,
    opened: Opened,
    /// What the lints say of its head; none where they did not look.
    linted: Option<Linted>,
    /// The same of the checks that its repository keeps.
    kept: Option<Kept>,
    folder: PathBuf,
}

impl HandArgs {
    /// The task and the rows that it is for.
    fn rows(
        &self,
        co: &Company<'_>,
        old: Option<&RequestForm>,
    ) -> Result<(TaskId, Vec<String>), Refusal> {
        let url = &self.url;
        if let Some(first) = self.row.first() {
            if self.row.iter().any(|row| row.task != first.task) {
                return Err(Refusal::new("the rows of one request are of one task"));
            }
            let rows = self.row.iter().map(|row| row.row.clone());
            return Ok((first.task.clone(), rows.collect()));
        }
        // Those that a join brought since are the request's too.
        let with_linked = |task: TaskId, mut rows: Vec<String>| {
            for row in co.own_rows_of(&task, url)? {
                if !rows.contains(&row) {
                    rows.push(row);
                }
            }
            Ok((task, rows))
        };
        if let Some(old) = old {
            return with_linked(old.task.clone(), old.rows());
        }
        let listing = co.store.tasks()?;
        let linked = listing
            .tasks
            .iter()
            .find(|task| task.open() && !task.rows_of(url, Of::Any).is_empty());
        if let Some(task) = linked {
            return with_linked(task.id.parse().map_err(Refusal::of)?, Vec::new());
        }
        match co.asked_row(None, &[], &url.to_string())? {
            AskedRow::One(row) => Ok((row.task, vec![row.row])),
            AskedRow::OneOf(rows) => {
                let rows: Vec<String> = rows.iter().map(ToString::to_string).collect();
                Err(Refusal::new(format!(
                    "name the row that {url} is for with --row, one of {}",
                    rows.join(", ")
                )))
            }
            AskedRow::NoneHeld | AskedRow::Unplanned(_) => Err(Refusal::new(format!(
                "you hold no row that {url} may be for: take one first, `co take <task> <row>`"
            ))),
        }
    }
}

impl Command for HandArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn acts_on(&self) -> Option<ActOn> {
        let work = ActOn::work().change(self.url.clone().into());
        Some(ActOn {
            rows: self.row.clone(),
            ..work
        })
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let url = &self.url;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let folder = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let github = place.github()?.with_reserve();
        let mut opened = Opened::of(&github, url)?;
        if Queue::of(place)?.pushes_end(&url.repo, &opened.read.head_branch)? {
            opened = Opened::of(&github, url)?;
        }
        let mut co = place.judging(store)?;
        co.works_on(url)?;
        let roster = Roster::of(&**store)?;
        let member = place.acting(store)?.standing(&roster)?.name.clone();
        let path = RequestForm::path(&place.home()?.work().join(member), url);
        let old = match RequestForm::of(&path, url) {
            Ok(old) => Some(old),
            Err(FormError::Absent(_)) => None,
            Err(broken) => return Err(broken.into()),
        };
        let (task, rows) = self.rows(&co, old.as_ref())?;
        if self.row.is_empty() {
            let own = rows.iter().map(String::as_str);
            place.in_chat_of((&task, own), Some(url.clone().into()))?;
        }

        let head = &opened.read.head_sha;
        // What they refuse holds the request a draft at the last step all the same.
        let linted = match place.linted(&opened.read) {
            Ok(linted) => linted,
            Err(why) => {
                ctx.out
                    .print(format_args!("the lints did not look at it: {why}\n"))?;
                None
            }
        };
        let kept = place.kept(&opened.read)?;
        let followed = InClone::now(place);
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |clone| clone);
        let at = AskedAt {
            task_id: task.as_str(),
            pr: url,
            sha: head,
            callers,
            linted: linted.as_ref(),
            kept: kept.as_ref(),
        };
        let files = github.changed_files(&opened.read)?;
        let request = RequestAt {
            request: url,
            head,
            files: &files,
            has_text: !opened.body.trim().is_empty(),
            rows: (&task, &rows),
        };
        let blank = co.request_form(&request, &co.asks_of_author(&github, at, &rows)?)?;
        let is_new = old.is_none();
        let form = match old {
            Some(old) => {
                let moved = (old.head != *head)
                    .then(|| Moved::between(&github, url, (&old.head, head)));
                blank.keeping(old, moved.as_ref())?
            }
            None => blank,
        };
        form.write(&path)?;
        if is_new {
            let own = co.store.load(task.as_str())?;
            let words = co.own_words(&own, rows.iter().map(String::as_str));
            let words = ToldOnce::of(place, words);
            words.print(ctx.out)?;
            words.is_told();
        }
        let filled = form.filled();
        let (points, answers) = match &filled {
            Ok(filled) => (&filled.points, &filled.answers),
            Err(gaps) => (&gaps.points, &gaps.answers),
        };

        // What each of these refuses is named with the gaps of the form, before the first write.
        let mut lacks = Lacks::default();
        let rules = place.lint_rules()?;
        if let Some(refused) = linted.as_ref().and_then(|linted| linted.refused(&rules)) {
            lacks.add(Refusal::new(format!(
                "each of these is mended first:\n{refused}"
            )));
        }
        if let Ok(filled) = &filled {
            lacks.of(co.may_say(filled.texts()).map_err(CompanyError::from))?;
            lacks.of(co.may_review(&request, &filled.review.findings))?;
        }
        if let Some(open) = lacks.of(co.open_rows(&task, &rows))? {
            let name = url.clone().into();
            lacks.of(co.rows_answered(&task, Some(&name), open, points))?;
        }
        lacks.of(co.others_told(&task, url))?;
        let link = LinkArgs::here(place, &folder).and_then(|from| {
            LinkArgs::gathered(&co, &github, &task, (opened.read.clone(), from))
        });
        if let Some(link) = lacks.of(link.map_err(CompanyError::from))? {
            lacks.of(co.unlinkable(task.as_str(), &link).map_or(Ok(()), Err))?;
        }
        if let Some(answers) = answers {
            lacks.of(co.may_answer(&github, at, &rows, &answers.given))?;
        }
        drop(co);
        let filled = match (filled, lacks.none()) {
            (Ok(filled), Ok(())) => filled,
            (filled, lacks) => {
                let gaps = filled.err().map(|gaps| gaps.to_string());
                let lacks = lacks.err().map(|lacks| lacks.to_string());
                let all: Vec<String> = gaps.into_iter().chain(lacks).collect();
                let all = all.join("\n");
                if is_new {
                    ctx.out.print(format_args!(
                        "{} is the form of {url}. Fill it in, then `co pr hand {url} --last` hands it in and ends your turn:\n{all}\n{ToAdd}\n",
                        path.display()
                    ))?;
                    ctx.company.leaves_more();
                    return Ok(ExitCode::SUCCESS);
                }
                return Err(Refusal::new(format!(
                    "nothing is handed in: fill in what {} lacks at {head}, and mend what else is named here, then `co pr \
                     hand {url} --last` again.\n{all}",
                    path.display()
                )));
            }
        };

        let mut hands_in = HandsIn {
            ctx,
            checked,
            path,
            form,
            filled,
            opened,
            linted,
            kept,
            folder,
        };
        Step::go(&mut hands_in)?;
        hands_in.ctx.out.print(format_args!(
            "{url} is handed in at {} and marked ready for review. After a push, `co pr hand {url} --last` brings it to the new head. \
             `co` tells you of a failed check, a conflict and each review there: ask for none of it.\n",
            hands_in.opened.read.head_sha
        ))?;
        let HandsIn { ctx, opened, .. } = &mut hands_in;
        ctx.tells_brief(url, &opened.read.head_sha);
        Ok(ExitCode::SUCCESS)
    }
}

impl HandsIn<'_, '_> {
    /// Takes the text out of the form once GitHub has it: `co pr says` and `co pr join` write into it there, and the next call
    /// leaves that as it is.
    fn text_is_written(&mut self) -> Result<(), Refusal> {
        self.form.text_is_written();
        Ok(self.form.write(&self.path)?)
    }

    /// Keeps with the form that its review is handed in, so that the next call sees what its author changes in it.
    fn review_is_handed_in(&mut self) -> Result<(), Refusal> {
        self.form.review_is_handed_in()?;
        Ok(self.form.write(&self.path)?)
    }

    /// Keeps with the form that how to see its rows live is said, so that the next call sees what its author changes in it.
    fn looks_are_said(&mut self) -> Result<(), Refusal> {
        self.form.looks_are_said();
        Ok(self.form.write(&self.path)?)
    }

    /// The rows of which `task` does not tell how to see them live as the form does.
    fn unsaid(&self, task: &Task) -> Vec<(String, LookWords)> {
        let looks = self.filled.looks.iter();
        let unsaid = looks.filter(|(row, words)| {
            !task.look_of(row).is_some_and(|look| {
                look.how == words.how.as_ref() && look.shows == words.shows.as_ref()
            })
        });
        unsaid.cloned().collect()
    }

    /// Whether the author's approve stands at the head and answers each finding that asks for an answer.
    fn reviewed(&self, task: &Task) -> bool {
        let RequestForm { request, head, .. } = &self.form;
        let Ok(own) = task.turns(&mut NoCarry).own(request, Some(head));
        let faults = task.faults_to_answer(request);
        own.is_some_and(|own| own.decision == Decision::Approve)
            && faults
                .iter()
                .all(|one| task.last_answer_to(request, one).is_some())
    }

    /// Whether the author's last merge line names the head and says what the form does.
    fn line_stands(&self, task: &Task, own: &str) -> Result<bool, Refusal> {
        let RequestForm { request, head, .. } = &self.form;
        let daemon = self.ctx.company.daemon()?;
        let author = task.member_id(own);
        let merge = &self.filled.merge;
        let lines = ask::<LastMergeLinesRoute>(daemon, request, ANSWER)?;
        let last = lines.iter().rfind(|line| line.by == author);
        let Some(line) = last.filter(|line| {
            line.sha == head.as_str() && line.by_itself == merge.by_itself
        }) else {
            return Ok(false);
        };
        let sent = ask::<ShowRoute>(daemon, &line.id, ANSWER)?;
        Ok(sent.message.text.trim_end().ends_with(merge.text.trim()))
    }

    /// Whether the task links the request for each of its rows, and its author has nothing more to answer.
    fn linked(&self) -> Result<bool, Refusal> {
        let RequestForm { request, task, .. } = &self.form;
        let place = &self.ctx.company;
        let co = place.judging(place.store(&self.checked)?)?;
        let held = co.store.load(task.as_str())?;
        let mine = held.prs.get(request).map(String::as_str)
            == Some(held.member_id(&co.session.id));
        let rows = held.rows_of(request, Of::Any);
        if !mine || !self.filled.rows.iter().all(|row| rows.contains(row)) {
            return Ok(false);
        }
        let followed = InClone::now(place);
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |clone| clone);
        let github = place.github()?.with_reserve();
        let read = &self.opened.read;
        let checks = CodeChecks {
            linted: self.linted.as_ref(),
            kept: self.kept.as_ref(),
        };
        let waits = co.stays_draft(&github, read, callers, checks)?;
        Ok(waits.is_none())
    }

    fn gh(&self, args: &[&str], input: &str) -> Result<(), Refusal> {
        let here = Tools {
            folder: &self.folder,
            env: self.ctx.company.env(),
        };
        here.gh(args, input)
    }

    /// Links the request with its answers, then says how to see each row live.
    fn link(&mut self) -> Result<(), Refusal> {
        let RequestForm { request, task, .. } = &self.form;
        let answers = self.filled.answers.as_ref();
        let mut link = LinkArgs::of(task.clone(), request.clone());
        link.row.clone_from(&self.filled.rows);
        link.points.clone_from(&self.filled.points);
        link.answers = answers.map(|answers| BodyFile::Text(answers.text.clone()));
        let unsaid =
            self.unsaid(&self.ctx.company.store(&self.checked)?.load(task.as_str())?);
        // Each of these ends with success, or is refused.
        if !self.linked()? {
            self.ctx.run(link).map(drop)?;
        }
        for (row, words) in unsaid {
            let mut look = LinkArgs::of(task.clone(), request.clone());
            look.row = vec![row];
            look.look = Some(words.how);
            look.shows = Some(words.shows);
            self.ctx.run(look).map(drop)?;
        }
        match self.linked()? {
            true => Ok(()),
            false => Err(Refusal::new(
                "it stands, and its rows ask more of you, which the next call writes into the form",
            )),
        }
    }

    /// Records the review of the form.
    fn review(&mut self) -> Result<(), Refusal> {
        let review = &self.filled.review;
        let given = Given {
            id: self.form.task.clone(),
            subject: Subject::PullRequest(self.form.request.clone()),
            typed: Some(review.findings.clone()),
            has_thread: false,
            rounds: Vec::new(),
            answers: Vec::new(),
            said: Said {
                sha: Some(self.form.head.clone()),
                checks: Keys(review.checks.clone()),
                critical: review.critical.clone(),
                clone: self.form.clone.clone(),
                ..Said::default()
            },
        };
        Judged::Given(Box::new(given))
            .on_github(self.ctx, &self.checked)
            .map(drop)
    }

    /// Sends the merge line to who merges it.
    fn line(&mut self) -> Result<(), Refusal> {
        let RequestForm {
            request,
            task,
            head,
            ..
        } = &self.form;
        let to = {
            let place = &self.ctx.company;
            let store = place.store(&self.checked)?;
            let co = place.acting(store)?;
            let held = store.load(task.as_str())?;
            let roster = Roster::of(&**store)?;
            let author = held.member_id(&co.session.id);
            held.lead_beside(author, &co.gone()?)
                .map_or(MANAGER, |lead| held.name_of(lead, &roster))
                .to_owned()
        };
        let merge = &self.filled.merge;
        let send = Send {
            to,
            body_file: BodyFile::Text(merge.text.clone()),
            notice: false,
            re: None,
            ask: false,
            verdict: Vec::new(),
            link: Vec::new(),
            take: Vec::new(),
            end: Vec::new(),
            row: None,
            file: Vec::new(),
            merge: Some(request.clone()),
            sha: Some(head.to_string()),
            by_itself: merge.by_itself.is_some(),
            after: merge
                .by_itself
                .as_ref()
                .map(|word| word.after.clone())
                .unwrap_or_default(),
        };
        let send = Box::new(Msg::Send(send));
        self.ctx.run(MsgArgs::Msg(send)).map(drop)
    }
}

impl Writes for HandsIn<'_, '_> {
    fn stands(&mut self, step: Step) -> Result<bool, Refusal> {
        let RequestForm { request, task, .. } = &self.form;
        let place = &self.ctx.company;
        let store = place.store(&self.checked)?;
        match step {
            Step::Text => {
                let Some(text) = &self.filled.text else {
                    return Ok(true);
                };
                let stands = text.trim() == self.opened.body.trim();
                if stands {
                    self.text_is_written()?;
                }
                Ok(stands)
            }
            Step::Link => {
                let stands = self.unsaid(&store.load(task.as_str())?).is_empty()
                    && self.linked()?;
                if stands {
                    self.looks_are_said()?;
                }
                Ok(stands)
            }
            Step::Review => {
                let stands = self.reviewed(&store.load(task.as_str())?)
                    && !self.form.review_changed()?;
                if stands {
                    self.review_is_handed_in()?;
                }
                Ok(stands)
            }
            Step::Line => {
                let task = store.load(task.as_str())?;
                self.line_stands(&task, &place.acting(store)?.session.id)
            }
            Step::Ready => Ok(!Opened::read(&place.github()?, request)?.draft),
        }
    }

    fn write(&mut self, step: Step) -> Result<(), Refusal> {
        let link = self.form.request.to_string();
        match step {
            Step::Text => {
                let text = self.filled.text.clone().unwrap_or_default();
                self.gh(&["pr", "edit", &link, "--body-file", "-"], &text)?;
                self.text_is_written()
            }
            Step::Link => {
                self.link()?;
                self.looks_are_said()
            }
            Step::Review => {
                self.review()?;
                self.review_is_handed_in()
            }
            Step::Line => self.line(),
            Step::Ready => self.gh(&["pr", "ready", &link], ""),
        }
    }
}
