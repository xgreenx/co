//! The questions of a reviewer's role: put to it by `co pr diff` and by `co verdict` without a decision, answered with
//! its verdict. A verdict that leaves one open is refused, and the answers it gave are kept for the next.

use std::fmt;

use co_core::{
    Decision,
    GateName,
    InScope,
    PrState,
    PullRequestRef,
    Refusal,
    RoleKey,
    Sha,
    TaskId,
    VerdictAct,
};
use co_github::{
    FileDiff,
    GitHub,
    PullRequest,
};
use co_store::{
    called::called,
    store::Store,
    task::Task,
};
use indexmap::IndexMap;

use super::{
    AskedAt,
    HeadTexts,
    ToRead,
    Unindexed,
    by_bond::ToCompare,
    by_trace::Traces,
    judge_of,
    pick::{
        Past,
        Picked,
    },
};
use crate::{
    answers::{
        AddAnswers,
        AnswerLog,
        AnswerRow,
        Callers,
        NoCallers,
        Own,
        OwnAnswered,
        RowBody,
        bonded::Sides,
    },
    company::{
        Company,
        CompanyError,
    },
    form::{
        Asks,
        OwnPut,
        ToAnswer,
    },
    outside::{
        ChangedFile,
        QuestionName,
    },
    scope::{
        HeadFiles,
        Touched,
    },
    sets::Questions,
    verdict::Judgment,
};

/// How the answers are written.
const HOW: &str = r#"Answer in the findings file of your verdict, with the number of the finding an answer led to:
"own": [{"question": "<name>", "shown": "<file>:<line>", "finding": 1}, {"question": "<name>", "cannot": "<why>"}]"#;

/// What a verdict's answers to the questions of its reviewer's role come to.
#[derive(Debug, Default)]
pub(crate) struct Owned {
    /// What the reviewer reads beside its verdict; empty for nothing.
    pub(crate) said: String,
    /// The lines that go into the record with the verdict.
    pub(crate) rows: Vec<AnswerRow>,
    /// Why the verdict is not recorded: a question that stays open.
    pub(crate) refused: Option<Refusal>,
}

/// The questions or the traces of one verdict: what it answers and what it leaves open.
#[derive(Debug, Default)]
pub(crate) struct Part {
    /// What the reviewer reads beside its verdict; empty for nothing.
    pub(crate) said: String,
    /// The answers' lines.
    pub(crate) rows: Vec<AnswerRow>,
    /// What stays open; none for nothing.
    pub(crate) open: Option<Open>,
}

impl Part {
    /// Keeps `answer`, about what was put as `number`, in `answers`; one that does not stand is told.
    pub(crate) fn takes<A>(
        &mut self,
        answers: &mut IndexMap<usize, A>,
        number: usize,
        answer: Result<A, CompanyError>,
    ) {
        match answer {
            Ok(answer) => drop(answers.insert(number, answer)),
            Err(why) => self
                .said
                .push_str(&format!("your answer is not recorded: {why}\n")),
        }
    }
}

/// What an answer of a verdict names: one of those put to its reviewer by number, and the finding it led to.
#[derive(Debug)]
pub(crate) struct Numbered {
    /// What was put.
    pub(crate) what: &'static str,
    /// Its number, from 1.
    pub(crate) number: usize,
    pub(crate) finding: Option<usize>,
}

/// What `co` asks of a reviewer before its verdict, in words and by what answers it.
#[derive(Debug, Default)]
pub struct ToReview {
    /// What the reviewer reads.
    pub said: String,
    /// What it has yet to answer.
    pub to_answer: ToAnswer,
    /// Why a trace of the change may be missing there; empty where none is.
    pub lacks: String,
}

impl Numbered {
    /// Refused where the entry holds the words `asks` and what was put by its number has others: `now`.
    pub(crate) fn still(
        &self,
        asks: Option<&str>,
        now: &str,
    ) -> Result<(), CompanyError> {
        match asks {
            Some(asks) if asks != now => Err(Refusal::new(format!(
                "{self} is another one than the entry says, and the answer is not taken for it. It is now: {now}"
            ))
            .into()),
            _ => Ok(()),
        }
    }

