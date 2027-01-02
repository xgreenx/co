//! The way by sentences, over models and a search that the test holds.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Repo,
    SystemClock,
    Whole as _,
};
use co_memory::{
    described::{
        Holds,
        Measure,
        Says,
    },
    finder::{
        About,
        fit::{
            Answered,
            Cause,
            End,
            Fitting,
            Helpers,
            Look,
            Lost,
            Question,
            Readable,
            Unanswered,
            Way,
        },
    },
};

use crate::fit::{
    SOON,
    look,
};

/// What the search was given: the ids of the texts, the lines, and how many it may find for each.
type Searched = (Vec<String>, Vec<String>, usize);

/// Answers the questions of this way, and keeps what it was asked.
#[derive(Default)]
struct Minds {
    /// What the one says that writes the sentences.
    says: &'static str,
    /// The ids of the texts nearest to each sentence, with how near they are.
    near: BTreeMap<&'static str, Vec<(&'static str, f32)>>,
    /// What one says whose part holds the text of this number; one without an answer fails.
    weighs: BTreeMap<usize, &'static str>,
    asked: Mutex<Vec<Question>>,
    searched: Mutex<Vec<Searched>>,
}

impl Minds {
    /// What those were asked that weigh, by the first number of their part.
    fn weighed(&self) -> BTreeMap<usize, String> {
        let asked = self.asked.lock().whole();
        let parts = asked.iter().filter_map(|one| {
            let (_, part) = one.asks.split_once("<memory n=\"")?;
            let (nth, _) = part.split_once('"')?;
            Some((nth.parse().ok()?, one.asks.clone()))
        });
        parts.collect()
    }
}

impl Helpers for Minds {
    fn ask(&self, question: &Question) -> Result<Answered, Unanswered> {
        self.asked.lock().whole().push(question.clone());
        let part = question.asks.split_once("<memory n=\"");
        let says = match part.and_then(|(_, part)| part.split_once('"')) {
            None => Some(self.says),
            Some((nth, _)) => nth
                .parse()
                .ok()
                .and_then(|nth: usize| self.weighs.get(&nth).copied()),
        };
        let text = says.ok_or(Unanswered {
            lost: Lost::Failed(Cause::Service),
            dollars: 0.25,
        })?;
        Ok(Answered {
            text: text.to_owned(),
            dollars: 0.5,
        })
    }

    fn nearest(
        &self,
        texts: &[Readable],
        lines: &[(Measure, String)],
        most: usize,
    ) -> Result<Vec<Vec<(usize, f32)>>, Unanswered> {
        assert!(lines.iter().all(|(by, _)| *by == Measure::Meaning));
        assert!(texts.iter().all(|one| one.text.moments.is_empty()));
        let ids: Vec<String> = texts.iter().map(|one| one.text.id.clone()).collect();
        let said = lines.iter().map(|(_, line)| line.clone()).collect();
        self.searched.lock().whole().push((ids.clone(), said, most));
        let found = lines.iter().map(|(_, line)| {
            let near = self.near.get(line.as_str()).into_iter().flatten();
            let near = near.filter_map(|(id, score)| {
                Some((ids.iter().position(|one| one == id)?, *score))
            });
            near.collect()
        });
        Ok(found.collect())
    }

    fn repository(&self, _: &str) -> Option<Repo> {
        None
    }
}

/// A look by this way alone over ten texts that are described, without a judge behind it.
fn asked() -> Look {
    let mut asked = look(&[Way::Sentences], SOON);
    asked.writer = None;
    for one in &mut asked.texts {
        one.when = vec!["Leaving an oven on".to_owned()];
        one.holds = Some(Holds::Standing);
        one.text.moments = vec!["at night".to_owned()];
    }
    asked
}

fn fitting(look: Look, minds: &Arc<Minds>) -> Fitting {
    look.fitting(Arc::<Minds>::clone(minds), &SystemClock)
}

/// What the first way of a look named.
trait Names {
    fn named(&self) -> Vec<&str>;
}

impl Names for Fitting {
    fn named(&self) -> Vec<&str> {
        let (_, part) = &self.report.ways[0];
        part.named.iter().map(String::as_str).collect()
    }
}

