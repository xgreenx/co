//! The questions of a change put to its author by `co pr link`, and to the one reviewer that judges the answers by
//! `co verdict`, with the questions of each reviewer's role.

use std::{
    borrow::Cow,
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    rc::Rc,
    slice,
};

use co_callers::{
    Answer,
    Reaches,
    Why,
};
use co_core::{
    At,
    CompanyRoles,
    DEVELOPER,
    Decision,
    GateName,
    Group,
    PullRequestRef,
    Refusal,
    Repo,
    RoleKey,
    SECURITY_AUDITOR,
    Sha,
    Subject,
    VerdictAct,
};
use co_github::{
    Answers,
    FileDiff,
    GitHub,
};
use co_lints::{
    Kept,
    KeptRules,
    Lint,
    Linted,
    RepoChecks,
};
use co_store::{
    Comes,
    Does,
    Mover,
    called::called,
    store::{
        ReadStore,
        Store,
    },
    task::{
        Task,
        Tasks,
    },
};
use indexmap::IndexSet;
use serde::Serialize;

use super::{
    AddAnswers,
    AnswerLog,
    AnswerRow,
    Answered,
    Answerer,
    Answering,
    AskedHead,
    AskedHere,
    AskedPoint,
    Callers,
    ChangedPoint,
    Followed,
    Given,
    GivenAnswers,
    GivenGrounds,
    Grounds,
    Judged,
    Judgement,
    NoCallers,
    PointJudge as _,
    Question,
    RowBody,
    SetName,
    Standing,
    StillAsks,
    ToldUses,
    Waiting,
    bonded::Sides,
    changed::{
        PointsWait,
        Put,
    },
    given::Says,
    pointed::TaskPlan,
    traces::Reached,
};
use crate::{
    company::{
        Company,
        CompanyError,
    },
    findings::Line,
    form::{
        Asks,
        ToJudge,
    },
    keptanswers::{
        AddKept as _,
        KeptBody,
        KeptLog,
        KeptRow,
    },
    lacks::Lacks,
    layout::Patch,
    live::AtHead,
    outside::{
        CallId,
        ChangedFile,
        QuestionName,
    },
    scope::Touched,
    sets::{
        Questions,
        QuestionsError,
    },
    verdict::{
        Judgment,
        Reviewer,
    },
};

mod authoring;
mod by_bond;
mod by_content;
mod by_trace;
mod early;
mod pick;
mod reviewing;

pub(crate) use authoring::AuthorPut;
pub use authoring::ToAuthor;
pub use by_content::ByContent;
pub use early::{
    AskedTask,
    CodeChecks,
};
pub(crate) use pick::Picked;
use reviewing::Asker;
pub use reviewing::ToReview;

/// A pull request at the head its change is asked about, on the task that links it.
#[derive(Clone, Copy, Debug)]
pub struct AskedAt<'a> {
    /// The task.
    pub task_id: &'a str,
    /// The pull request.
    pub pr: &'a PullRequestRef,
    /// Its head.
    pub sha: &'a Sha,
    /// Tells what its change reaches.
    pub callers: &'a dyn Callers,
    /// What the lints say of the change; none where nobody asked them.
    pub linted: Option<&'a Linted>,
    /// What the checks say that its repository keeps; none where nobody asked them.
    pub kept: Option<&'a Kept>,
}

/// What the programs say of a change that its reviewer judges; none of those that nobody asked.
#[derive(Clone, Debug, Default)]
pub struct Looked {
    /// The lints.
    pub linted: Option<Linted>,
    /// The checks that its repository keeps.
    pub kept: Option<Kept>,
}

/// What an author is told once its answers are recorded.
#[derive(Debug, Default)]
pub struct ToldAuthor {
    /// What it reads: the questions that are open.
    pub text: String,
    /// The points of the owner that these answers say were changed, each with the new question that asks him.
    pub changed: Vec<ChangedPoint>,
    /// The questions to him that no answer stands behind any more.
    pub left: BTreeSet<StillAsks>,
}

/// The one role of a company with `roles` that judges the answers about calls where a merge needs a review of each of
/// `groups` and of those `tagged` for it: the security auditor where one group is the auditor's alone, else a
/// developer, or who has that role's duties where the company has none. Where none of these reviews is that role's, the
/// first that one is of: nobody else is called to read the change.
fn judge_of(groups: &[Group], tagged: &[&Group], roles: &CompanyRoles) -> String {
    let auditors = |group: &Group| {
        !group.is_empty() && group.iter().all(|role| role == SECURITY_AUDITOR)
    };
    let judge = match groups.iter().any(auditors) {
        true => SECURITY_AUDITOR,
        false => DEVELOPER,
    };
    let holder = match roles.gives(&[judge.to_owned()]) {
        true => judge,
        false => roles.holder(judge),
    };
    let seats = || groups.iter().chain(tagged.iter().copied()).flatten();
    let first = match seats().any(|role| role == judge || role == holder) {
        true => None,
        false => seats().find(|role| roles.gives(slice::from_ref(*role))),
    };
    first.map_or(holder, String::as_str).to_owned()
}

/// Why a change can't merge yet though every review of it is in, and who clears that.
pub(crate) struct AnswersWait {
    /// Why, in words.
    pub(crate) why: String,
    /// Who clears it.
    pub(crate) by: Mover,
    /// How many answers wait for a judgement; 0 where it waits for something else.
    pub(crate) answers: usize,
}

/// A file of a change with its text at the head.
struct ReadFile<'f> {
    path: &'f str,
    patch: Cow<'f, str>,
    text: String,
}

impl ReadFile<'_> {
    fn as_changed(&self) -> ChangedFile<'_> {
        ChangedFile {
            path: self.path,
            patch: &self.patch,
            text: &self.text,
        }
    }
}

/// The files of a change that somebody reads.
#[derive(Default)]
struct Changed<'f> {
    read: Vec<ReadFile<'f>>,
    /// Those that GitHub gives no patch or text of.
    unread: Vec<String>,
}

/// A commit whose code has no index of who calls whom.
struct Unindexed {
    head: Sha,
    /// Why, where the daemon knows it.
    why: Option<Why>,
}

impl Unindexed {
    /// What it means for the traces of a review, on a line of its own.
    fn to_reviewer(&self) -> String {
        match &self.why {
            Some(why) => format!("no trace is known: {why}\n"),
            None => format!(
                "no trace is known yet: the code has no index at {}\n",
                self.head
            ),
        }
    }
}

impl fmt::Display for Unindexed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.why {
            Some(why) => write!(f, "no call paths: {why}"),
            None => write!(
                f,
                "who calls what you changed is not asked: the code has no index at {} yet. `gh pr ready` asks it \
                 once it has one.",
                self.head
            ),
        }
    }
}

/// The files of a pull request at its head, their list and the text of each read from GitHub once.
pub(crate) struct HeadTexts<'a, G> {
    github: &'a G,
    at: AskedAt<'a>,
    /// What the change does to each file, once it is read; none inside where GitHub cuts the list.
    files: Option<Option<Rc<[FileDiff]>>>,
    read: HashMap<String, Option<String>>,
    /// What has no index, where the change can't be followed for want of one.
    unindexed: Option<Unindexed>,
    /// What the change reaches, once it is followed.
    followed: Option<Option<Reaches>>,
    /// The rows of its task that the change is about to be linked for.
    to_link: &'a [String],
}