    /// The one of `put` it names; refused where there is none, or where the verdict `asked` has no such finding.
    pub(crate) fn among<'p, P>(
        &self,
        put: &'p [P],
        asked: &Judgment<'_>,
    ) -> Result<&'p P, CompanyError> {
        let one = self.number.checked_sub(1).and_then(|at| put.get(at));
        let one = one.ok_or_else(|| {
            Refusal::new(format!("{self}: none of that number was put to you"))
        })?;
        let findings = asked.typed.map_or(0, |typed| typed.tags().len());
        match self.finding {
            Some(finding) if !(1..=findings).contains(&finding) => Err(Refusal::new(
                format!("{self}: this review has no finding {finding}"),
            )
            .into()),
            _ => Ok(one),
        }
    }
}

impl fmt::Display for Numbered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.what, self.number)
    }
}

/// What a verdict left without an answer.
#[derive(Debug)]
pub(crate) struct Open {
    /// Its number and name.
    pub(crate) what: String,
    /// Each of it, and how it is answered.
    pub(crate) list: String,
}

/// A reviewer of a change that is not its author.
pub(crate) struct Asker {
    task: Task,
    pub(crate) role: RoleKey,
    /// The act that its verdict names.
    pub(crate) act: Option<VerdictAct>,
    /// The scopes the change is in.
    scopes: Vec<InScope>,
}

