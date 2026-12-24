//! The questions of a change put to its author by `co pr link`, and to the one reviewer that judges the answers by
//! `co verdict`.

use std::collections::HashMap;
use std::fmt;

use co_core::{At, DEVELOPER, Decision, PullRequestRef, Refusal, SECURITY_AUDITOR, Sha};
use co_github::GitHub;
use co_store::called::called;
use co_store::store::{ReadStore, Store};
use co_store::task::Tasks as _;
use serde::Serialize;

use super::given::Says;
use super::{
    AnswerLog, AnswerRow, Answered, AskedHead, AskedHere, AskedPoint, Given, GivenAnswers, GivenGrounds, Grounds,
    Judged, Judgement, Question, RowBody, SetName, Standing, Waiting,
};
use crate::company::{Company, CompanyError};
use crate::outside::{CallId, ChangedFile, Mode, OutsideCalls, QuestionName};
use crate::verdict::Judgment;

/// A pull request at the head its change is asked about, on the task that links it.
#[derive(Clone, Copy, Debug)]
pub struct AskedAt<'a> {
    /// The task.
    pub task_id: &'a str,
    /// The pull request.
    pub pr: &'a PullRequestRef,
    /// Its head.
    pub sha: &'a Sha,
}

/// The files of a pull request at its head, each read from GitHub once.
struct HeadTexts<'a, G> {
    github: &'a G,
    at: AskedAt<'a>,
    read: HashMap<String, Option<String>>,
}

impl<'a, G: GitHub> HeadTexts<'a, G> {
    fn new(github: &'a G, at: AskedAt<'a>) -> HeadTexts<'a, G> {
        HeadTexts {
            github,
            at,
            read: HashMap::new(),
        }
    }

    /// The text of `file`; none where the head has no such file.
    fn text(&mut self, file: &str) -> Result<Option<&str>, CompanyError> {
        if !self.read.contains_key(file) {
            let text = self.github.file_text(&self.at.pr.repo, file, self.at.sha.as_str())?;
            self.read.insert(file.to_owned(), text);
        }
        Ok(self.read.get(file).and_then(Option::as_deref))
    }

    /// What the change asks at the head, with the answers of `log` whose shown line is gone from it.
    fn asked(&mut self, settings: &OutsideCalls, log: &AnswerLog) -> Result<AskedHere, CompanyError> {
        let mut asked = AskedHere::default();
        let Some(files) = self.github.whole_files(self.at.pr)? else {
            asked.unread.push("the files past the end of GitHub's list".to_owned());
            return Ok(asked);
        };
        let read = files
            .iter()
            .filter(|file| file.status != "removed" && file.moved().is_none() && settings.reads(&file.filename));
        for file in read {
            let path = file.filename.as_str();
            let (Some(patch), Some(text)) = (file.patch.as_deref(), self.text(path)?) else {
                asked.unread.push(path.to_owned());
                continue;
            };
            for call in settings.calls(&ChangedFile { path, patch, text }) {
                asked.points.push(AskedPoint {
                    set: SetName::calls(),
                    questions: settings.asks(&call.kind).to_vec(),
                    place: call.into(),
                });
            }
        }
        for (question, (grounds, _)) in log.answers(self.at.sha) {
            if let Grounds::Shown { at, .. } = grounds
                && asked.points.iter().any(|point| point.place.id == question.place)
                && !self.text(&at.file)?.is_some_and(|text| at.stands_in(text))
            {
                asked.lost.push(question.clone());
            }
        }
        Ok(asked)
    }

    /// The grounds `given` names, its shown line found at the head.
    fn grounds(&mut self, given: &Given, grounds: &GivenGrounds) -> Result<Grounds, CompanyError> {
        match grounds {
            GivenGrounds::Cannot(why) => Ok(Grounds::Cannot(why.to_string())),
            GivenGrounds::Shown { file, line } => {
                let at = self.text(file)?.and_then(|text| CallId::of(file, text, *line));
                let at = at.ok_or_else(|| {
                    Refusal::new(format!(
                        "{given}: shown {file}:{line} is no line with text at {}",
                        self.at.sha
                    ))
                })?;
                Ok(Grounds::Shown { at, line: *line })
            }
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether a change is asked anything.
    pub fn asks_authors(&self) -> Result<bool, CompanyError> {
        Ok(self.questions_asked()?.is_some())
    }

    /// The settings of the questions; none where no build file holds them or they are off.
    fn questions_asked(&self) -> Result<Option<OutsideCalls>, CompanyError> {
        Ok(OutsideCalls::of(self.build)?.filter(|settings| settings.mode != Mode::Off))
    }

    /// The answers' log of the pull request, and what its head asks where no line of it says so yet.
    fn asked_at<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        settings: &OutsideCalls,
    ) -> Result<(AnswerLog, Option<AskedHere>), CompanyError> {
        let AskedAt { task_id, pr, sha } = texts.at;
        let log = AnswerLog::of(self.store.as_ref(), task_id, pr)?;
        let asked = match log.at(sha) {
            Some(_) => None,
            None => Some(texts.asked(settings, &log)?),
        };
        Ok((log, asked))
    }

    /// Why the change at `at` can't merge yet: an answer its reviewer has not judged. None unless the settings hold
    /// approves back.
    pub(crate) fn unjudged(&self, github: &impl GitHub, at: AskedAt<'_>) -> Result<Option<String>, CompanyError> {
        let Some(settings) = self.questions_asked()?.filter(|settings| settings.mode == Mode::Held) else {
            return Ok(None);
        };
        let (mut log, asked) = self.asked_at(&mut HeadTexts::new(github, at), &settings)?;
        log.0.extend(asked.map(|asked| self.row(at, RowBody::Asked(asked))));
        let waits = log.at(at.sha).and_then(|head| head.waits());
        Ok(waits.map(|waits| match waits {
            Waiting::Unanswered(open) => format!(
                "{} question(s) on its calls to other services wait for the author's answers: co pr link {} {}",
                open.len(),
                at.task_id,
                at.pr
            ),
            Waiting::Unjudged(open) => format!(
                "{} answer(s) on its calls to other services wait for the reviewer's judgement",
                open.len()
            ),
        }))
    }

    fn row(&self, at: AskedAt<'_>, body: RowBody) -> AnswerRow {
        AnswerRow {
            at: At::from(self.store.as_ref().now()),
            session: self.session.id.clone(),
            url: at.pr.clone(),
            sha: at.sha.clone(),
            body,
        }
    }
}

