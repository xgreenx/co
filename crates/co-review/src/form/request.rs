//! The form of a request: what its author still says before it goes to its reviewers. `co pr hand <link>` writes it and hands
//! it in.

use std::{
    collections::BTreeMap,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    AnsweredPoint,
    ChangeName,
    Decision,
    PullRequestRef,
    Refusal,
    Sha,
    TaskId,
};
use co_messages::messages::record::{
    ByItself,
    What,
};
use co_store::{
    store::Store,
    task::{
        Tasks as _,
        Voice,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use super::{
    Check,
    Entries,
    Entry as _,
    FOLDER,
    Filled,
    Form,
    FormError,
    Gaps,
    Known,
    Moved,
    ToAnswer,
    WrongFields,
    raw,
};
use crate::{
    answered,
    answers::{
        AuthorPut,
        Entry,
        GivenAnswers,
        SetName,
        ToAuthor,
    },
    company::{
        Company,
        CompanyError,
    },
    findings::{
        Findings,
        Prior,
    },
    look::LookWords,
    outside::QuestionName,
};

/// The form of one pull request at one head.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RequestForm {
    /// The request.
    pub request: PullRequestRef,
    /// The task that it is for.
    pub task: TaskId,
    /// The commit that it asks to be reviewed.
    pub head: Sha,
    /// A clone of its repository that holds the head; none where it is the folder that hands the form in.
    #[serde(default)]
    pub clone: Option<PathBuf>,
    /// The text to give it; none keeps the one that it has on GitHub, and so does a form whose text was written there.
    #[serde(default)]
    text: Option<String>,
    rows: Vec<Box<RawValue>>,
    /// How its author builds a point of the owner that a row asks for, as `co pr link --point` takes it.
    #[serde(default)]
    points: Vec<Box<RawValue>>,
    /// The changed functions that callers reach.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reached: Vec<String>,
    /// Those of them that refuse more than before or answer otherwise, which its author names.
    stricter: Option<Vec<String>>,
    #[serde(default)]
    answers: Vec<Box<RawValue>>,
    /// The checks that the merge asks an approve of its author's role for.
    #[serde(default)]
    checks: Vec<Box<RawValue>>,
    /// Why the company does not merge it, where a check of an approve did not pass.
    #[serde(default)]
    critical: Option<String>,
    /// Its author's own review.
    review: Entries,
    merge: Box<RawValue>,
    /// The mark of the review that was handed in at this head, which `co` writes: one that its author changed since has
    /// another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handed: Option<String>,
    /// The mark of how to see each row live as the task last had it, which `co` writes too. A mark holds no word of the form,
    /// which an edit of the whole file would change with it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    looks_said: BTreeMap<String, String>,
}

/// A row that the request is for.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FormRow {
    row: String,
    /// The command to run, or where to look, to see the row work once it is live; left out where nobody asks or
    /// another request says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<String>,
    /// What that has to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shows: Option<String>,
}

impl FormRow {
    /// The mark of how to see it live.
    fn mark(&self) -> String {
        let text = |said: &Option<String>| said.clone().unwrap_or_default();
        let said = format!("{}\n{}", text(&self.look), text(&self.shows));
        hex::encode(Sha256::digest(said))
    }

    /// Whether it says nothing of how to see it live.
    fn is_blank(&self) -> bool {
        let mut texts = [&self.look, &self.shows].into_iter().flatten();
        texts.all(|text| text.trim().is_empty())
    }
}

/// A question on the change with its author's answer: one of the fields after `asks`.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AuthorAnswer {
    set: SetName,
    place: usize,
    question: QuestionName,
    asks: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cannot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compared: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changed: Option<Box<RawValue>>,
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    elsewhere: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mended: Option<String>,
}

/// What its author says of the merge.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FormMerge {
    /// What gets better and for whom, in one sentence.
    what: String,
    /// Whether nothing else has to happen before the merge but those of `after`; false where a person merges it.
    by_itself: Option<bool>,
    /// The requests that merge first.
    #[serde(default)]
    after: Vec<PullRequestRef>,
    /// The test runs that the merge asks for.
    #[serde(default)]
    runs: Vec<FormRun>,
}

