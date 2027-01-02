//! What is asked of the model about the texts, what is kept of its answers, and which text a near passage brings.

use std::error::Error;

use co_memory::{
    Ranked,
    Scored,
    described::{
        By,
        Descriptions,
        PROMPT,
        Passages,
        Text,
        TextKind,
    },
};
use jiff::civil::Date;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A note about `words`, for every member.
fn text(words: &str) -> Text {
    Text {
        id: format!("N-{words}"),
        kind: TextKind::Note,
        words: words.to_owned(),
        moments: Vec::new(),
        from: None,
        reach: "every member".to_owned(),
        until: "somebody ends it".to_owned(),
        kept_by: None,
        task: None,
        repositories: Vec::new(),
        says: None,
        file: None,
    }
}

/// The day on which the model is asked.
fn day() -> Outcome<Date> {
    Ok("2026-12-20".parse()?)
}

/// The model's line for the entry `n`, which matters while `when`.
fn line(n: usize, when: &str) -> String {
    format!(
        r#"{{"n":{n},"holds":"standing","known":"ours","work":"baking","when":["{when}"],"gist":"Heat it."}}"#
    )
}

/// A folder that keeps descriptions.
trait Keeps {
    /// Those in it, as the next start of the program reads them.
    fn descriptions(&self) -> Outcome<Descriptions>;
}

impl Keeps for TempDir {
    fn descriptions(&self) -> Outcome<Descriptions> {
        Ok(Descriptions::open(self.path().join(Descriptions::FILE))?)
    }
}

/// Breaks: put the texts of a task that stays with its members beside others; or ask about one wording twice.
#[test]
fn texts_with_other_readers_go_into_another_question() -> Outcome {
    let folder = tempfile::tempdir()?;
    let kept = Text {
        kept_by: Some("T-0007".parse()?),
        ..text("the secret dough")
    };
    let texts = [text("oven"), kept, text("oven"), text("flour")];
    let described = folder.descriptions()?;
    let inputs: Vec<String> = described
        .questions(&texts, day()?)
        .iter()
        .map(|question| question.input())
        .collect();
    assert_eq!(inputs.len(), 2, "{inputs:?}");
    for input in &inputs {
        let secret = input.contains("secret dough");
        assert_ne!(secret, input.contains("flour"), "{input}");
    }
    let asked = inputs.concat();
    assert_eq!(asked.matches("\noven\n").count(), 1, "{asked}");
    Ok(())
}

/// Breaks: keep no answer over a restart; take an answer for another text than its number says; or leave what is kept of a text that
/// is gone.
#[test]
fn a_description_stays_as_long_as_its_text() -> Outcome {
    let folder = tempfile::tempdir()?;
    let texts = [text("oven"), text("flour")];
    let mut described = folder.descriptions()?;
    let answer = [line(2, "Sifting flour"), line(1, "Heating an oven")].join("\n");
    described.answered(&described.questions(&texts, day()?)[0], &answer, day()?)?;

    let mut described = folder.descriptions()?;
    let when = |described: &Descriptions, text: &Text| {
        described.of(text).map(|known| known.when.clone())
    };
    assert_eq!(
        when(&described, &texts[0]),
        Some(vec!["Heating an oven".to_owned()])
    );
    assert_eq!(
        when(&described, &texts[1]),
        Some(vec!["Sifting flour".to_owned()])
    );
    assert_eq!(described.questions(&texts, day()?), []);

    described.forget_all_but(&texts[1..])?;
    let described = folder.descriptions()?;
    assert_eq!(when(&described, &texts[0]), None);
    assert_eq!(described.lacking(&texts), 1);
    Ok(())
}

/// Breaks: ask without end about a text that the model garbles; or ask about it beside others again.
#[test]
fn a_text_that_the_model_garbles_is_asked_about_three_times() -> Outcome {
    let folder = tempfile::tempdir()?;
    let texts = [text("oven"), text("flour")];
    let mut described = folder.descriptions()?;
    let first = line(1, "Heating an oven") + "\n{\"n\":2,\"holds\":\"maybe\"}";
    described.answered(&described.questions(&texts, day()?)[0], &first, day()?)?;
    for _ in 0..2 {
        let questions = described.questions(&texts, day()?);
        assert_eq!(questions.len(), 1);
        assert!(!questions[0].input().contains("oven"));
        described.answered(&questions[0], "I can't say.", day()?)?;
    }
    assert_eq!(folder.descriptions()?.questions(&texts, day()?), []);
    Ok(())
}