impl<'a, G: GitHub> HeadTexts<'a, G> {
    fn new(github: &'a G, at: AskedAt<'a>) -> HeadTexts<'a, G> {
        HeadTexts {
            github,
            at,
            files: None,
            read: HashMap::new(),
            unindexed: None,
            followed: None,
            to_link: &[],
        }
    }

    /// It, whose change is asked about the points of `rows` too, before its task links it for them.
    fn linking(self, rows: &'a [String]) -> HeadTexts<'a, G> {
        HeadTexts {
            to_link: rows,
            ..self
        }
    }

    /// What the change does to each file; none where GitHub cuts the list. A file that `reads` leaves out may lack its
    /// patch.
    fn files(
        &mut self,
        reads: impl Fn(&str) -> bool,
    ) -> Result<Option<Rc<[FileDiff]>>, CompanyError> {
        if let Some(files) = &self.files {
            return Ok(files.clone());
        }
        let mut files = self.github.whole_files(self.at.pr)?;
        // GitHub leaves patches out of a long answer, and says of such a file that no line of it changes, as of a picture.
        let lacks = |file: &FileDiff| {
            file.patch.is_none() && file.moved().is_none() && reads(&file.filename)
        };
        match &mut files {
            None => files = self.compared(),
            Some(listed) if listed.iter().any(lacks) => {
                let compared = self.compared().unwrap_or_default().into_iter();
                let mut patches: HashMap<String, Option<String>> =
                    compared.map(|file| (file.filename, file.patch)).collect();
                for file in listed.iter_mut().filter(|file| lacks(file)) {
                    file.patch = patches.remove(&file.filename).flatten();
                }
            }
            Some(_) => {}
        }
        Ok(self.files.insert(files.map(Rc::from)).clone())
    }

    /// What the change does to each file as a copy of the repository tells it; none where that can't be asked, and the
    /// log says why.
    fn compared(&self) -> Option<Vec<FileDiff>> {
        let AskedAt { pr, sha, .. } = self.at;
        let tips = self.github.tips(slice::from_ref(pr));
        let compared = tips.and_then(Answers::whole).and_then(|tips| {
            let Some(tips) = tips.get(pr).filter(|tips| tips.head == *sha) else {
                return Ok(None);
            };
            let compare = self.github.whole_compare(&pr.repo, &tips.base.tip, sha)?;
            Ok(Some(compare.files))
        });
        compared
            .inspect_err(|error| {
                tracing::warn!(%pr, %error, "co: the patches that GitHub leaves out are not read");
            })
            .ok()
            .flatten()
    }

    /// Reads the text of each of `files` that is not read yet, in one call.
    fn fetch<'f>(
        &mut self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<(), CompanyError> {
        let new = files
            .into_iter()
            .filter(|file| !self.read.contains_key(*file));
        let new: Vec<&str> = new.collect::<BTreeSet<&str>>().into_iter().collect();
        if !new.is_empty() {
            let AskedAt { pr, sha, .. } = self.at;
            self.read
                .extend(self.github.file_texts(&pr.repo, &new, sha.as_str())?);
        }
        Ok(())
    }

    /// Those of `files` that `reads` names, but for a move alone, with their texts at the head, which are read together
    /// with `beside`.
    fn changed<'f>(
        &mut self,
        files: &'f [FileDiff],
        reads: impl Fn(&str) -> bool,
        beside: impl Iterator<Item = &'f str>,
    ) -> Result<Changed<'f>, CompanyError> {
        let changed = files
            .iter()
            .filter(|file| file.moved().is_none() && reads(&file.filename));
        let held = changed.clone().filter(|file| file.status != "removed");
        self.fetch(held.map(|file| file.filename.as_str()).chain(beside))?;
        let mut found = Changed::default();
        for file in changed {
            let path = file.filename.as_str();
            // A file that the change removes has no text at the head.
            let removed = file.status == "removed";
            let text = match removed {
                true => Some(String::new()),
                false => self.text(path)?.map(str::to_owned),
            };
            match (file.patch.as_deref(), text) {
                (Some(patch), Some(text)) => {
                    let patch = Patch {
                        path,
                        text: patch,
                        head: &text,
                    }
                    .beside_layout();
                    if !patch.is_empty() {
                        found.read.push(ReadFile { path, patch, text });
                    }
                }
                _ if removed => {}
                _ => found.unread.push(path.to_owned()),
            }
        }
        Ok(found)
    }

    /// The text of `file`; none where the head has no such file.
    fn text(&mut self, file: &str) -> Result<Option<&str>, CompanyError> {
        self.fetch([file])?;
        Ok(self.read.get(file).and_then(Option::as_deref))
    }

    /// What the change reaches, where its author or a reviewer is asked about that.
    fn reaches(&mut self, questions: &Questions) -> Option<&Reaches> {
        questions.ways().or(questions.traces())?;
        if self.followed.is_none() {
            let reaches = match self.at.callers.reaches(self.at.pr, self.at.sha) {
                Some(Answer::Reaches(reaches)) => Some(reaches),
                Some(Answer::NoIndex {
                    why: Some(Why::NoCode | Why::Untouched),
                    ..
                }) => None,
                Some(Answer::NoIndex { head, why }) => {
                    self.unindexed = Some(Unindexed { head, why });
                    None
                }
                None => None,
            };
            self.followed = Some(reaches);
        }
        self.followed.as_ref()?.as_ref()
    }

    /// Who uses the names of the change outside the code; none where the settings tell nobody or nobody can look here.
    fn uses(&self, questions: &Questions) -> Option<ToldUses> {
        let told = questions.uses()?;
        let found = self.at.callers.uses(self.at.pr, self.at.sha, &told.past)?;
        Some(ToldUses {
            found,
            most: told.most,
        })
    }

    /// What the change asks at the head, with the answers of `log` that end there; `reaches` is what it reaches.
    fn asked(
        &mut self,
        questions: &Questions,
        log: &AnswerLog,
        reaches: Option<&Reaches>,
    ) -> Result<AskedHere, CompanyError> {
        let mut asked = AskedHere::default();
        if !questions.by_files() {
            asked.scopes = Some(Vec::new());
            return Ok(asked);
        }
        let Some(files) = self.files(|path| questions.reads(path))? else {
            asked
                .unread
                .push("the files past the end of GitHub's list".to_owned());
            asked.scopes = Some(Vec::new());
            return Ok(asked);
        };
        let answers = log.answers(self.at.sha);
        // What an answer given before points to is read with what the change holds.
        let shown = answers.values().filter_map(|(grounds, _)| match grounds {
            Grounds::Shown { at, .. } => Some(at.file.as_str()),
            Grounds::Cannot(_) => None,
        });
        let telling = questions.telling(files.iter().map(|file| file.filename.as_str()));
        let beside = shown.chain(telling.iter().map(String::as_str));
        let changed = self.changed(&files, |path| questions.reads(path), beside)?;
        asked.unread.extend(changed.unread);
        let read: Vec<ChangedFile<'_>> =
            changed.read.iter().map(ReadFile::as_changed).collect();
        let touched = questions.touched(&read, &self.read);
        asked.points = questions.points(&read, &touched);
        if let Some(reaches) = reaches {
            let (points, followed) = Followed::of(reaches, questions.ways());
            asked.points.extend(points);
            asked.followed = Some(followed);
        }
        asked.scopes = Some(Touched::scopes(&touched));
        for AskedPoint { set, place, .. } in &mut asked.points {
            place.keep_new(&log.touched(set));
        }
        asked.limit = questions.at_once(files.iter().map(|file| file.changes).sum());
        for (question, (grounds, _)) in answers {
            let same = |point: &&AskedPoint| {
                point.set == question.set && point.place.id() == question.place
            };
            let Some(point) = asked.points.iter().find(same) else {
                continue;
            };
            let gone = match grounds {
                Grounds::Shown { at, .. } => {
                    !self.text(&at.file)?.is_some_and(|text| at.stands_in(text))
                }
                Grounds::Cannot(_) => false,
            };
            if gone || !point.place.touched().is_empty() {
                asked.lost.push(question.clone());
            }
        }
        Ok(asked)
    }

    /// The grounds `given` names, its shown line found at the head.
    fn grounds(
        &mut self,
        given: &impl fmt::Display,
        grounds: &GivenGrounds,
    ) -> Result<Grounds, CompanyError> {
        match grounds {
            GivenGrounds::Cannot(why) => Ok(Grounds::Cannot(why.to_string())),
            // An earlier co reads the answer as words.
            GivenGrounds::Point(answer) => Ok(Grounds::Cannot(answer.to_string())),
            GivenGrounds::Shown { file, line } => {
                let at = self
                    .text(file)?
                    .and_then(|text| CallId::of(file, text, *line));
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
    /// Whether a change of `repo` is asked anything, or one of any repository without it.
    pub fn asks_authors(&self, repo: Option<&Repo>) -> Result<bool, CompanyError> {
        if let Some(repo) = repo {
            return Ok(self.questions_asked(repo)?.is_some());
        }
        let keeps = || -> Result<bool, QuestionsError> {
            Ok(KeptRules::of(self.build)?.repos().next().is_some())
        };
        Ok(Questions::of(self.build)?.is_some() || keeps()?)
    }

    /// The settings of the questions on a change of `repo`; none where no build file holds them or they are off.
    fn questions_asked(&self, repo: &Repo) -> Result<Option<Questions>, CompanyError> {
        Ok(Questions::at(self.build, repo)?)
    }

    /// The log of the kept checks at `at`, and the line that it lacks of what they say there.
    fn kept_at(
        &self,
        tasks: &(impl Tasks + ?Sized),
        at: AskedAt<'_>,
    ) -> Result<(KeptLog, Option<KeptRow>), CompanyError> {
        let log = KeptLog::of(tasks, at.task_id, at.pr)?;
        let asked = at.kept.and_then(|kept| log.with(at.sha, kept));
        let asked = asked.map(|checks| self.kept_row(at, KeptBody::Asked { checks }));
        Ok((log, asked))
    }

    fn kept_row(&self, at: AskedAt<'_>, body: KeptBody) -> KeptRow {
        KeptRow {
            at: At::from(self.store.as_ref().now()),
            session: self.session.id.clone(),
            url: at.pr.clone(),
            sha: at.sha.clone(),
            body,
        }
    }

    /// The answers' log of the pull request, and what its head asks where no line of it says so yet, or where the change
    /// was not followed up its callers or not read by the lints there and now is, or the other side of a bond, read as
    /// `sides` says, is another.
    fn asked_at<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        sides: Sides,
    ) -> Result<(AnswerLog, Option<AskedHere>), CompanyError> {
        let AskedAt {
            task_id, pr, sha, ..
        } = texts.at;
        let log = AnswerLog::of(self.store.as_ref(), task_id, pr)?;
        let here = log.here(sha);
        let followed = here.is_some_and(|here| here.followed.is_some());
        let reaches = if followed {
            None
        } else {
            texts.reaches(questions).cloned()
        };
        let asked = match (here, &reaches) {
            (Some(_), None) => None,
            _ => Some(texts.asked(questions, &log, reaches.as_ref())?),
        };
        let asked = AskedHere::linted(asked, here, texts.at.linted, &questions.lints);
        let (sides, bonds) = match questions.bonds().filter(|_| sides != Sides::Unread) {
            Some(asked) => (sides, self.sides_of(texts.github, pr, &asked.name)?),
            None => (Sides::Unread, Vec::new()),
        };
        let asked = AskedHere::bonded(asked, here, bonds, sides);
        let asked = match questions.owner_points() {
            Some(question) => {
                let points =
                    self.points_of(pr, (task_id, texts.to_link), &question.name)?;
                AskedHere::placed(asked, here, &SetName::points(), points, true)
            }
            None => asked,
        };
        Ok((log, asked))
    }

    /// How each question stands at the head of `texts`, one that was not asked there yet worked out and not recorded.
    fn head_now<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        sides: Sides,
    ) -> Result<Option<AskedHead>, CompanyError> {
        let at = texts.at;
        let (mut log, asked) = self.asked_at(texts, questions, sides)?;
        log.0
            .extend(asked.map(|asked| self.row(at, RowBody::Asked(asked))));
        let (mut kept, asked) = self.kept_at(self.store.as_ref(), at)?;
        kept.0.extend(asked);
        Ok(log.beside(&kept, &questions.kept, at.sha))
    }

    /// Whether nobody of the staff wrote the pull request at `at`: its author reads no question of `co`, so none is put.
    pub(crate) fn by_outsider(&self, at: AskedAt<'_>) -> Result<bool, CompanyError> {
        Ok(self
            .store
            .as_ref()
            .load(at.task_id)?
            .outside
            .contains_key(at.pr))
    }

    /// Why the change at `at` can't merge yet: an answer that its author owes, or one that no reviewer has judged. None
    /// unless the settings hold approves back, and none for a change from outside the staff.
    pub(crate) fn unjudged(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
    ) -> Result<Option<AnswersWait>, CompanyError> {
        // Whatever the settings ask of an author, nothing that the owner did not agree to goes in.
        if let Some(PointsWait { why, by }) = self.differences_at(at.pr)?.waits() {
            return Ok(Some(AnswersWait {
                why,
                by,
                answers: 0,
            }));
        }
        let (questions, unread) = Questions::of_approve(self.build, Some(&at.pr.repo))?;
        if let Some(why) = unread {
            tracing::warn!(%why, "the sets of questions do not read; a merge waits for none of them");
        }
        let Some(questions) = questions.filter(Questions::held) else {
            return Ok(None);
        };
        if self.by_outsider(at)? {
            return Ok(None);
        }
        let of_author = |why| AnswersWait {
            why,
            by: Mover::Author(Does::Clear),
            answers: 0,
        };
        let mut texts = HeadTexts::new(github, at);
        let head = self.head_now(&mut texts, &questions, Sides::Unread)?;
        let changed = head.as_ref().map_or(&[][..], |head| &head.changed);
        let points = self.owners_answers((at.task_id, at.pr), changed)?.waits();
        let points = points.map(|PointsWait { why, by }| AnswersWait {
            why,
            by,
            answers: 0,
        });
        // Where the owner alone moves there, the author gives meanwhile what else they owe.
        let is_nobodys =
            |waits: &AnswersWait| matches!(waits.by, Mover::Nobody(Comes::Answer));
        if points.as_ref().is_some_and(|waits| !is_nobodys(waits)) {
            return Ok(points);
        }
        // GitHub is asked for the files only where a lint that asks has not looked.
        let unlooked = head
            .as_ref()
            .map_or_else(Vec::new, |head| questions.lints.unlooked(&head.lints));
        if !unlooked.is_empty()
            && let Some(files) = texts.files(|path| questions.reads(path))?
        {
            let files = files.iter().map(|file| file.filename.as_str());
            if let Some(names) = Lint::over(&unlooked, files) {
                return Ok(Some(of_author(format!(
                    "these lints did not look at its newest version: {names}: co pr link {} {}",
                    at.task_id, at.pr
                ))));
            }
        }
        if let Some(why) = head.as_ref().and_then(|head| head.kept.waits())
            && let Some(files) = texts.files(|path| questions.reads(path))?
            && files
                .iter()
                .any(|file| RepoChecks::read_file(&file.filename))
        {
            return Ok(Some(of_author(format!(
                "{why}: co pr link {} {}",
                at.task_id, at.pr
            ))));
        }
        let holds =
            |question: &Question| questions.holds(&question.set, &question.question);
        Ok(match head.and_then(|head| head.waits(holds)) {
            None => points,
            // No judge approves before the owner answered.
            Some(Waiting::Unjudged(_)) if points.is_some() => points,
            Some(Waiting::Unanswered(open)) => Some(of_author(format!(
                "{} question(s) on what it calls or what the lints and the kept checks find wait for the author's answers: co pr link {} {}",
                open.len(),
                at.task_id,
                at.pr
            ))),
            Some(Waiting::Unjudged(open)) => {
                let files = texts.files(|path| questions.reads(path))?;
                let files = files.iter().flat_map(|files| files.iter());
                let files: Vec<String> =
                    files.flat_map(FileDiff::paths).map(str::to_owned).collect();
                let required =
                    self.config
                        .required(&at.pr.repo, &files, GateName::Merge, &[]);
                let task = self.store.as_ref().load(at.task_id)?;
                let judges = self.judges_of(&task, at.pr, &required)?;
                let roles: BTreeSet<&str> = open
                    .iter()
                    .map(|question| judges.of(&question.set))
                    .collect();
                let named: Vec<String> =
                    roles.iter().map(|role| called(role).to_string()).collect();
                Some(AnswersWait {
                    why: format!(
                        "{} answer(s) of its author wait for the judgement of the {}",
                        open.len(),
                        named.join(" and the ")
                    ),
                    by: Mover::Reviewers(
                        roles.iter().map(|role| vec![(*role).to_owned()]).collect(),
                    ),
                    answers: open.len(),
                })
            }
        })
    }

    /// Who judges the author's answers about the change `pr` of `task`, whose merge needs a review of each of
    /// `required`.
    fn judges_of(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        required: &[Group],
    ) -> Result<Judges, CompanyError> {
        let others = judge_of(required, &task.tagged_groups(pr), &self.config.roles);
        let points = task.point_judge(pr, required, &self.gone()?);
        Ok(Judges {
            points: points.map_or_else(|| others.clone(), str::to_owned),
            others,
        })
    }

    /// `given` as the log keeps it at `head`, that of `texts`, with what it says of the functions that got stricter. Refused
    /// naming each entry that answers no question there, or whose grounds do not stand at that commit.
    fn answers_of<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        head: &AskedHead,
        given: &GivenAnswers,
    ) -> Result<(Vec<Answered>, Option<RowBody>), CompanyError> {
        let at = texts.at;
        let grounds = given.answers.iter().filter_map(|given| match &given.says {
            Says::Answer(GivenGrounds::Shown { file, .. }) => Some(file.as_str()),
            _ => None,
        });
        texts.fetch(grounds)?;
        let mut answers: Vec<Answered> = Vec::new();
        let mut gaps = Lacks::default();
        let plan = TaskPlan::of(at.task_id);
        for given in &given.answers {
            let answer = self.answer_of(texts, head, &plan, given);
            let Some(answer) = gaps.of(answer)? else {
                continue;
            };
            if answers.iter().any(|other| other.to == answer.to) {
                gaps.add(Refusal::new(format!("{given}: answered twice")));
                continue;
            }
            answers.push(answer);
        }
        let stricter = given.stricter.as_ref();
        let stricter = stricter.map(|named| head.stricter(named)).transpose();
        let stricter = gaps.of(stricter.map_err(CompanyError::from))?;
        gaps.none()?;
        Ok((answers, stricter.flatten()))
    }

    /// `given`, an entry of its author's answers at `head`, as the log keeps it.
    fn answer_of<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        head: &AskedHead,
        plan: &TaskPlan<'_>,
        given: &Given,
    ) -> Result<Answered, CompanyError> {
        let (at, github) = (texts.at, texts.github);
        let Says::Answer(grounds) = &given.says else {
            return Err(Refusal::new(format!(
                "{given}: the reviewer judges; an author's answer is shown or cannot"
            ))
            .into());
        };
        let (to, _) = head.named(given).map_err(Refusal::new)?;
        if to.set.is_found() && matches!(grounds, GivenGrounds::Shown { .. }) {
            let by = match to.set == SetName::lints() {
                true => "lint",
                false => "kept check",
            };
            return Err(Refusal::new(format!(
                "{given}: what a {by} finds is mended, or `cannot` says why the code stays"
            ))
            .into());
        }
        let point = self.point_of(plan, head.place_of(given), given, grounds)?;
        let grounds = texts.grounds(given, grounds)?;
        self.clean(&grounds.to_string())?;
        Ok(Answered {
            compared: head.side_of(to).cloned(),
            to: to.clone(),
            grounds,
            point,
            asked: None,
            difference: None,
            mended: given
                .mended
                .as_ref()
                .map(|named| named.of(github, at.pr))
                .transpose()?,
        })
    }

    fn row(&self, at: AskedAt<'_>, body: RowBody) -> AnswerRow {
        AnswerRow {
            at: At::from(self.store.as_ref().now()),
            session: self.session.id.clone(),
            url: at.pr.clone(),
            sha: at.sha.clone(),
            act: None,
            body,
        }
    }

    /// What `asker`, this session, answered at `at`.
    fn answer_row(&self, at: AskedAt<'_>, asker: &Asker, body: RowBody) -> AnswerRow {
        AnswerRow {
            act: asker.act,
            ..self.row(at, body)
        }
    }

    /// This session, as it answers by `act`.
    fn answerer(&self, act: Option<VerdictAct>) -> Answerer<'_> {
        Answerer {
            session: &self.session.id,
            act,
        }
    }
}