/// A test run that the merge asks for.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FormRun {
    run: String,
    /// How it ended, or why it was left out.
    said: String,
}

/// A form that its author filled in.
#[derive(Debug)]
pub struct Request {
    /// The text to give the request; none keeps the one it has.
    pub text: Option<String>,
    /// The rows it is for.
    pub rows: Vec<String>,
    /// How to see those of them live that no other request tells of.
    pub looks: Vec<(String, LookWords)>,
    /// The points of the owner that the rows build.
    pub points: Vec<AnsweredPoint>,
    /// The answers to the questions on the change; none where no question is open.
    pub answers: Option<Answers>,
    /// Its author's own review.
    pub review: Filled,
    /// What the merge line says.
    pub merge: ToMerge,
}

/// A form with gaps.
#[derive(Debug, Error)]
#[error("{wrong}")]
pub struct Unfilled {
    /// Each gap.
    wrong: WrongFields,
    /// The points of the owner that it speaks of.
    pub points: Vec<AnsweredPoint>,
    /// The answers that read.
    pub answers: Option<Answers>,
}

/// The answers of a form.
#[derive(Debug)]
pub struct Answers {
    /// Them, read.
    pub given: GivenAnswers,
    /// Them as `co pr link --answers` reads them.
    pub text: String,
}

/// A merge line before it is sent.
#[derive(Debug)]
pub struct ToMerge {
    /// What the merge is good for, and how each test run ended.
    pub text: String,
    /// What merges first, where the request merges by itself; none where a person merges it.
    pub by_itself: Option<ByItself>,
}

/// The document that `co pr link --answers` reads.
#[derive(Serialize)]
struct AnswersFile<'a> {
    answers: &'a [Box<RawValue>],
    #[serde(skip_serializing_if = "Option::is_none")]
    stricter: Option<&'a [String]>,
}

/// What a request's form is written for.
#[derive(Debug)]
pub struct RequestAt<'r> {
    /// The request.
    pub request: &'r PullRequestRef,
    /// Its head.
    pub head: &'r Sha,
    /// The paths that it changes there.
    pub files: &'r [String],
    /// Whether it has a text on GitHub.
    pub has_text: bool,
    /// The task and the rows of its plan that it is for.
    pub rows: (&'r TaskId, &'r [String]),
}

impl AuthorAnswer {
    /// `put` with an empty answer in the field that its set takes.
    fn blank(put: &AuthorPut) -> AuthorAnswer {
        let set = &put.set;
        let empty = |fits: bool| fits.then(String::new);
        let (lint, bond) = (*set == SetName::lints(), *set == SetName::bonds());
        AuthorAnswer {
            set: set.clone(),
            place: put.place,
            question: put.question.clone(),
            asks: put.asks.clone(),
            shown: empty(!lint && !bond),
            cannot: empty(lint),
            compared: empty(bond),
            changed: None,
            elsewhere: None,
            mended: None,
        }
    }

    /// It without its empty fields.
    fn said(self) -> AuthorAnswer {
        let told = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        AuthorAnswer {
            shown: told(self.shown),
            cannot: told(self.cannot),
            compared: told(self.compared),
            mended: told(self.mended),
            ..self
        }
    }

    /// Whether `shown` takes a reason in words too: a lint's find is answered in `cannot`, the other side of a bond in
    /// `compared`, and a point of the owner by a line or by what is built in its place.
    fn shown_fits(&self) -> bool {
        ![SetName::lints(), SetName::bonds(), SetName::points()].contains(&self.set)
    }

    /// Whether its author has yet to answer.
    fn is_blank(&self) -> bool {
        let texts = [&self.shown, &self.cannot, &self.compared];
        texts.into_iter().all(Option::is_none)
            && self.changed.is_none()
            && self.elsewhere.is_none()
    }