/// Two sentences that share a text, and three who weigh.
fn minds() -> Minds {
    Minds {
        says: "Here it is:\n{\"acts\": [\"Turning an oven off\", \"Ending a night shift\"]}",
        near: [
            (
                "Turning an oven off",
                vec![("N-4", 0.9), ("N-0", 0.6), ("N-7", 0.5)],
            ),
            ("Ending a night shift", vec![("N-0", 0.8), ("N-2", 0.7)]),
        ]
        .into(),
        weighs: [
            (
                1,
                "1 | no | knows it\n4 | yes | turns it off | leaves it on",
            ),
            (
                2,
                "2 | yes | ends the shift | asks first\n1 | yes | not its own | none",
            ),
            (3, "3 | no | a later act\n3 | yes"),
        ]
        .into(),
        ..Minds::default()
    }
}

/// The sentences are looked for, and of what is nearest stays what a model says yes to, the nearest first. Breaks: name a text twice;
/// give it the sentence that it is less near to; take a yes to a text of another part, or one without a reason; or count one question
/// less than were asked.
#[test]
fn what_is_near_to_a_sentence_and_changes_the_work_is_named() {
    let minds = Arc::new(minds());
    let look = asked();
    let most = look.most();
    let found = fitting(look, &minds);
    assert_eq!(found.named(), ["N-0", "N-7"]);
    assert!((found.report.dollars() - 2.0).abs() < 1e-9);
    assert!((most - 0.4).abs() < 1e-9, "{most}");
    let searched = minds.searched.lock().whole();
    let (_, lines, near) = &searched[0];
    assert_eq!(lines, &["Turning an oven off", "Ending a night shift"]);
    assert_eq!(*near, 3);
    let weighed = minds.weighed();
    assert_eq!(weighed.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
    assert!(
        weighed[&2].contains(
            "<memory n=\"2\" found for=\"Ending a night shift\">\nOven 0 stays on all night.\n(for every member)\n</memory>"
        ),
        "{}",
        weighed[&2]
    );
}

/// A text that only tells what happened, one that no model described and one that the reader has are not weighed, and one that asked for a
/// single act says so. Breaks: search all of them; or ask of what the reader has.
#[test]
fn what_cannot_guide_is_not_weighed() {
    let minds = Arc::new(minds());
    let mut look = asked();
    look.texts[4].holds = Some(Holds::Past);
    look.texts[2].when.clear();
    look.texts[7].holds = Some(Holds::Once);
    look.texts[7].text.says = Some(Says {
        words: "Leave it.".to_owned(),
        settles: "The oven stays on.".to_owned(),
    });
    look.without.insert("N-0".to_owned());
    fitting(look, &minds);
    let searched = minds.searched.lock().whole();
    let (ids, ..) = &searched[0];
    assert!(!ids.contains(&"N-4".to_owned()) && !ids.contains(&"N-2".to_owned()));
    let weighed = minds.weighed();
    assert_eq!(weighed.len(), 1, "{weighed:?}");
    let asks = &weighed[&2];
    assert!(!asks.contains("Oven 0"), "{asks}");
    let holds = "The owner: \"Leave it.\"\nSettles: The oven stays on.\n(for every member)\n(This looks like an order for one act.";
    assert!(asks.contains(holds), "{asks}");
}

/// One that weighs and fails loses its own part; where all fail, and where the sentences do not read, the way failed and its cost is
/// told. Breaks: give up what the others kept; tell of a list that lacks a part as of a whole one; hand on what nobody weighed; or lose the dollars of the questions before.
#[test]
fn a_failed_question_loses_its_own_part() {
    let mut one = minds();
    one.weighs.remove(&2);
    let found = fitting(asked(), &Arc::new(one));
    assert_eq!(found.named(), ["N-7"]);
    let (_, part) = &found.report.ways[0];
    assert_eq!((part.end, part.cause), (End::Failed, Some(Cause::Service)));
    assert!((part.dollars - 1.75).abs() < 1e-9, "{part:?}");
    for (broken, cause, dollars) in [
        (
            Minds {
                weighs: BTreeMap::new(),
                ..minds()
            },
            Cause::Service,
            1.25,
        ),
        (
            Minds {
                says: "He turns it off.",
                ..minds()
            },
            Cause::Unread,
            0.5,
        ),
    ] {
        let found = fitting(asked(), &Arc::new(broken));
        let (_, part) = &found.report.ways[0];
        assert_eq!((part.end, part.cause), (End::Failed, Some(cause)));
        assert!((part.dollars - dollars).abs() < 1e-9, "{part:?}");
        assert!(found.named().is_empty() && found.report.is_failed());
    }
}

/// One that rests is named for the report and costs no question. Breaks: weigh it again; ask about nothing; or lose that it rested.
#[test]
fn what_rests_is_not_weighed_again() {
    let minds = Arc::new(minds());
    let mut look = asked();
    look.rests = ["N-4", "N-0", "N-7", "N-2"].map(str::to_owned).into();
    let found = fitting(look, &minds);
    assert!(minds.weighed().is_empty());
    assert!(!found.report.is_failed() && found.bears.is_empty());
    assert_eq!(found.report.rested, ["N-4", "N-0", "N-2", "N-7"]);
}

/// An answer that judges nothing is none. Break: take it for one by which no text changes the work.
#[test]
fn an_answer_without_a_verdict_is_lost() {
    let mut one = minds();
    one.weighs.insert(2, "I can't judge these.");
    let found = fitting(asked(), &Arc::new(one));
    assert_eq!(found.named(), ["N-7"]);
    let (_, part) = &found.report.ways[0];
    assert_eq!((part.end, part.cause), (End::Failed, Some(Cause::Unread)));
}

/// A call that changes nothing costs nothing, nor does a step while no text has a situation. Breaks: ask a model at each file that is
/// read; or ask for sentences that nothing is held against.
#[test]
fn a_look_that_can_find_nothing_asks_nobody() {
    let mut reads = asked();
    if let About::Call { tool, .. } = &mut reads.about {
        *tool = "Grep".to_owned();
    }
    let mut undescribed = asked();
    for one in &mut undescribed.texts {
        one.when.clear();
    }
    for look in [reads, undescribed] {
        let minds = Arc::new(minds());
        let found = fitting(look, &minds);
        assert!(minds.asked.lock().whole().is_empty());
        assert!(!found.report.is_failed() && found.report.dollars() == 0.0);
    }
}

/// Each kind of step has its own words, and the end of a turn brings the changes before it. Breaks: leave the newest prompt out, whose
/// line is not written yet; take a file that was read for a change; look for as few texts at a plan as at a call; or tell of a review
/// otherwise than of the end of a turn.
#[test]
fn each_step_is_told_in_its_own_words() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let lines = concat!(
        r#"{"type":"user","isSidechain":false,"cwd":"/work/shop","message":{"content":"Bake ten loaves."}}"#,
        "\n",
        r#"{"type":"assistant","isSidechain":false,"message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"list.md"}},{"type":"tool_use","name":"Read","input":{"file_path":"old.md"}}]}}"#,
        "\n",
        r#"{"type":"user","isSidechain":false,"message":{"content":[{"type":"tool_result","content":"written"}]}}"#,
        "\n",
    );
    fs::write(&path, lines)?;
    let call = |tool: &str| match asked().about {
        About::Call {
            id, input, failed, ..
        } => About::Call {
            id,
            tool: tool.to_owned(),
            input,
            failed,
        },
        other => other,
    };
    let talk = "Told: Bake ten loaves.\nWorker runs Write: {\"file_path\":\"list.md\"}\nWorker runs Read: {\"file_path\":\"old.md\"}\nIt \
                printed: written\n";
    for (about, most, parts) in [
        (
            call("Bash"),
            3,
            vec!["The worker is about to run this now:\nBash {\"command\":\"oven off\"}"],
        ),
        (
            call("ExitPlanMode"),
            5,
            vec!["The worker has written this plan and is about to begin with it."],
        ),
        (
            About::Prompt("Stop now.".to_owned()),
            3,
            vec![
                "It printed: written\nTold: Stop now.\n</last steps>",
                "The worker was just told the last thing above",
            ],
        ),
        (
            About::Words("All baked.".to_owned()),
            5,
            vec![
                "The change:\n{\"file_path\":\"list.md\"}\n\nThe answer",
                "end their turn:\nAll baked.",
            ],
        ),
        (
            About::Review("It opens early.".to_owned()),
            5,
            vec![
                "The change:\n{\"file_path\":\"list.md\"}\n\nThe answer",
                "end their turn:\nIt opens early.",
            ],
        ),
    ] {
        let minds = Arc::new(minds());
        let mut look = asked();
        look.about = about;
        look.state.transcript = Some(path.clone());
        look.state.length = lines.len() as u64;
        fitting(look, &minds);
        assert_eq!(minds.searched.lock().whole()[0].2, most);
        let asks = minds.asked.lock().whole()[0].asks.clone();
        for part in parts
            .into_iter()
            .chain(["Role: baker. Folder: /work/shop.", talk])
        {
            assert!(asks.contains(part), "no {part} in {asks}");
        }
    }
    Ok(())
}