impl Company<'_, Store> {
    /// What the change at `at` is asked, from its log or from GitHub, and then in its log.
    fn ask<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        sides: Sides,
    ) -> Result<AskedHead, CompanyError> {
        let at = texts.at;
        if let (_, Some(asked)) = self.asked_at(texts, questions, sides)? {
            self.store.write(|write| {
                // Another command may have asked at this head since.
                let log = AnswerLog::of(&*write, at.task_id, at.pr)?;
                let more = |here: &AskedHere| {
                    here.followed.is_none() && asked.followed.is_some()
                        || !asked.lints.is_subset(&here.lints)
                        || !asked.points.iter().all(|point| here.asks(point))
                        || sides != Sides::Unread && !asked.bonds().eq(here.bonds())
                };
                if log.here(at.sha).is_none_or(more) {
                    write.add_answers(
                        at.task_id,
                        &[self.row(at, RowBody::Asked(asked.clone()))],
                        "asked",
                    )?;
                }
                Ok::<_, CompanyError>(())
            })?;
        }
        if let (_, Some(_)) = self.kept_at(self.store, at)? {
            self.store.write(|write| {
                // Another command may have asked since.
                match self.kept_at(&*write, at)? {
                    (_, Some(row)) => write.add_kept(at.task_id, &[row], "asked"),
                    (_, None) => Ok(()),
                }
            })?;
        }
        self.head(at, questions, (&[], &[]))
    }

    /// What the logs hold asked at `at`, with `more` after the lines of each.
    fn head(
        &self,
        at: AskedAt<'_>,
        questions: &Questions,
        (more, more_kept): (&[AnswerRow], &[KeptRow]),
    ) -> Result<AskedHead, CompanyError> {
        let mut log = AnswerLog::of(self.store.as_ref(), at.task_id, at.pr)?;
        log.0.extend_from_slice(more);
        let mut kept = KeptLog::of(self.store.as_ref(), at.task_id, at.pr)?;
        kept.0.extend_from_slice(more_kept);
        let head = log.beside(&kept, &questions.kept, at.sha);
        head.ok_or_else(|| {
            Refusal::new(format!("nothing is asked of {} at {}", at.pr, at.sha)).into()
        })
    }

    fn log(
        &self,
        at: AskedAt<'_>,
        body: RowBody,
        kind: &str,
    ) -> Result<(), CompanyError> {
        let row = self.row(at, body);
        self.store
            .write(|write| write.add_answers(at.task_id, slice::from_ref(&row), kind))
    }

    /// What the author of the pull request at `at` is asked, once `given` is recorded: only the author answers. Empty
    /// where no questions are on, or nobody of the staff wrote it. The questions past the limit come with `all`. In
    /// `told` a head that can't be asked is a line of it, unless `given` would be lost.
    pub fn ask_author(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        given: Option<Answering<'_>>,
        all: bool,
    ) -> Result<ToldAuthor, CompanyError> {
        let Some(questions) = self.questions_asked(&at.pr.repo)? else {
            return match given {
                Some(_) => Err(Refusal::new(
                    "no questions are on, so no answer is recorded.",
                )
                .into()),
                None => Ok(ToldAuthor::default()),
            };
        };
        if self.by_outsider(at)? {
            return match given {
                Some(_) => Err(Refusal::new(format!(
                    "nobody of the staff wrote {}, so its author is asked nothing and no answer is recorded.",
                    at.pr
                ))
                .into()),
                None => Ok(ToldAuthor::default()),
            };
        }
        let mut texts = HeadTexts::new(github, at);
        // An answer speaks of the commit that its author was shown.
        let sides = match given {
            Some(_) => Sides::AsPut,
            None => Sides::Newest,
        };
        let mut head = match self.ask(&mut texts, &questions, sides) {
            Err(why) if !questions.held() && given.is_none() => {
                return Ok(ToldAuthor {
                    text: NotAsked(&why).to_string(),
                    ..ToldAuthor::default()
                })
            }
            asked => asked?,
        };
        let mut put = Put::default();
        if let Some(Answering {
            answers: given,
            owner,
        }) = given
        {
            let task = self.store.load(at.task_id)?;
            if task.prs.get(at.pr).map(String::as_str)
                != Some(task.member_id(&self.session.id))
            {
                return Err(Refusal::new(format!(
                    "only the author of {} answers for it.",
                    at.pr
                ))
                .into());
            }
            let (mut answers, stricter) = self.answers_of(&mut texts, &head, given)?;
            // Asked last: the owner hears of no answer that is refused.
            put = self.put_to_owner(at, &head, owner, &mut answers)?;
            if let Some(stricter) = stricter {
                self.log(at, stricter, "stricter")?;
            }
            let reasons = head.kept.reasons(&mut answers);
            if !reasons.is_empty() {
                let row = self.kept_row(at, KeptBody::Answered { answers: reasons });
                self.store.write(|write| {
                    write.add_kept(at.task_id, slice::from_ref(&row), "answered")
                })?;
            }
            if !answers.is_empty() {
                self.log(at, RowBody::Answered { answers }, "answered")?;
            }
            head = self.head(at, &questions, (&[], &[]))?;
        }
        let asked = AskedOfAuthor {
            unindexed: texts.unindexed.as_ref(),
            uses: given.is_none().then(|| texts.uses(&questions)).flatten(),
            task_id: at.task_id,
            pr: at.pr,
            questions: &questions,
            head: &head,
            all,
        };
        Ok(ToldAuthor {
            text: format!("{asked}{}", put.again),
            changed: put.changed,
            left: put.left,
        })
    }

    /// The author's answers weighed for the verdict `asked` by the one reviewer that judges them, never the author: about
    /// calls and lints the security auditor where a review group is the auditor's alone, else a developer; about points
    /// the role [`PointJudge::point_judge`] names, else that same one. The verdict records its
    /// judgements, and each reviewer's answers to the questions of its role. Nothing for one that does not stand at the
    /// live head, or for a change that no pull request shows; `looked` gives what the programs say of it, asked for the one
    /// that judges alone.
    pub fn weigh(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        looked: impl FnOnce() -> Looked,
    ) -> Result<Weighed, CompanyError> {
        let shown = match asked.subject {
            Subject::Change(_) => {
                let task = self.store.as_ref().load(asked.task_id)?;
                task.link_of(asked.subject).map(Subject::PullRequest)
            }
            _ => None,
        };
        let asked = &Judgment {
            subject: shown.as_ref().unwrap_or(asked.subject),
            ..*asked
        };
        let repo = asked.subject.pull_request().map(|pr| &pr.repo);
        let (questions, unread) = Questions::of_approve(self.build, repo)?;
        let mut weighed = match questions {
            Some(questions) => {
                let mut weighed = self.weigh_by(github, asked, looked, &questions)?;
                let owned = self.weigh_reviewer(github, asked, &questions);
                weighed.said.push_str(&owned.said);
                weighed.judged.extend(owned.rows);
                let refused = [weighed.refused.take(), owned.refused];
                weighed.refused = refused.into_iter().flatten().reduce(Refusal::and);
                weighed
            }
            None => Weighed::default(),
        };
        let decision = asked.typed.map(|typed| typed.decision()).or(asked.decision);
        if let (Some(Decision::Approve), Some(change)) =
            (decision, asked.subject.change())
            && let Some(PointsWait { why, .. }) =
                self.keeps_approve(asked.task_id, &change)?
        {
            let refused = Refusal::new(format!(
                "approve refused: {why}. What differs from the owner's words merges once they agreed."
            ));
            weighed.refused = Some(match weighed.refused.take() {
                Some(other) => refused.and(other),
                None => refused,
            });
        }
        if let Some(why) = unread {
            weighed
                .said
                .push_str(&format!("no set of questions is read: {why}\n"));
        }
        Ok(weighed)
    }

    /// The author's answers about the change at `at`, whose head is `live`, that wait for the word of this session as its
    /// reviewer before an approve; none where another reviewer judges them.
    pub(crate) fn to_judge(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        live: &AtHead,
        on_behalf: Option<&str>,
    ) -> Result<Vec<ToJudge>, CompanyError> {
        let (questions, _) = Questions::of_approve(self.build, Some(&at.pr.repo))?;
        let Some(questions) = questions.filter(Questions::held) else {
            return Ok(Vec::new());
        };
        let reviewer = self.reviewer(at.pr, on_behalf)?;
        if reviewer.task.outside.contains_key(at.pr) {
            return Ok(Vec::new());
        }
        let judge =
            self.answers_judge(&reviewer, (at.task_id, at.pr), live, &questions)?;
        if !judge.judges(&SetName::calls()) && !judge.judges(&SetName::points()) {
            return Ok(Vec::new());
        }
        let head =
            self.ask(&mut HeadTexts::new(github, at), &questions, Sides::Unread)?;
        let mut open = Vec::new();
        for (number, (place, asked)) in (1..).zip(&head.points) {
            for (question, standing) in asked {
                let waits = judge.judges(&question.set)
                    && question.is_judged()
                    && questions.holds(&question.set, &question.question);
                if let Standing::Answered(grounds) = standing
                    && waits
                {
                    let words = questions.words(&question.set, &question.question);
                    let words = words.unwrap_or_default();
                    open.push(ToJudge {
                        set: question.set.clone(),
                        place: number,
                        question: question.question.clone(),
                        asks: Asks::words(
                            format_args!("{place}:"),
                            &format!("{words} Its author: {grounds}"),
                        ),
                    });
                }
            }
        }
        Ok(open)
    }

    /// Who judges the author's answers about the change `pr` of the task `task_id`, seen by `reviewer`.
    fn answers_judge<'q>(
        &self,
        reviewer: &Reviewer,
        (task_id, pr): (&str, &PullRequestRef),
        live: &AtHead,
        questions: &'q Questions,
    ) -> Result<AnswersJudge<'q>, CompanyError> {
        let task = &reviewer.task;
        let author = task.prs.get(pr).filter(|_| task.id == task_id);
        Ok(AnswersJudge {
            questions,
            is_author: author.is_none_or(|author| *author == reviewer.member),
            role: reviewer.role.clone(),
            judges: self.judges_of(task, pr, &live.required)?,
        })
    }

    /// The same by `questions`.
    fn weigh_by(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        looked: impl FnOnce() -> Looked,
        questions: &Questions,
    ) -> Result<Weighed, CompanyError> {
        if questions.calls.is_none()
            && !questions.lints.ask()
            && questions.owner_points().is_none()
            && questions.kept.checks.is_empty()
        {
            return Ok(Weighed::default());
        }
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
        if task.outside.contains_key(pr) {
            return match given {
                [] => Ok(Weighed::default()),
                _ => Err(Refusal::new(format!(
                    "answers: nobody of the staff wrote {pr}, so its author gave none to judge; give what you found as a \
                     finding"
                ))
                .into()),
            };
        }
        let judge =
            self.answers_judge(&reviewer, (asked.task_id, pr), live, questions)?;
        let judges = |set: &SetName| judge.judges(set);
        if !judges(&SetName::calls()) && !judges(&SetName::points()) {
            let by_set = [
                (SetName::calls(), "calls, lints and kept checks"),
                (SetName::points(), "points"),
            ];
            let judged: Vec<String> = by_set
                .iter()
                .filter(|(set, _)| judge.is_asked(set))
                .map(|(set, of)| {
                    format!(
                        "the {} judges the author's answers about {of}",
                        called(judge.of(set))
                    )
                })
                .collect();
            return match given {
                [] => Ok(Weighed::default()),
                _ if judge.is_author => Err(Refusal::new(format!(
                    "answers: {pr} is yours, and its author judges none of its answers"
                ))
                .into()),
                _ => Err(Refusal::new(format!("answers: {}", judged.join("; "))).into()),
            };
        }
        let Looked { linted, kept } = looked();
        let linted = linted.as_ref();
        let at = AskedAt {
            task_id: asked.task_id,
            pr,
            sha,
            callers: &NoCallers,
            linted,
            kept: kept.as_ref(),
        };
        let mut head =
            match self.ask(&mut HeadTexts::new(github, at), questions, Sides::Unread) {
                Err(why) if !questions.held() => {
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
                return Err(Refusal::new(format!(
                    "{given}: the author answers; you give held or finding"
                ))
                .into());
            };
            let (of, standing) = head.named(given).map_err(Refusal::new)?;
            if !judges(&of.set) {
                return Err(Refusal::new(format!(
                    "{given}: the {} judges the author's answers about {}",
                    called(judge.of(&of.set)),
                    of.set
                ))
                .into());
            }
            if *standing == Standing::Open {
                return Err(Refusal::new(format!(
                    "{given}: the author has not answered it"
                ))
                .into());
            }
            if judgements.iter().any(|judged| judged.of == *of) {
                return Err(Refusal::new(format!("{given}: judged twice")).into());
            }
            if let Judgement::Finding(number) = judgement
                && !(1..=findings).contains(&number)
            {
                return Err(Refusal::new(format!(
                    "{given}: this review has no finding {number}"
                ))
                .into());
            }
            judgements.push(Judged {
                of: of.clone(),
                judgement,
            });
        }
        let mut judged = Vec::new();
        let mut kept = Vec::new();
        let of_kept = head.kept.judged(&mut judgements);
        if !of_kept.is_empty() {
            let judgements = of_kept;
            kept.push(self.kept_row(at, KeptBody::Judged { judgements }));
        }
        if !judgements.is_empty() {
            judged.push(self.row(at, RowBody::Judged { judgements }));
        }
        if !judged.is_empty() || !kept.is_empty() {
            head = self.head(at, questions, (&judged, &kept))?;
        }
        // Whoever judges the points reads what the owner answered, whatever its verdict.
        let changed = match judges(&SetName::points()) {
            true => &head.changed[..],
            false => &[],
        };
        let agreed = self.owners_answers((asked.task_id, pr), changed)?;
        let mut weighed = Weighed {
            said: format!(
                "{}{}{}{agreed}",
                head.unread(),
                head.kept,
                linted.and_then(Linted::unread).unwrap_or_default()
            ),
            judged,
            kept,
            ..Weighed::default()
        };
        if decision != Some(Decision::Approve) {
            return Ok(weighed);
        }
        let files = live.files.iter().map(String::as_str);
        let unlooked = questions.lints.unlooked(&head.lints);
        if let Some(names) = Lint::over(&unlooked, files) {
            weighed.refused = Some(Refusal::new(format!(
                "approve refused: an approve waits for what these lints find, and they did not look at {sha}: {names}. Record \
                 it again in a minute, or have the author run `co pr link {} {pr}`.",
                asked.task_id
            )));
            return Ok(weighed);
        }
        if let Some(why) = head.kept.waits()
            && live.files.iter().any(|file| RepoChecks::read_file(file))
        {
            weighed.refused = Some(Refusal::new(format!(
                "approve refused: {why}. Record it again in a minute, or have the author run `co pr link {} {pr}`.",
                asked.task_id
            )));
            return Ok(weighed);
        }
        let unasked = head.unasked();
        if !unasked.is_empty() {
            let names: Vec<String> =
                unasked.iter().map(QuestionName::to_string).collect();
            weighed.said.push_str(&format!(
                "approved without {} question(s) about calls past the limit: {}\n",
                names.len(),
                names.join(", ")
            ));
        }
        if let Some(PointsWait { why, .. }) = agreed.waits() {
            weighed.refused = Some(Refusal::new(format!(
                "approve refused: {why}. What differs from the owner's words merges once he agreed."
            )));
            return Ok(weighed);
        }
        // A reviewer's approve waits for the answers it judges alone.
        let holds = |question: &Question| {
            judges(&question.set) && questions.holds(&question.set, &question.question)
        };
        let held = head.waits(holds);
        let is_held = held.is_some();
        let ours = |question: &Question| judges(&question.set) && question.is_judged();
        let Some(waits) = held.or_else(|| head.waits(ours)) else {
            return Ok(weighed);
        };
        let lists = Lists {
            head: &head,
            waits: &waits,
            questions,
        };
        if !is_held {
            weighed.said = format!("{}not held up: {lists}", weighed.said);
            return Ok(weighed);
        }
        let mut refused = format!("approve refused: {lists}");
        if let Waiting::Unanswered(_) = waits {
            refused.push_str(
                "`changes` needs none of them. Whoever goes on with the request is told at its row, or else the lead of \
                 its task.\n",
            );
            weighed.rings = Some(format!(
                "{task_id}: an approve of {pr} waits for its author's answers. Run `co pr link {task_id} {pr}`: it prints \
                 the questions, and takes the answers with `--answers`.",
                task_id = asked.task_id
            ));
        }
        weighed.refused = Some(Refusal::new(refused.trim_end()));
        self.log(at, RowBody::Refused(waits), "refused")?;
        Ok(weighed)
    }
}