impl Company<'_, Store> {
    /// What the change at `at` is asked, from its log or from GitHub, and then in its log.
    fn ask<G: GitHub>(&self, texts: &mut HeadTexts<'_, G>, settings: &OutsideCalls) -> Result<AskedHead, CompanyError> {
        let at = texts.at;
        if let (_, Some(asked)) = self.asked_at(texts, settings)? {
            self.store.write(|write| {
                // Another command may have asked at this head since.
                if AnswerLog::of(&*write, at.task_id, at.pr)?.at(at.sha).is_none() {
                    write.add_task_rows(at.task_id, &[self.row(at, RowBody::Asked(asked))], "asked")?;
                }
                Ok::<_, CompanyError>(())
            })?;
        }
        self.head(at, &[])
    }

    /// What the log holds asked at `at`, with `more` after its lines.
    fn head(&self, at: AskedAt<'_>, more: &[AnswerRow]) -> Result<AskedHead, CompanyError> {
        let mut log = AnswerLog::of(self.store.as_ref(), at.task_id, at.pr)?;
        log.0.extend_from_slice(more);
        log.at(at.sha)
            .ok_or_else(|| Refusal::new(format!("nothing is asked of {} at {}", at.pr, at.sha)).into())
    }

    fn log(&self, at: AskedAt<'_>, body: RowBody, kind: &str) -> Result<(), CompanyError> {
        let row = self.row(at, body);
        self.store
            .write(|write| Ok(write.add_task_rows(at.task_id, &[row], kind)?))
    }

    /// What the author of the pull request at `at` is asked, once `given` is recorded: only the author answers. Empty
    /// where no questions are on. In `told` a head that can't be asked is a line of it, unless `given` would be lost.
    pub fn ask_author(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        given: Option<&GivenAnswers>,
    ) -> Result<String, CompanyError> {
        let Some(settings) = self.questions_asked()? else {
            return match given {
                Some(_) => Err(Refusal::new("no questions are on, so no answer is recorded.").into()),
                None => Ok(String::new()),
            };
        };
        let mut texts = HeadTexts::new(github, at);
        let mut head = match self.ask(&mut texts, &settings) {
            Err(why) if settings.mode == Mode::Told && given.is_none() => return Ok(NotAsked(&why).to_string()),
            asked => asked?,
        };
        if let Some(given) = given {
            let task = self.store.load(at.task_id)?;
            if task.prs.get(at.pr).map(String::as_str) != Some(task.member_id(&self.session.id)) {
                return Err(Refusal::new(format!("only the author of {} answers for it.", at.pr)).into());
            }
            let mut answers: Vec<Answered> = Vec::new();
            for given in &given.answers {
                let Says::Answer(grounds) = &given.says else {
                    return Err(Refusal::new(format!(
                        "{given}: the reviewer judges; an author's answer is shown or cannot"
                    ))
                    .into());
                };
                let (to, _) = head.named(given).map_err(Refusal::new)?;
                if answers.iter().any(|answer| answer.to == *to) {
                    return Err(Refusal::new(format!("{given}: answered twice")).into());
                }
                let grounds = texts.grounds(given, grounds)?;
                self.clean(&grounds.to_string())?;
                answers.push(Answered {
                    to: to.clone(),
                    grounds,
                    mended: given.mended.clone(),
                });
            }
            self.log(at, RowBody::Answered { answers }, "answered")?;
            head = self.head(at, &[])?;
        }
        let asked = AskedOfAuthor {
            task_id: at.task_id,
            pr: at.pr,
            settings: &settings,
            head: &head,
        };
        Ok(asked.to_string())
    }

    /// The author's answers weighed for the verdict `asked` by the one reviewer that judges them: the security auditor
    /// where a review group is the auditor's alone, else a developer that isn't the author. The verdict records its
    /// judgements. Nothing for any other verdict, and for one that does not stand at the live head.
    pub fn weigh(&self, github: &impl GitHub, asked: &Judgment<'_>) -> Result<Weighed, CompanyError> {
        let Some(settings) = self.questions_asked()? else {
            return Ok(Weighed::default());
        };
        let (Some(pr), Some(sha)) = (asked.subject.pull_request(), asked.sha) else {
            return Ok(Weighed::default());
        };
        let Some(live) = asked.live.and_then(|live| live.at(sha)) else {
            return Ok(Weighed::default());
        };
        let given = asked.typed.map_or(&[][..], |typed| typed.answers());
        let decision = asked.typed.map(|typed| typed.decision()).or(asked.decision);
        if decision != Some(Decision::Approve) && given.is_empty() {
            return Ok(Weighed::default());
        }
        let reviewer = self.reviewer(pr, asked.on_behalf)?;
        let task = &reviewer.task;
        let auditors = |group: &Vec<String>| !group.is_empty() && group.iter().all(|role| role == SECURITY_AUDITOR);
        let judge = match live.required.iter().any(auditors) {
            true => SECURITY_AUDITOR,
            false => DEVELOPER,
        };
        let author = task.prs.get(pr).filter(|_| task.id == asked.task_id);
        if reviewer.role.as_str() != judge || author.is_none_or(|author| *author == reviewer.member) {
            return match given {
                [] => Ok(Weighed::default()),
                _ => Err(Refusal::new(format!("answers: the {} judges the author's answers", called(judge))).into()),
            };
        }
        let at = AskedAt {
            task_id: asked.task_id,
            pr,
            sha,
        };
        let mut head = match self.ask(&mut HeadTexts::new(github, at), &settings) {
            Err(why) if settings.mode == Mode::Told => {
                return Ok(Weighed {
                    said: NotAsked(&why).to_string(),
                    ..Weighed::default()
                });
            }
            asked => asked?,
        };
        let mut judgements: Vec<Judged> = Vec::new();
        let findings = asked.typed.map_or(0, |typed| typed.tags().len());
        for given in given {
            let Says::Judgement(judgement) = given.says else {
                return Err(Refusal::new(format!("{given}: the author answers; you give held or finding")).into());
            };
            let (of, standing) = head.named(given).map_err(Refusal::new)?;
            if *standing == Standing::Open {
                return Err(Refusal::new(format!("{given}: the author has not answered it")).into());
            }
            if judgements.iter().any(|judged| judged.of == *of) {
                return Err(Refusal::new(format!("{given}: judged twice")).into());
            }
            if let Judgement::Finding(number) = judgement
                && !(1..=findings).contains(&number)
            {
                return Err(Refusal::new(format!("{given}: this review has no finding {number}")).into());
            }
            judgements.push(Judged {
                of: of.clone(),
                judgement,
            });
        }
        let mut judged = Vec::new();
        if !judgements.is_empty() {
            judged.push(self.row(at, RowBody::Judged { judgements }));
            head = self.head(at, &judged)?;
        }
        let mut weighed = Weighed {
            said: head.unread().to_string(),
            judged,
            ..Weighed::default()
        };
        let Some(waits) = head.waits().filter(|_| decision == Some(Decision::Approve)) else {
            return Ok(weighed);
        };
        let author = author.map(String::as_str).unwrap_or_default();
        let name = task.names.get(author).map_or(author, String::as_str);
        let lists = Lists {
            head: &head,
            waits: &waits,
            settings: &settings,
        };
        if settings.mode == Mode::Told {
            weighed.said = format!("{}not held up: {lists}", weighed.said);
            return Ok(weighed);
        }
        let mut refused = format!("approve refused: {lists}");
        if let Waiting::Unanswered(_) = waits {
            refused.push_str(&format!("`changes` needs none of them. {name} is rung.\n"));
            weighed.rings = Some(Ring {
                member: author.to_owned(),
                text: format!(
                    "{task_id}: an approve of {pr} waits for your answers. Run `co pr link {task_id} {pr}`: it prints \
                     the questions, and takes the answers with `--answers`.",
                    task_id = asked.task_id
                ),
            });
        }
        weighed.refused = Some(Refusal::new(refused.trim_end()));
        self.log(at, RowBody::Refused(waits), "refused")?;
        Ok(weighed)
    }
}