impl Company<'_, Store> {
    /// `to_answer`, what this session is asked about `pr` at the head `now`, with the number that each trace and each other
    /// side had at the head `earlier`, where it is the same there. `on_behalf` is as [`Company::reviewer`] takes it.
    pub fn numbered_before(
        &self,
        mut to_answer: ToAnswer,
        (task_id, pr): (&TaskId, &PullRequestRef),
        (earlier, now): (&Sha, &Sha),
        on_behalf: Option<&str>,
    ) -> Result<ToAnswer, CompanyError> {
        let log = AnswerLog::of(self.store, task_id.as_str(), pr)?;
        let who = self.answerer(self.reviewer(pr, on_behalf)?.act);
        if let (Some(then), Some(now)) = (log.traced(who, earlier), log.traced(who, now))
        {
            for put in &mut to_answer.traces {
                put.before = now.before(put.number, then);
            }
        }
        if let (Some(then), Some(now)) =
            (log.sides_put(who, earlier), log.sides_put(who, now))
        {
            for put in &mut to_answer.bonds {
                let side = put.number.checked_sub(1).and_then(|at| now.get(at));
                let before = then.iter().position(|point| Some(point) == side);
                put.before = before.map(|at| at + 1);
            }
        }
        Ok(to_answer)
    }

    /// The questions of its role put to this session before its verdict on the pull request at `at`, and recorded as
    /// asked, after the calls it reads in place of an author outside the staff; none where the settings hold neither. The
    /// author reads what `co pr link` asks it.
    pub fn ask_reviewer(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        on_behalf: Option<&str>,
    ) -> Result<Option<ToReview>, CompanyError> {
        let (questions, unread) = Questions::of_approve(self.build, Some(&at.pr.repo))?;
        if let Some(why) = unread {
            return Err(why.into());
        }
        let Some(questions) = questions else {
            return Ok(None);
        };
        if !questions.asks_reviewers()
            && !(questions.calls.is_some() && self.by_outsider(at)?)
        {
            return Ok(None);
        }
        let mut texts = HeadTexts::new(github, at);
        let Some(asker) = self.asker(&mut texts, &questions, on_behalf)? else {
            let asked = self.ask_author(github, at, None, false)?.text;
            let said = match asked.is_empty() {
                true => format!("You wrote {}, and nothing is asked of you.\n", at.pr),
                false => asked,
            };
            return Ok(Some(ToReview {
                said,
                ..ToReview::default()
            }));
        };
        let calls = self.calls_to_read(&mut texts, &questions, &asker)?;
        let mut asked = self.put(at, &questions, &asker)?;
        let role = &asker.role;
        let fitting = !asked.is_empty();
        self.keep_open(at, (&mut asked, asker.act))?;
        let put = self.traces_open(&mut texts, &questions, &asker);
        let untold = put.as_ref().map(Traces::untold).unwrap_or_default();
        let lacks = match &put {
            Some(put) => put.lacks(),
            None => texts
                .unindexed
                .as_ref()
                .map(Unindexed::to_reviewer)
                .unwrap_or_default(),
        };
        let sides = self.sides_open(&texts, &questions, &asker);
        let own = asked.iter().map(|picked| OwnPut {
            question: picked.question.name.clone(),
            asks: Asks::words(picked.question.text, ""),
            approve: picked.question.approve,
            each_review: picked.question.each_review,
        });
        let to_answer = ToAnswer {
            own: own.collect(),
            traces: put.as_ref().map(Traces::puts).unwrap_or_default(),
            bonds: sides.as_ref().map(ToCompare::puts).unwrap_or_default(),
        };
        let sides = sides.map(|sides| sides.to_string()).unwrap_or_default();
        let asks = |said: String| {
            Ok(Some(ToReview {
                said,
                to_answer,
                lacks,
            }))
        };
        if let Some(traces) = put.filter(|put| !put.is_empty()) {
            return asks(format!(
                "{calls}{}{sides}{traces}\nNo verdict is recorded yet.\n",
                questions.listed(&asked)
            ));
        }
        if !sides.is_empty() {
            return asks(format!(
                "{calls}{}{sides}{untold}No verdict is recorded yet.\n",
                questions.listed(&asked)
            ));
        }
        if fitting && asked.is_empty() {
            return asks(format!(
                "{calls}{untold}you answered each question of the {} about {} at {}; no verdict is recorded.\n",
                called(role.as_str()),
                at.pr,
                at.sha
            ));
        }
        if asked.is_empty() {
            return asks(format!(
                "{calls}{untold}no question of the {} fits {} at {}; no verdict is recorded.\n",
                called(role.as_str()),
                at.pr,
                at.sha
            ));
        }
        asks(format!(
            "{calls}{}{untold}No verdict is recorded yet.\n",
            questions.listed(&asked)
        ))
    }

    /// The questions of its role that this session has yet to answer about `pr` at its head, for who reads the change,
    /// recorded as asked, and the traces of the change that `callers` tells: its verdict then answers them at the first
    /// try. Before them, who uses the names of the change outside the code, and the calls it reads in place of an author
    /// outside the staff. None where nothing is left of these, for its author, for who has no role in its task, and once
    /// the request is merged or closed and its review does not go on.
    pub fn ask_reader(
        &self,
        github: &impl GitHub,
        pr: &PullRequest,
        callers: &dyn Callers,
        on_behalf: Option<&str>,
    ) -> Result<Option<String>, CompanyError> {
        let (questions, _) = Questions::of_approve(self.build, Some(&pr.reference.repo))?;
        let Some(questions) = questions else {
            return Ok(None);
        };
        let task = match self.reviewer(&pr.reference, on_behalf) {
            Ok(reviewer) => reviewer.task,
            Err(CompanyError::Refused(_)) => return Ok(None),
            Err(other) => return Err(other),
        };
        if pr.state != PrState::Open && task.goes_on(&pr.reference).is_none() {
            return Ok(None);
        }
        let reads_calls =
            questions.calls.is_some() && task.outside.contains_key(&pr.reference);
        if !questions.asks_reviewers() && questions.uses().is_none() && !reads_calls {
            return Ok(None);
        }
        let at = AskedAt {
            task_id: &task.id,
            pr: &pr.reference,
            sha: &pr.head_sha,
            callers,
            linted: None,
            kept: None,
        };
        let mut texts = HeadTexts::new(github, at);
        let Some(asker) = self.asker(&mut texts, &questions, on_behalf)? else {
            return Ok(None);
        };
        let mut asked = self.put(at, &questions, &asker)?;
        self.keep_open(at, (&mut asked, asker.act))?;
        let traces =
            self.traces_open(&mut texts, &questions, &asker).map(|put| {
                match put.is_empty() {
                    true => put.untold(),
                    false => put.to_string(),
                }
            });
        let sides = self.sides_open(&texts, &questions, &asker);
        let sides = sides.map(|sides| sides.to_string()).unwrap_or_default();
        let uses = texts.uses(&questions).map(|uses| uses.to_string());
        let calls = self.calls_to_read(&mut texts, &questions, &asker)?;
        let design = self.asks_code((&asker.task, at.pr), asker.role.as_str())?;
        let put = design
            + &uses.unwrap_or_default()
            + &calls
            + &questions.listed(&asked)
            + &sides
            + &traces.unwrap_or_default();
        Ok((!put.is_empty()).then_some(put))
    }

    /// The calls of a change from outside the staff, for the one reviewer that judges the answers of a member; empty for
    /// anybody else and for a member's change. Of a change whose files GitHub does not list whole, each reviewer reads
    /// that.
    fn calls_to_read<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        asker: &Asker,
    ) -> Result<String, CompanyError> {
        let AskedAt { pr, .. } = texts.at;
        if questions.calls.is_none() || !asker.task.outside.contains_key(pr) {
            return Ok(String::new());
        }
        // Which reviews a change needs is not known from a list that GitHub cuts: each reviewer hears of that.
        if let Some(files) = texts.files(|path| questions.reads(path))? {
            let files: Vec<String> = files
                .iter()
                .flat_map(FileDiff::paths)
                .map(str::to_owned)
                .collect();
            let required = self.config.required(&pr.repo, &files, GateName::Merge, &[]);
            let tagged = asker.task.tagged_groups(pr);
            if asker.role.as_str() != judge_of(&required, &tagged, &self.config.roles) {
                return Ok(String::new());
            }
        }
        let head = self.head(texts.at, questions, (&[], &[]))?;
        Ok(ToRead {
            head: &head,
            questions,
        }
        .to_string())
    }

    /// The traces put to this session; none where it is asked about none. A change that can't be followed is reviewed all
    /// the same.
    fn traces_open<'q, G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &'q Questions,
        asker: &Asker,
    ) -> Option<Traces<'q>> {
        match self.put_traces(texts, questions, asker) {
            Ok(put) => put,
            Err(why) => {
                tracing::warn!(%why, "co-review: the traces of a change were not put, and its verdict waits for none");
                None
            }
        }
    }

    /// Leaves of `asked` what no answer of this session by `act` stands for at `at`.
    fn keep_open(
        &self,
        at: AskedAt<'_>,
        (asked, act): (&mut Vec<Picked<'_>>, Option<VerdictAct>),
    ) -> Result<(), CompanyError> {
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let answered = log.own(self.answerer(act), at.sha, asked);
        asked.retain(|asked| !answered.contains_key(asked.question.name));
        Ok(())
    }

    /// The answers of the verdict `asked` to the questions of its reviewer's role and about the other sides and the traces
    /// put to it: what the reviewer reads of them, the lines that go into the record with the verdict, and why it is
    /// refused while one stays open. Where they can't be put, the verdict goes through with that said and logged.
    pub(crate) fn weigh_reviewer(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        questions: &Questions,
    ) -> Owned {
        let given = asked.typed.is_some_and(|typed| {
            !typed.own().is_empty()
                || !typed.traces().is_empty()
                || !typed.bonds().is_empty()
        });
        if !given && !questions.asks_reviewers() {
            return Owned::default();
        }
        self.weighed_reviewer(github, asked, questions).unwrap_or_else(|why| {
            tracing::warn!(%why, "co-review: a reviewer's questions were not put, and its verdict waits for none");
            Owned {
                said: format!("no question of your role is asked, and no answer to one is recorded: {why}\n"),
                ..Owned::default()
            }
        })
    }

    fn weighed_reviewer(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        questions: &Questions,
    ) -> Result<Owned, CompanyError> {
        let (Some(pr), Some(sha)) = (asked.subject.pull_request(), asked.sha) else {
            return Ok(Owned::default());
        };
        if asked.live.and_then(|live| live.at(sha)).is_none() {
            return Ok(Owned::default());
        }
        let at = AskedAt {
            task_id: asked.task_id,
            pr,
            sha,
            callers: &NoCallers,
            linted: None,
            kept: None,
        };
        let mut texts = HeadTexts::new(github, at);
        let Some(asker) = self.asker(&mut texts, questions, asked.on_behalf)? else {
            return Ok(Owned::default());
        };
        let parts = [
            self.weighed_own(&mut texts, asked, questions, &asker)?,
            self.weighed_sides(&mut texts, asked, questions, &asker)?,
            self.weighed_traces(&mut texts, asked, questions, &asker)?,
        ];
        let (mut said, mut rows, mut open) = (String::new(), Vec::new(), Vec::new());
        for part in parts {
            said.push_str(&part.said);
            rows.extend(part.rows);
            open.extend(part.open);
        }
        // Without a decision nothing is recorded, and the verdict says to name one.
        if open.is_empty() || asked.given_decision().is_none() {
            return Ok(Owned {
                said,
                rows,
                refused: None,
            });
        }
        // The answers it gave stand for the verdict given anew, which then needs only the open ones.
        if !rows.is_empty() {
            self.store
                .write(|write| write.add_answers(at.task_id, &rows, "review-answered"))?;
        }
        let (what, lists): (Vec<String>, Vec<String>) =
            open.into_iter().map(|open| (open.what, open.list)).unzip();
        let refused = format!(
            "{said}no verdict is recorded: {} have no answer. \"cannot\" with its reason is an answer.\n{}Then give the same \
             verdict again with that findings file: `co verdict {} {pr} --sha {sha} --findings <file>`.",
            what.join(" and "),
            lists.concat(),
            at.task_id
        );
        Ok(Owned {
            refused: Some(Refusal::new(refused)),
            ..Owned::default()
        })
    }

    fn weighed_own<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        asked: &Judgment<'_>,
        questions: &Questions,
        asker: &Asker,
    ) -> Result<Part, CompanyError> {
        let at = texts.at;
        let own = asked.typed.map_or(&[][..], |typed| typed.own());
        let asked_here = self.put(at, questions, asker)?;
        let mut rows: Vec<AnswerRow> = Vec::new();
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let before = log.own(self.answerer(asker.act), at.sha, &asked_here);
        let findings = asked.typed.map_or(0, |typed| typed.tags().len());
        let mut said = String::new();
        let mut answers: IndexMap<&QuestionName, OwnAnswered> = IndexMap::new();
        for given in own {
            match self.answered(texts, given, &asked_here, findings) {
                Ok(answer) => drop(answers.insert(&given.question, answer)),
                Err(why) => {
                    said.push_str(&format!("your answer is not recorded: {why}\n"))
                }
            }
        }
        let is_approve = asked.given_decision() == Some(Decision::Approve);
        let open: Vec<Picked<'_>> = asked_here
            .into_iter()
            .filter(|Picked { question, .. }| {
                (is_approve || !question.approve)
                    && !answers.contains_key(question.name)
                    && !before.contains_key(question.name)
            })
            .collect();
        // A verdict given anew with the same file repeats its answers.
        let answers: Vec<OwnAnswered> = answers
            .into_values()
            .filter(|answer| before.get(&answer.question) != Some(&answer))
            .collect();
        if !answers.is_empty() {
            let answered = RowBody::ReviewAnswered {
                role: asker.role.clone(),
                answers,
            };
            rows.push(self.answer_row(at, asker, answered));
        }
        Ok(Part {
            said,
            rows,
            open: (!open.is_empty()).then(|| Open {
                what: format!("{} question(s) of your role", open.len()),
                list: format!("{}{HOW}\n", Listed(&open)),
            }),
        })
    }

    /// The reviewer this session is of the change at `texts`; none for its author.
    fn asker<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        on_behalf: Option<&str>,
    ) -> Result<Option<Asker>, CompanyError> {
        let AskedAt {
            task_id, pr, sha, ..
        } = texts.at;
        let reviewer = self.reviewer(pr, on_behalf)?;
        if reviewer.task.id != task_id {
            return Err(Refusal::new(format!(
                "{pr} is of {}, not of {task_id}.",
                reviewer.task.id
            ))
            .into());
        }
        if reviewer.is_author(pr) {
            return Ok(None);
        }
        self.ask(texts, questions, Sides::Unread)?;
        let log = AnswerLog::of(self.store, task_id, pr)?;
        let scopes = match log.here(sha).and_then(|here| here.scopes.clone()) {
            Some(scopes) => scopes,
            None => texts
                .asked(questions, &log, None)?
                .scopes
                .unwrap_or_default(),
        };
        Ok(Some(Asker {
            task: reviewer.task,
            role: reviewer.role,
            act: reviewer.act,
            scopes,
        }))
    }

    /// What this session is asked at `at` as `asker`, recorded where no line holds it yet. It is picked in the write that
    /// records it, so two reviewers at one moment are not asked the same.
    fn put<'q>(
        &self,
        at: AskedAt<'_>,
        questions: &'q Questions,
        asker: &'q Asker,
    ) -> Result<Vec<Picked<'q>>, CompanyError> {
        let Some(of_role) = questions.of_role(&asker.role, &asker.scopes) else {
            return Ok(Vec::new());
        };
        self.store.write(|write| {
            // A task keeps its answers for good, and the write waits for this read.
            let task = &asker.task;
            let counted = task.linked_prs().filter(|pr| Past::counts(task, at.pr, pr));
            let mut rows = AnswerLog::on(&*write, at.task_id, counted.chain([at.pr]))?;
            // They come pull request by pull request, and a line's place counts as its age.
            rows.sort_by_key(|row| row.at);
            let past = Past {
                rows: &rows,
                task: &asker.task,
                role: &asker.role,
                at,
                session: &self.session.id,
            };
            let pick = past.pick(of_role.clone());
            if pick.new {
                let names = pick
                    .questions
                    .iter()
                    .map(|picked| picked.question.name.clone());
                let asked = RowBody::ReviewAsked {
                    role: asker.role.clone(),
                    questions: names.collect(),
                };
                write.add_answers(at.task_id, &[self.row(at, asked)], "review-asked")?;
            }
            Ok(pick.questions)
        })
    }

    /// The answer `given` to one of the questions `asked`, for a review of `findings` findings.
    fn answered<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        given: &Own,
        asked: &[Picked<'_>],
        findings: usize,
    ) -> Result<OwnAnswered, CompanyError> {
        let question = &given.question;
        if !asked.iter().any(|asked| asked.question.name == question) {
            return Err(Refusal::new(format!(
                "{question} is no question of your role here"
            ))
            .into());
        }
        if let Some(number) = given
            .finding
            .filter(|number| !(1..=findings).contains(number))
        {
            return Err(Refusal::new(format!(
                "{question}: this review has no finding {number}"
            ))
            .into());
        }
        let grounds = texts.grounds(question, &given.grounds)?;
        self.clean(&grounds.to_string())?;
        Ok(OwnAnswered {
            question: question.clone(),
            grounds,
            finding: given.finding,
        })
    }
}