/// The reviewer of a change, beside the roles that judge its author's answers.
struct AnswersJudge<'q> {
    questions: &'q Questions,
    /// Whether the reviewer wrote the change, whose author judges nothing.
    is_author: bool,
    role: RoleKey,
    judges: Judges,
}

/// The roles that judge the answers of a change's author.
struct Judges {
    /// Who judges the answers about points of the owner.
    points: String,
    /// Who judges those about calls, lints and kept checks.
    others: String,
}

impl Judges {
    /// The role that judges the answers of `set`.
    fn of(&self, set: &SetName) -> &str {
        match *set == SetName::points() {
            true => &self.points,
            false => &self.others,
        }
    }
}

impl AnswersJudge<'_> {
    /// The role that judges the answers of `set`.
    fn of(&self, set: &SetName) -> &str {
        self.judges.of(set)
    }

    /// Whether the settings ask the questions of `set`.
    fn is_asked(&self, set: &SetName) -> bool {
        match *set == SetName::points() {
            true => self.questions.owner_points().is_some(),
            false => {
                self.questions.calls.is_some()
                    || self.questions.lints.ask()
                    || !self.questions.kept.checks.is_empty()
            }
        }
    }

    /// Whether the reviewer is the one that judges the answers of `set`.
    fn judges(&self, set: &SetName) -> bool {
        !self.is_author && self.is_asked(set) && self.role.as_str() == self.of(set)
    }
}