/// What the answers come to for one verdict.
#[derive(Debug, Default)]
pub struct Weighed {
    /// What the reviewer reads beside its verdict; empty for nothing.
    pub said: String,
    /// Why the approve is not recorded.
    pub refused: Option<Refusal>,
    /// Whom the refusal waits for, and what it is told.
    pub rings: Option<Ring>,
    /// The lines that go into the record with the verdict ([`Judgment::judged`]).
    pub judged: Vec<AnswerRow>,
}

/// A message to the member an approve waits for.
#[derive(Debug)]
pub struct Ring {
    /// The member's id.
    pub member: String,
    /// What it is told.
    pub text: String,
}

/// Why a change is asked nothing where the questions refuse nothing: GitHub or the record did not answer.
struct NotAsked<'e>(&'e CompanyError);

impl fmt::Display for NotAsked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "not asked about its calls to other services, and no judgement of them is recorded: {}",
            self.0
        )
    }
}

/// The files nobody read for calls, a line each.
struct Unread<'h>(&'h [String]);

impl fmt::Display for Unread<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|file| writeln!(f, "not read for calls: {file}, GitHub gives no patch"))
    }
}

impl AskedHead {
    fn unread(&self) -> Unread<'_> {
        Unread(&self.unread)
    }
}

/// What a reviewer reads of an approve that waits.
struct Lists<'h> {
    head: &'h AskedHead,
    waits: &'h Waiting,
    settings: &'h OutsideCalls,
}