impl Questions {
    /// What a reviewer in `role` is asked about a change of `files` that nobody in the role looked at before; empty where
    /// the settings ask the role nothing. `beside` holds the texts that [`Questions::telling`] names.
    pub fn first_look(
        &self,
        role: &RoleKey,
        files: &[ChangedFile<'_>],
        beside: &HeadFiles,
    ) -> String {
        let scopes = Touched::scopes(&self.touched(files, beside));
        let of_role = self.of_role(role, &scopes);
        of_role.map_or(String::new(), |of_role| self.listed(&of_role.first_look()))
    }

    /// What a reviewer reads of the questions `asked`; empty for none.
    fn listed(&self, asked: &[Picked<'_>]) -> String {
        match asked {
            [] => String::new(),
            _ => format!("{}\n{}{HOW}\n", self.reviewer(), Listed(asked)),
        }
    }
}

/// Questions of a role, a line each, with what puts the change in their scopes and the finding they led to.
struct Listed<'q>(&'q [Picked<'q>]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Picked { question, led } in self.0 {
            let scopes = question.scopes.iter().map(ToString::to_string);
            let unfit = (!question.fits)
                .then(|| "it does not fit the change: one word answers it".to_owned());
            let at_approve = question
                .approve
                .then(|| "only an approve waits for its answer".to_owned());
            let why: Vec<String> = scopes
                .chain(led.iter().map(ToString::to_string))
                .chain(unfit)
                .chain(at_approve)
                .collect();
            write!(f, "- {}", question.name)?;
            if !why.is_empty() {
                write!(f, " ({})", why.join("; "))?;
            }
            writeln!(f, ": {}", question.text.trim())?;
        }
        Ok(())
    }
}