/// What the answers come to for one verdict.
#[derive(Debug, Default)]
pub struct Weighed {
    /// What the reviewer reads beside its verdict; empty for nothing.
    pub said: String,
    /// Why the verdict is not recorded.
    pub refused: Option<Refusal>,
    /// What whoever goes on with the request is told, where the refusal waits for their answers.
    pub rings: Option<String>,
    /// The lines that go into the record with the verdict ([`Judgment::judged`]).
    pub judged: Vec<AnswerRow>,
    /// The same of those about kept checks ([`Judgment::kept`]).
    pub kept: Vec<KeptRow>,
}

/// Why a change is asked nothing where the questions refuse nothing: GitHub or the record did not answer.
struct NotAsked<'e>(&'e CompanyError);

impl fmt::Display for NotAsked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "no question about this change is asked, and no judgement of its answers is recorded: {}",
            self.0
        )
    }
}

/// The files nobody read for the questions, a line each.
struct Unread<'h>(&'h [String]);

impl fmt::Display for Unread<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|file| {
            writeln!(
                f,
                "not read for the questions: {file}, GitHub gives no patch"
            )
        })
    }
}

impl AskedHead {
    fn unread(&self) -> Unread<'_> {
        Unread(&self.unread)
    }

    /// The author's word that the functions `named` got stricter; refused for one that is none of those it was shown.
    fn stricter(&self, named: &[Line]) -> Result<RowBody, Refusal> {
        let functions: Vec<String> = named.iter().map(Line::to_string).collect();
        let reached = self
            .followed
            .as_ref()
            .map_or(&[][..], |followed| &followed.reached);
        let known = |name: &&String| reached.iter().any(|reached| reached.name == **name);
        match functions.iter().find(|name| !known(name)) {
            Some(unknown) => Err(Refusal::new(format!(
                "stricter: {unknown} is no changed function that callers reach"
            ))),
            None => Ok(RowBody::Stricter { functions }),
        }
    }
}