    /// What `old`, which its author said, still answers after `moved`, none where both are of one head; else this blank one.
    fn or_kept(self, old: &[AuthorAnswer], moved: Option<&Moved>) -> AuthorAnswer {
        let touches = |text: &str| moved.is_some_and(|moved| moved.touches(text));
        let same = old.iter().find(|one| {
            (&one.set, &one.question, &one.asks)
                == (&self.set, &self.question, &self.asks)
        });
        let stands = same.filter(|one| {
            let mut names = [&one.shown, &one.cannot, &one.compared]
                .into_iter()
                .flatten();
            !names.any(|text| touches(text)) && !touches(&one.asks)
        });
        match stands {
            Some(one) => AuthorAnswer {
                shown: one.shown.clone(),
                cannot: one.cannot.clone(),
                compared: one.compared.clone(),
                changed: one.changed.clone(),
                elsewhere: one.elsewhere.clone(),
                mended: one.mended.clone(),
                ..self
            },
            None => self,
        }
    }
}

impl Form for RequestForm {
    fn request(&self) -> &PullRequestRef {
        &self.request
    }
}

impl RequestForm {
    /// Where the member whose work folder is `folder` has the form of its `request`.
    pub fn path(folder: &Path, request: &PullRequestRef) -> PathBuf {
        let repo = request.repo.as_str().replace('/', "-");
        folder
            .join(FOLDER)
            .join(format!("request-{repo}-{}.json", request.number))
    }

    /// The rows that it is for.
    pub fn rows(&self) -> Vec<String> {
        let rows = self.rows.iter().filter_map(|row| row.says::<FormRow>());
        rows.map(|row| row.row).collect()
    }

    /// Forgets the text that GitHub has now: whoever edits it there has the last word.
    pub fn text_is_written(&mut self) {
        self.text = None;
    }

    /// The mark of its author's review as the form has it, whatever white space stands between. An earlier finding that it
    /// leaves open says nothing new.
    fn review_mark(&self) -> Result<String, FormError> {
        let mut review = self.review.clone();
        review
            .prior
            .retain(|raw| raw.says::<Prior>().is_some_and(|prior| prior.ends()));
        let said = (&self.checks, &self.critical, &review);
        let mut text = serde_json::to_string(&said).map_err(FormError::Unwritten)?;
        text.retain(|one| !one.is_whitespace());
        Ok(hex::encode(Sha256::digest(text)))
    }

    /// Takes its author's review for handed in.
    pub fn review_is_handed_in(&mut self) -> Result<(), FormError> {
        self.handed = Some(self.review_mark()?);
        Ok(())
    }

    /// Whether its author changed the review since it was handed in at this head.
    pub fn review_changed(&self) -> Result<bool, FormError> {
        let mark = self.review_mark()?;
        Ok(self.handed.as_ref().is_some_and(|handed| *handed != mark))
    }

    /// Takes how to see its rows live for said.
    pub fn looks_are_said(&mut self) {
        let rows = self.rows.iter().filter_map(|row| row.says::<FormRow>());
        self.looks_said = rows.map(|row| (row.row.clone(), row.mark())).collect();
    }