impl fmt::Display for Lists<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let waiting = |question: &Question| match self.waits {
            Waiting::Unanswered(open) | Waiting::Unjudged(open) => open.contains(question),
        };
        match self.waits {
            Waiting::Unanswered(_) => {
                writeln!(f, "calls to other services wait for their author's answers.")?;
            }
            Waiting::Unjudged(_) => writeln!(
                f,
                "judge each answer with \"answers\" in the findings file: held, or the number of a finding.\n{}\n",
                self.settings.reviewer.trim()
            )?,
        }
        if let Waiting::Unjudged(open) = self.waits {
            Texts {
                settings: self.settings,
                open,
            }
            .fmt(f)?;
        }
        let mut shape = None;
        for (number, (place, questions)) in (1..).zip(&self.head.points) {
            let mut open = questions.iter().filter(|(question, _)| waiting(question)).peekable();
            if open.peek().is_none() {
                continue;
            }
            match self.waits {
                Waiting::Unanswered(_) => {
                    let names: Vec<String> = open.map(|(question, _)| question.question.to_string()).collect();
                    writeln!(f, "{number}. {place}: {}", names.join(", "))?;
                }
                Waiting::Unjudged(_) => {
                    writeln!(f, "{number}. {place}")?;
                    for (question, standing) in open {
                        if let Standing::Answered(grounds) = standing {
                            writeln!(f, "   {} of {}: {grounds}", question.question, question.set)?;
                            shape.get_or_insert(Held {
                                set: &question.set,
                                place: number,
                                question: &question.question,
                                held: true,
                            });
                        }
                    }
                }
            }
        }
        let Some(shape) = shape else { return Ok(()) };
        let shape = serde_json::to_string(&shape).map_err(|_| fmt::Error)?;
        writeln!(
            f,
            "\nAn entry of \"answers\": {shape}, or with \"finding\":1 in place of \"held\":true; [1,2] names \
             two places."
        )
    }
}