/// What a reviewer reads of an approve that waits.
struct Lists<'h> {
    head: &'h AskedHead,
    waits: &'h Waiting,
    questions: &'h Questions,
}

impl fmt::Display for Lists<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let waiting = |question: &Question| match self.waits {
            Waiting::Unanswered(open) | Waiting::Unjudged(open) => {
                open.contains(question)
            }
        };
        let (Waiting::Unanswered(open) | Waiting::Unjudged(open)) = self.waits;
        let of = |set: SetName| open.iter().any(|question| question.set == set);
        let (calls, lints) = (of(SetName::calls()), of(SetName::lints()));
        let kept = of(SetName::kept());
        match self.waits {
            Waiting::Unanswered(_) => {
                if calls {
                    writeln!(
                        f,
                        "calls to other services wait for their author's answers."
                    )?;
                }
                if lints {
                    writeln!(
                        f,
                        "what the lints find waits for its author: a mend, or why the code stays."
                    )?;
                }
                if kept {
                    writeln!(
                        f,
                        "what the kept checks find waits for its author: a mend, or why the code is right as it stands."
                    )?;
                }
            }
            Waiting::Unjudged(_) => {
                writeln!(
                    f,
                    "judge each answer with \"answers\" in the findings file: held, or the number of a finding."
                )?;
                if let Some(settings) = self.questions.calls.as_ref().filter(|_| calls) {
                    writeln!(f, "{}", settings.reviewer.trim())?;
                }
                if lints || kept {
                    writeln!(
                        f,
                        "Of what a lint or a kept check finds: open the place. Does the reason hold in this code?"
                    )?;
                }
                writeln!(f)?;
            }
        }
        if let Waiting::Unjudged(open) = self.waits {
            Texts {
                questions: self.questions,
                open,
            }
            .fmt(f)?;
        }
        let mut shape = None;
        for (number, (place, questions)) in (1..).zip(&self.head.points) {
            let mut open = questions
                .iter()
                .filter(|(question, _)| waiting(question))
                .peekable();
            if open.peek().is_none() {
                continue;
            }
            match self.waits {
                Waiting::Unanswered(_) => {
                    let names: Vec<String> = open
                        .map(|(question, _)| question.question.to_string())
                        .collect();
                    writeln!(f, "{number}. {place}: {}", names.join(", "))?;
                }
                Waiting::Unjudged(_) => {
                    writeln!(f, "{number}. {place}")?;
                    for (question, standing) in open {
                        if let Standing::Answered(grounds) = standing {
                            writeln!(
                                f,
                                "   {} of {}: {grounds}",
                                question.question, question.set
                            )?;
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

/// The calls of a change whose author is asked nothing, for the reviewer that would judge the answers; empty for none.
struct ToRead<'h> {
    head: &'h AskedHead,
    questions: &'h Questions,
}

impl fmt::Display for ToRead<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.head.unread().fmt(f)?;
        let of_calls = |question: &Question| question.set == SetName::calls();
        let mut asked = self.head.questions(|_| true);
        asked.retain(of_calls);
        if asked.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "This change calls other services, and its author, who is not of the staff, is asked nothing about them. Look \
             at each call yourself, and give what you find as a finding:"
        )?;
        Texts {
            questions: self.questions,
            open: &asked,
        }
        .fmt(f)?;
        for (place, questions) in &self.head.points {
            let names = questions.iter().filter(|(question, _)| of_calls(question));
            let names: Vec<String> = names
                .map(|(question, _)| question.question.to_string())
                .collect();
            if !names.is_empty() {
                writeln!(f, "- {place}: {}", names.join(", "))?;
            }
        }
        writeln!(f)
    }
}

/// The text of each question in `open`, a line each.
struct Texts<'h> {
    questions: &'h Questions,
    open: &'h [Question],
}