    /// This form, which nobody filled in, with what `old` holds and still stands after `moved`; none where both are of one
    /// head. The author's decision, what they read, the checks and the test runs are asked again at another head.
    pub fn keeping(
        self,
        old: RequestForm,
        moved: Option<&Moved>,
    ) -> Result<RequestForm, FormError> {
        let changed = old.review_changed()?;
        let handed = old.handed.clone().filter(|_| moved.is_none());
        // Of a row whose words its author left as they were, or left out, the task has the newest.
        let mut rows: Vec<FormRow> =
            old.rows.iter().filter_map(|row| row.says()).collect();
        rows.retain(|row| {
            !row.is_blank() && old.looks_said.get(&row.row) != Some(&row.mark())
        });
        let rows = self.rows.into_iter().map(|raw| {
            let Some(blank) = raw.says::<FormRow>() else {
                return Ok(raw);
            };
            let said = rows.iter().find(|row| row.row == blank.row);
            let kept = |now: Option<String>, was: Option<&String>| {
                now.map(|now| was.cloned().unwrap_or(now))
            };
            to_raw_value(&FormRow {
                look: kept(blank.look, said.and_then(|said| said.look.as_ref())),
                shows: kept(blank.shows, said.and_then(|said| said.shows.as_ref())),
                row: blank.row,
            })
        });
        let answered: Vec<AuthorAnswer> =
            old.answers.iter().filter_map(|one| one.says()).collect();
        let answers =
            self.answers
                .into_iter()
                .map(|raw| match raw.says::<AuthorAnswer>() {
                    Some(blank) => to_raw_value(&blank.or_kept(&answered, moved)),
                    None => Ok(raw),
                });
        let merge = match (
            old.merge.says::<FormMerge>(),
            self.merge.says::<FormMerge>(),
        ) {
            (Some(was), Some(now)) => {
                let runs = now.runs.into_iter().map(|one| {
                    let same = was.runs.iter().filter(|_| moved.is_none());
                    let mut same = same.filter(|said| said.run == one.run);
                    FormRun {
                        said: same.next().map_or(one.said, |said| said.said.clone()),
                        run: one.run,
                    }
                });
                to_raw_value(&FormMerge {
                    runs: runs.collect(),
                    ..was
                })
            }
            // What does not read stays, and is named with the other gaps.
            _ => Ok(old.merge),
        };
        let written = || {
            let review = self
                .review
                .keeping(old.review, &ToAnswer::default(), moved)?;
            let checks = match moved {
                None => Check::kept(self.checks, &old.checks),
                Some(_) => self.checks,
            };
            Ok::<_, serde_json::Error>(RequestForm {
                clone: old.clone.or(self.clone),
                text: old.text.or(self.text),
                rows: rows.collect::<Result<_, _>>()?,
                points: old.points,
                stricter: old.stricter.filter(|_| old.reached == self.reached),
                reached: self.reached,
                answers: answers.collect::<Result<_, _>>()?,
                checks,
                critical: old.critical,
                review,
                merge: merge?,
                request: self.request,
                task: self.task,
                head: self.head,
                handed,
                looks_said: self.looks_said,
            })
        };
        let mut form = written().map_err(FormError::Unwritten)?;
        // What `co` itself asks anew or no more is no change of its author's.
        if form.handed.is_some() && !changed {
            form.review_is_handed_in()?;
        }
        Ok(form)
    }

    /// What its author filled in; one with gaps names each, and gives what can be checked beside them.
    pub fn filled(&self) -> Result<Request, Unfilled> {
        let mut gaps = Gaps::of("the form");
        if self
            .text
            .as_ref()
            .is_some_and(|text| text.trim().is_empty())
        {
            gaps.empty(".text", "what the request does and why");
        }
        let (rows, looks) = self.looks(&mut gaps);
        let points: Vec<AnsweredPoint> = self.points(&mut gaps);
        if self.stricter.is_none() && !self.reached.is_empty() {
            gaps.empty(
                ".stricter",
                "those of `reached` that refuse more than before or answer otherwise, or []",
            );
        }
        let answers = self.answered(&mut gaps);
        let mut own = Gaps::of("the form's review");
        let review =
            Filled::of(&mut own, (&self.checks, &[]), &self.critical, &self.review);
        if self.review.components.is_empty() {
            own.empty(
                ".components",
                "each component that the change can affect, with `why` it holds and the `path:line` in `shown`",
            );
        }
        if let Some(Decision::Changes) = self.review.decision() {
            own.wrong(
                ".decision",
                "a request is handed in by its author's approve",
            );
        }
        gaps.join(own);
        let merge = self.to_merge(&mut gaps);
        match gaps.none_in(review.zip(merge)) {
            Ok((review, merge)) => Ok(Request {
                text: self.text.clone(),
                rows,
                looks,
                points,
                answers,
                review,
                merge,
            }),
            Err(wrong) => Err(Unfilled {
                wrong,
                points,
                answers,
            }),
        }
    }