/// The text of each question in `open`, a line each.
struct Texts<'h> {
    settings: &'h OutsideCalls,
    open: &'h [Question],
}

impl fmt::Display for Texts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, text) in &self.settings.question {
            if self.open.iter().any(|question| question.question == *name) {
                writeln!(f, "{name}: {text}")?;
            }
        }
        writeln!(f)
    }
}

/// A judgement as a reviewer writes it.
#[derive(Serialize)]
struct Held<'h> {
    set: &'h SetName,
    place: usize,
    question: &'h QuestionName,
    held: bool,
}

/// An entry of the list an author fills.
#[derive(Serialize)]
struct Blank<'h> {
    set: &'h SetName,
    place: Vec<usize>,
    question: &'h QuestionName,
    shown: &'static str,
}

/// What `co pr link` prints of a change's questions: those still open, with the text of each, and the list to fill.
struct AskedOfAuthor<'h> {
    task_id: &'h str,
    pr: &'h PullRequestRef,
    settings: &'h OutsideCalls,
    head: &'h AskedHead,
}

impl fmt::Display for AskedOfAuthor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.head.unread().fmt(f)?;
        let open = self.head.questions(|standing| *standing == Standing::Open);
        if open.is_empty() {
            return match self.head.points.is_empty() {
                true => Ok(()),
                false => writeln!(f, "each question on {} is answered.", self.pr),
            };
        }
        let example = &self.settings.example;
        writeln!(
            f,
            "{}\n\nExample, {} for {}:\n  {}\n  not: {}\n  {}\n",
            self.settings.author.trim(),
            example.question,
            example.call,
            example.good,
            example.bad,
            example.why
        )?;
        Texts {
            settings: self.settings,
            open: &open,
        }
        .fmt(f)?;
        let mut blanks: Vec<Blank<'_>> = Vec::new();
        for (number, (place, questions)) in (1..).zip(&self.head.points) {
            let mut names = Vec::new();
            for (question, _) in questions.iter().filter(|(_, standing)| *standing == Standing::Open) {
                names.push(question.question.to_string());
                match blanks
                    .iter_mut()
                    .find(|blank| *blank.set == question.set && *blank.question == question.question)
                {
                    Some(blank) => blank.place.push(number),
                    None => blanks.push(Blank {
                        set: &question.set,
                        place: vec![number],
                        question: &question.question,
                        shown: "",
                    }),
                }
            }
            if names.is_empty() {
                continue;
            }
            writeln!(f, "{number}. {place}: {}", names.join(", "))?;
        }
        let blanks: Vec<String> = blanks
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<_, _>>()
            .map_err(|_| fmt::Error)?;
        writeln!(
            f,
            "\nAnswer with `co pr link {} {} --answers -` and this list. `cannot` stands in place of `shown` where it \
             fits, an entry each where the places differ, and \"mended\":\"<commit>\" where an answer led to one:\n\
             {{\"answers\": [\n{}\n]}}",
            self.task_id,
            self.pr,
            blanks.join(",\n")
        )
    }
}