impl fmt::Display for Texts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texts = self.open.iter().filter_map(|question| {
            let (set, name) = (&question.set, &question.question);
            Some((name, self.questions.words(set, name)?))
        });
        // A name that several sets ask by has one text among them, but for the sets of what a program finds.
        for (name, text) in texts.collect::<IndexSet<_>>() {
            writeln!(f, "{name}: {text}")?;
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
    #[serde(skip_serializing_if = "Option::is_none")]
    shown: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cannot: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compared: Option<&'static str>,
}

impl<'h> Blank<'h> {
    /// That of `question` about the place `number`, with the one field that its set's answers hold.
    fn of(set: &'h SetName, number: usize, question: &'h QuestionName) -> Blank<'h> {
        let (found, bond) = (set.is_found(), *set == SetName::bonds());
        Blank {
            set,
            place: vec![number],
            question,
            shown: (!found && !bond).then_some(""),
            cannot: found.then_some(""),
            compared: bond.then_some(""),
        }
    }
}

/// What `co pr link` prints of a change's questions: those still open, with the text of each, and the list to fill.
struct AskedOfAuthor<'h> {
    task_id: &'h str,
    pr: &'h PullRequestRef,
    questions: &'h Questions,
    head: &'h AskedHead,
    /// Whether the questions past the limit are printed too.
    all: bool,
    /// What has no index, for want of which the change is not followed.
    unindexed: Option<&'h Unindexed>,
    /// Who uses its names; none beside answers, whose author was told.
    uses: Option<ToldUses>,
}