    /// Its rows, and how to see each of which that is asked.
    fn looks(&self, gaps: &mut Gaps) -> (Vec<String>, Vec<(String, LookWords)>) {
        let (mut rows, mut looks) = (Vec::new(), Vec::new());
        for (at, raw) in self.rows.iter().enumerate() {
            let at = format!(".rows[{at}]");
            let Some(FormRow { row, look, shows }) = gaps.one(&at, raw) else {
                continue;
            };
            rows.push(row.clone());
            if look.is_none() && shows.is_none() {
                continue;
            }
            let mut line = |name: &str, text: Option<String>| {
                let text = text.unwrap_or_default();
                let read = text.parse();
                read.map_err(|why| gaps.wrong(&format!("{at}.{name}"), why))
                    .ok()
            };
            let words = (line("look", look), line("shows", shows));
            if let (Some(how), Some(shows)) = words {
                looks.push((row, LookWords { how, shows }));
            }
        }
        (rows, looks)
    }

    fn points(&self, gaps: &mut Gaps) -> Vec<AnsweredPoint> {
        let points = self.points.iter().enumerate();
        let points = points.filter_map(|(at, raw)| {
            let at = format!(".points[{at}]");
            let said: String = gaps.one(&at, raw)?;
            said.parse().map_err(|why| gaps.wrong(&at, why)).ok()
        });
        points.collect()
    }

    fn answered(&self, gaps: &mut Gaps) -> Option<Answers> {
        let mut entries = Vec::new();
        for (at, raw) in self.answers.iter().enumerate() {
            let at = format!(".answers[{at}]");
            let Some(said) = gaps.one::<AuthorAnswer>(&at, raw) else {
                continue;
            };
            let said = said.said();
            if said.is_blank() {
                gaps.empty(&at, match said.shown_fits() {
                    true => {
                        "answer it in `shown`: one `file:line`, or a reason in words where no line fits"
                    }
                    false => "answer it in the field that is empty",
                });
                continue;
            }
            match to_raw_value(&said) {
                Ok(said) if gaps.one::<Entry>(&at, &said).is_some() => entries.push(said),
                Ok(_) => {}
                Err(why) => gaps.wrong(&at, why),
            }
        }
        let stricter = self
            .stricter
            .as_deref()
            .filter(|_| !self.reached.is_empty());
        if entries.is_empty() && stricter.is_none() {
            return None;
        }
        let file = AnswersFile {
            answers: &entries,
            stricter,
        };
        let text = serde_json::to_string(&file)
            .map_err(|why| gaps.wrong(".answers", why))
            .ok()?;
        let given = text
            .parse()
            .map_err(|why| gaps.wrong(".stricter", why))
            .ok()?;
        Some(Answers { given, text })
    }

    fn to_merge(&self, gaps: &mut Gaps) -> Option<ToMerge> {
        let merge: FormMerge = gaps.one(".merge", &self.merge)?;
        let what = format!("{} {}", What::OPENS, merge.what.trim());
        if What::said(&what).is_none() {
            gaps.empty(
                ".merge.what",
                "what gets better and for whom, in one sentence",
            );
        }
        for (at, run) in merge.runs.iter().enumerate() {
            if run.said.trim().is_empty() {
                let at = format!(".merge.runs[{at}].said");
                gaps.empty(&at, "how it ended, or why it was left out");
            }
        }
        if merge.after.contains(&self.request) {
            gaps.wrong(".merge.after", "a request can't wait for its own merge");
        }
        match merge.by_itself {
            None => gaps.empty(
                ".merge.by_itself",
                "true, or false where a person merges it",
            ),
            Some(false) if !merge.after.is_empty() => gaps.wrong(
                ".merge.after",
                "only a request that merges by itself waits for others",
            ),
            Some(_) => {}
        }
        let runs = merge.runs.iter();
        let runs = runs.map(|run| format!("\n- `{}`: {}", run.run, run.said.trim()));
        Some(ToMerge {
            text: format!("{what}\n{}\n", runs.collect::<String>()),
            by_itself: merge
                .by_itself
                .filter(|by_itself| *by_itself)
                .map(|_| ByItself { after: merge.after }),
        })
    }
}