/// Breaks: ask before the others, or all day long, about a text whose question ran out of time; or never again on another day.
#[test]
fn a_text_whose_question_ran_out_of_time_waits_for_the_next_day() -> Outcome {
    let folder = tempfile::tempdir()?;
    let (day, next) = (day()?, "2026-12-21".parse()?);
    let slow = [text("oven")];
    let texts = [text("oven"), text("flour")];
    let mut described = folder.descriptions()?;
    described.timed_out(&described.questions(&slow, day)[0], day)?;
    let questions = described.questions(&texts, day);
    let first = questions.first().ok_or("a question")?;
    assert!(first.input().contains("flour"), "{}", first.input());
    for _ in 0..2 {
        described.timed_out(&described.questions(&slow, day)[0], day)?;
    }
    assert_eq!(described.questions(&slow, day), []);

    for _ in 0..3 {
        described.answered(&described.questions(&slow, next)[0], "Hm.", next)?;
    }
    assert_eq!(described.questions(&slow, next), [], "three tries a day");
    Ok(())
}

/// Breaks: throw away what an earlier prompt made before the new description is there; or never ask by the new prompt.
#[test]
fn a_description_by_an_earlier_prompt_serves_until_the_next() -> Outcome {
    let folder = tempfile::tempdir()?;
    let texts = [text("oven")];
    let mut described = folder.descriptions()?;
    described.answered(
        &described.questions(&texts, day()?)[0],
        &line(1, "Heating"),
        day()?,
    )?;
    let path = folder.path().join(Descriptions::FILE);
    let kept = std::fs::read_to_string(&path)?;
    let (before, version) = kept.split_once(r#""version":""#).ok_or("no version")?;
    let (_, after) = version.split_once('"').ok_or("no end")?;
    std::fs::write(&path, format!(r#"{before}"version":"0"{after}"#))?;

    let mut described = folder.descriptions()?;
    assert!(described.of(&texts[0]).is_some());
    let questions = described.questions(&texts, day()?);
    assert_eq!(questions.len(), 1, "{PROMPT}");
    described.answered(&questions[0], &line(1, "Baking bread"), day()?)?;
    let known = described.of(&texts[0]).ok_or("a description")?;
    assert_eq!(known.when, ["Baking bread"]);
    Ok(())
}

/// Breaks: leave out a text without a description; bring one text by two of its passages; or let a text that the member may not read
/// take a place; or count a passage that the caller left out.
#[test]
fn each_text_comes_once_by_its_nearest_passage() -> Outcome {
    let folder = tempfile::tempdir()?;
    let noted = Text {
        moments: vec!["How hot is it?".to_owned()],
        ..text("oven")
    };
    let texts = vec![noted, text("secret"), text("flour")];
    let mut described = folder.descriptions()?;
    described.answered(
        &described.questions(&texts[..1], day()?)[0],
        &line(1, "Heating an oven"),
        day()?,
    )?;
    let passages = Passages::of(texts, &described);
    let said: Vec<String> = passages
        .numbered()
        .into_iter()
        .map(|passage| passage.text)
        .collect();
    assert_eq!(
        said,
        [
            "Heating an oven",
            "How hot is it?",
            "oven",
            "secret",
            "flour"
        ]
    );
    let ranked = [3, 1, 0, 4, 2].map(|number| Scored { number, score: 0.5 });
    let ranked = Ranked(ranked.to_vec());
    let found = passages.best(&ranked, 2, |text| text.words != "secret");
    let found: Vec<(&str, By)> = found
        .iter()
        .map(|one| (one.text.words.as_str(), one.by))
        .collect();
    assert_eq!(found, [("oven", By::Moment), ("flour", By::Words)]);

    let own = passages.only(&[By::Words]).numbered();
    let own: Vec<&str> = own.iter().map(|passage| passage.text.as_str()).collect();
    assert_eq!(own, ["oven", "secret", "flour"]);
    Ok(())
}

/// By the words alone a text counts by all its passages together, and one that shares no word still has its place. Breaks: rank each
/// passage by itself; leave out what shares nothing; or put the later of two that share as much first.
#[test]
fn a_text_shares_words_by_all_its_passages() {
    let texts = [
        ("rye", vec!["Shutting the door"]),
        ("secret", vec!["Turning an oven off"]),
        ("flour", vec!["Heating an oven"]),
        ("oven", vec!["Baking at night", "Turning the oven off"]),
        ("salt", vec!["Counting loaves"]),
        ("undescribed", vec![]),
    ];
    let texts = texts.map(|(words, when)| {
        (text(words), when.into_iter().map(str::to_owned).collect())
    });
    let passages = Passages::beside(texts).only(&[By::Situation]);
    let found = passages.sharing("ovenOff --night", 9, |text| text.words != "secret");
    let found: Vec<&str> = found.iter().map(|one| one.text.words.as_str()).collect();
    assert_eq!(found, ["oven", "flour", "rye", "salt"]);
}