impl fmt::Display for AskedOfAuthor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.head.unread().fmt(f)?;
        self.head.kept.fmt(f)?;
        if let Some(unindexed) = self.unindexed {
            writeln!(f, "{unindexed}")?;
        }
        if let Some(followed) = &self.head.followed {
            followed.fmt(f)?;
        }
        if let Some(uses) = &self.uses {
            uses.fmt(f)?;
        }
        if self.questions.traces().is_some() {
            Unmarked(self).fmt(f)?;
        }
        MovedOn(self).fmt(f)?;
        let open = self.head.questions(|standing| *standing == Standing::Open);
        let (later, open): (Vec<_>, Vec<_>) = open
            .into_iter()
            .partition(|question| !self.all && self.head.is_later(question));
        let later = Later {
            task_id: self.task_id,
            pr: self.pr,
            names: later.iter().map(|question| &question.question).collect(),
        };
        if open.is_empty() {
            if !self.head.points.is_empty() {
                writeln!(f, "each question on {} is answered.", self.pr)?;
            }
            return later.fmt(f);
        }
        let of_calls = |question: &Question| question.set == SetName::calls();
        let of_lints = |question: &Question| question.set == SetName::lints();
        if let Some(calls) = self
            .questions
            .calls
            .as_ref()
            .filter(|_| open.iter().any(of_calls))
        {
            let example = &calls.example;
            writeln!(
                f,
                "{}\n\nExample, {} for {}:\n  {}\n  not: {}\n  {}\n",
                calls.author.trim(),
                example.question,
                example.call,
                example.good,
                example.bad,
                example.why
            )?;
        }
        if let Some(sets) = self
            .questions
            .sets
            .as_ref()
            .filter(|_| !open.iter().all(|one| of_calls(one) || one.set.is_found()))
        {
            writeln!(f, "{}\n", sets.author.trim())?;
        }
        if open.iter().any(of_lints) {
            writeln!(
                f,
                "A lint names places of this change. Mend each: at the next head it is gone, and nobody asks again. Where \
                 the code is right as it stands, `cannot` says why.\n"
            )?;
        }
        if open.iter().any(|question| question.set == SetName::kept()) {
            writeln!(
                f,
                "A check that this repository keeps names places of this change: each such check found a real fault once. Mend \
                 each place; where the code is right as it stands, `cannot` says why.\n"
            )?;
        }
        Texts {
            questions: self.questions,
            open: &open,
        }
        .fmt(f)?;
        let mut blanks: Vec<Blank<'_>> = Vec::new();
        for (number, (place, questions)) in (1..).zip(&self.head.points) {
            let mut names = Vec::new();
            for (question, _) in questions
                .iter()
                .filter(|(question, _)| open.contains(question))
            {
                names.push(question.question.to_string());
                match blanks.iter_mut().find(|blank| {
                    *blank.set == question.set && *blank.question == question.question
                }) {
                    Some(blank) => blank.place.push(number),
                    None => {
                        blanks.push(Blank::of(&question.set, number, &question.question))
                    }
                }
            }
            if names.is_empty() {
                continue;
            }
            writeln!(f, "{number}. {place}: {}", names.join(", "))?;
        }
        if blanks.iter().any(|blank| *blank.set == SetName::points()) {
            writeln!(
                f,
                "\nA point of the owner is answered with `shown` where it is built as he asked, with \
                 \"changed\": {{\"proposed\": \"<what is built in place of his words>\", \"why\": \"<why>\"}} in place of \
                 `shown`, or with \"in\": {{\"row\": \"<an open row that names its feature>\", \"why\": \"<why>\"}}; never \
                 with `cannot`."
            )?;
        }
        let blanks: Vec<String> = blanks
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<_, _>>()
            .map_err(|_| fmt::Error)?;
        writeln!(
            f,
            "\nAnswer with `co pr link {} {} --answers -` and this list. Where no line fits, `shown` takes a reason in \
             words, an entry each where the places differ, and \"mended\":\"<commit>\" where an answer led to one:\n\
             {{\"answers\": [\n{}\n]}}",
            self.task_id,
            self.pr,
            blanks.join(",\n")
        )?;
        later.fmt(f)
    }
}

/// The answers about bonds whose other side moved since, each with the entry of a new one; nothing for none.
struct MovedOn<'a, 'h>(&'a AskedOfAuthor<'h>);

impl fmt::Display for MovedOn<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let MovedOn(AskedOfAuthor {
            task_id, pr, head, ..
        }) = self;
        if head.moved.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "What you compared with has moved since. Where your answer no longer holds, `co pr link {task_id} {pr} \
             --answers -` takes a new one:"
        )?;
        let bonds = SetName::bonds();
        for moved in &head.moved {
            let blank = Blank::of(&bonds, moved.place, &moved.question);
            let blank = serde_json::to_string(&blank).map_err(|_| fmt::Error)?;
            writeln!(f, "{moved}: {blank}")?;
        }
        writeln!(f)
    }
}

/// The changed functions that callers reach, for their author to name those that got stricter; nothing once it did.
struct Unmarked<'a, 'h>(&'a AskedOfAuthor<'h>);

impl fmt::Display for Unmarked<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unmarked(AskedOfAuthor {
            task_id, pr, head, ..
        }) = self;
        let reached = head
            .followed
            .as_ref()
            .map_or(&[][..], |followed| &followed.reached);
        if head.marked || reached.is_empty() {
            return Ok(());
        }
        let reached: Vec<String> = reached
            .iter()
            .map(|Reached { name, entries }| format!("`{name}` ({entries})"))
            .collect();
        writeln!(
            f,
            "Which of these functions refuses more than before, or answers otherwise? The reviewers follow its callers. In \
             brackets: how many entry points lead to it.\n{}\n`co pr link {task_id} {pr} --answers -` takes \
             {{\"stricter\": [\"<name>\"]}}, with an empty list for none of them.\n",
            reached.join(", ")
        )
    }
}

/// The open questions past the limit, by their names; nothing for none.
struct Later<'h> {
    task_id: &'h str,
    pr: &'h PullRequestRef,
    names: IndexSet<&'h QuestionName>,
}

impl fmt::Display for Later<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.names.is_empty() {
            return Ok(());
        }
        let names: Vec<String> = self.names.iter().map(|name| name.to_string()).collect();
        writeln!(
            f,
            "{} more not asked: {}. `co pr link {} {} --all` prints them.",
            names.len(),
            names.join(", "),
            self.task_id,
            self.pr
        )
    }
}