impl Company<'_, Store> {
    /// The form of the request at `at`, which `asked` tells what its author has yet to answer, with nothing filled in. Refused to
    /// a session that has no part in the task.
    pub fn request_form(
        &self,
        at: &RequestAt<'_>,
        asked: &ToAuthor,
    ) -> Result<RequestForm, CompanyError> {
        let RequestAt {
            request,
            head,
            files,
            has_text,
            rows: (id, rows),
        } = *at;
        let task = self.store.load(id.as_str())?;
        let role = self.member(&task, &[])?;
        let plan = self.store.plan(id.as_str())?;
        let merge = &self.config.approvals.merge;
        let member = task.member_id(&self.session.id);
        let known = Known {
            to_answer: &ToAnswer::default(),
            to_judge: &[],
            own: &task.prior(request, Voice::work(member), &role.into()),
            theirs: &[],
            back: &[],
            checks: merge.asked_of(&request.repo, role, files),
        };
        let change = ChangeName::from(request.clone());
        let rows = rows.iter().map(|row| {
            let builds = plan.open_row(row).and_then(|row| row.builds());
            // What was said with this request is its form's to change, and with another one that one's.
            let said = task.look_of(row);
            let own = said.filter(|look| *look.url.of(&task).first() == change);
            let asks = builds != Some(false) && (said.is_none() || own.is_some());
            let line =
                |text: Option<&String>| asks.then(|| text.cloned().unwrap_or_default());
            FormRow {
                row: row.clone(),
                look: line(own.map(|look| &look.how)),
                shows: line(own.map(|look| &look.shows)),
            }
        });
        let paths: Vec<&str> = files.iter().map(String::as_str).collect();
        let runs = merge.unnamed_runs(&request.repo, &paths, "");
        let runs = runs.into_iter().map(|run| FormRun {
            run,
            said: String::new(),
        });
        let faults = task.faults_to_answer(&change);
        let faults = faults
            .iter()
            .map(|one| answered::ToAnswer::of(&task, &change, one));
        let written = || {
            let mut form = RequestForm {
                request: request.clone(),
                task: id.clone(),
                head: head.clone(),
                clone: None,
                text: (!has_text).then(String::new),
                rows: raw(rows)?,
                points: Vec::new(),
                reached: asked.reached.clone(),
                stricter: None,
                answers: raw(asked.answers.iter().map(AuthorAnswer::blank))?,
                checks: known.checks()?,
                critical: None,
                review: Entries {
                    answered: raw(faults)?,
                    ..known.review()?
                },
                merge: to_raw_value(&FormMerge {
                    what: String::new(),
                    by_itself: None,
                    after: Vec::new(),
                    runs: runs.collect(),
                })?,
                handed: None,
                looks_said: BTreeMap::new(),
            };
            form.looks_are_said();
            Ok::<_, serde_json::Error>(form)
        };
        Ok(written().map_err(Refusal::of)?)
    }

    /// Refused where the author's `review` of the request at `at` can't be recorded on its change.
    pub fn may_review(
        &self,
        at: &RequestAt<'_>,
        review: &Findings,
    ) -> Result<(), CompanyError> {
        let task = self.store.load(at.rows.0.as_str())?;
        let role = self.member(&task, &[])?;
        let member = task.member_id(&self.session.id);
        let before = task.prior(at.request, Voice::work(member), &role.into());
        Ok(review.refusal(at.files, &before).map_or(Ok(()), Err)?)
    }

    /// Refused where one of `texts` holds a credential.
    pub fn may_say<'t>(
        &self,
        texts: impl IntoIterator<Item = &'t str>,
    ) -> Result<(), Refusal> {
        texts.into_iter().try_for_each(|text| self.clean(text))
    }
}

impl Request {
    /// Each text that it would write.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let looks = self.looks.iter();
        let looks =
            looks.flat_map(|(_, words)| [words.how.as_ref(), words.shows.as_ref()]);
        let text = self.text.as_deref();
        text.into_iter()
            .chain([self.merge.text.as_str()])
            .chain(looks)
    }
}
