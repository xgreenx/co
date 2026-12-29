//! The gripes log: a gripe named again counts up, the near ones, the order by cost, and where each stands.

use std::error::Error;

use co_core::{
    Approvals,
    At,
    Build,
    Config,
    Refusal,
};
use co_ledger::{
    Gripes,
    LogError,
    Signature,
    gripes::{
        End,
        Gripe,
        GripeError,
        GripeId,
        Line,
        Mend,
        Minutes,
        Named,
        Naming,
        Standing,
        Which,
    },
};
use co_store::{
    log::LogRow as _,
    order::Subtask,
    store::StoreError,
};

type Outcome = Result<(), Box<dyn Error>>;

/// A gripes log a test writes through the same calls `co gripe` and `co gripes end` make.
struct Log {
    text: String,
    approvals: Approvals,
    /// How the plan holds each subtask.
    mend: Mend,
}

impl Log {
    fn new() -> Result<Log, Box<dyn Error>> {
        Ok(Log {
            text: String::new(),
            approvals: Config::load(&Build::compiled())?.approvals,
            mend: Mend::Waits,
        })
    }

    fn gripes(&self) -> Result<Gripes, LogError> {
        self.text.parse()
    }

    fn keep(&mut self, line: &Line) -> Outcome {
        self.text.push_str(&format!("{}\n", line.line()?));
        Ok(())
    }

    /// The gripe `by` names; an error where near ones keep it from being recorded.
    fn name(
        &mut self,
        which: Which,
        by: &str,
        text: &str,
        lost: Option<&str>,
    ) -> Result<Gripe, Box<dyn Error>> {
        let naming = Naming {
            at: now()?,
            by: by.to_owned(),
            row: Some("T-0001/Menu".parse()?),
            text: text.to_owned(),
            minutes: lost.map(str::parse).transpose()?,
            counts: None,
        };
        let gripes = self.gripes()?;
        match gripes.name(which, naming, &self.approvals, plan(self.mend))? {
            Named::Recorded { gripe, line } => {
                self.keep(&line)?;
                Ok(*gripe)
            }
            Named::Near(near) => {
                let ids: Vec<String> =
                    near.iter().map(|gripe| gripe.id.to_string()).collect();
                Err(Box::new(Refusal::new(format!("near: {}", ids.join(", ")))))
            }
        }
    }

    fn end(&mut self, id: GripeId, end: End) -> Result<Gripe, Box<dyn Error>> {
        let signature = Signature {
            by: "ada",
            at: now()?,
        };
        let (gripe, line) = self.gripes()?.end(id, end, signature, &self.approvals)?;
        self.keep(&line)?;
        Ok(gripe)
    }
}

fn now() -> Result<At, Box<dyn Error>> {
    Ok("2026-12-17T10:00:00+00:00".parse()?)
}

/// The plan while it holds each subtask as `mend`.
fn plan(mend: Mend) -> impl FnOnce(&Subtask) -> Result<Mend, StoreError> {
    move |_| Ok(mend)
}

/// Break: record a naming with `Same` as a gripe of its own, or count a member twice.
#[test]
fn a_gripe_named_again_counts_up_in_one_entry() -> Outcome {
    let mut log = Log::new()?;
    let first = log.name(Which::Unsaid, "bo", "The oven queue is long", Some("40m"))?;
    log.name(
        Which::Same(first.id),
        "cy",
        "Waited for the oven",
        Some("1h30m"),
    )?;
    let told = log.name(Which::Same(first.id), "bo", "The oven again", None)?;

    let read = log.gripes()?;
    let [held] = read.by_cost()[..] else {
        panic!("one gripe: {read:?}");
    };
    assert_eq!(*held, told);
    assert_eq!(held.text(), "The oven queue is long");
    assert_eq!(held.named.len(), 3);
    assert_eq!(held.members().into_iter().collect::<Vec<_>>(), ["bo", "cy"]);
    assert_eq!(held.minutes().to_string(), "2 h 10 min");
    Ok(())
}

/// Break: record an unsaid one at once, search the first words of a gripe alone, or let one shared word do.
#[test]
fn a_near_gripe_is_asked_about_and_never_matched_by_its_text() -> Outcome {
    let mut log = Log::new()?;
    let oven = log.name(Which::Unsaid, "bo", "The oven queue is long", None)?;
    log.name(Which::Same(oven.id), "cy", "Bread waits for hours", None)?;

    let mut asked = |text: &str| {
        log.name(Which::Unsaid, "cy", text, None)
            .map_err(|e| e.to_string())
    };
    assert_eq!(
        asked("A long queue at the oven"),
        Err("near: G-0001".to_owned())
    );
    assert_eq!(
        asked("Hours until the bread is out"),
        Err("near: G-0001".to_owned())
    );
    assert_eq!(
        asked("The oven door squeaks").map(|gripe| gripe.id.to_string()),
        Ok("G-0002".to_owned())
    );

    let new = log.name(Which::New, "cy", "A long queue at the oven", None)?;
    assert_eq!(new.id.to_string(), "G-0003");
    Ok(())
}

/// Break: sort by how often alone, or by id alone.
#[test]
fn the_dearest_gripe_stands_first_then_the_one_named_most() -> Outcome {
    let mut log = Log::new()?;
    let once = log.name(Which::New, "bo", "Cold tea", None)?;
    let twice = log.name(Which::New, "bo", "Wet flour", None)?;
    log.name(Which::Same(twice.id), "cy", "Wet flour", None)?;
    let dear = log.name(Which::New, "bo", "A broken mixer", Some("5m"))?;
    let order: Vec<GripeId> = log
        .gripes()?
        .by_cost()
        .iter()
        .map(|gripe| gripe.id)
        .collect();
    assert_eq!(order, [dear.id, twice.id, once.id]);
    Ok(())
}

/// A gripe in mend stays there however often it is met, and is over with its subtask; one that was over is open again.
/// Break: end it when its subtask is planned, keep it ended when that is dropped, open it with each naming, or with none.
#[test]
fn a_gripe_ends_once_its_subtask_is_done_and_opens_when_it_is_named_after_that() -> Outcome
{
    let mut log = Log::new()?;
    let id = log
        .name(Which::New, "bo", "The oven queue is long", None)?
        .id;
    let subtask: Subtask = "T-0001/Oven".parse()?;
    let end = End::Subtask {
        subtask: subtask.clone(),
    };
    log.end(id, end.clone())?;
    let met = log.name(Which::Same(id), "cy", "Still long", None)?;
    assert_eq!(met.standing(plan(Mend::Waits))?, Standing::InMend(&subtask));
    assert_eq!(met.standing(plan(Mend::Done))?, Standing::Ended(&end));
    assert_eq!(met.standing(plan(Mend::Dropped))?, Standing::Open);
    assert_eq!(log.gripes()?.by_cost(), [&met]);

    log.mend = Mend::Done;
    let again = log.name(Which::Same(id), "cy", "Long once more", None)?;
    assert_eq!(again.standing(plan(Mend::Done))?, Standing::Open);
    assert_eq!(again.end.as_ref().map(|ended| &ended.end), Some(&end));
    assert_eq!(log.gripes()?.by_cost(), [&again]);

    let no = End::No {
        reason: "One oven is enough".to_owned(),
    };
    let refused = log.end(id, no.clone())?;
    assert_eq!(refused.standing(plan(Mend::Dropped))?, Standing::Ended(&no));
    let again = log.name(Which::Same(id), "bo", "Not enough", None)?;
    assert_eq!(again.standing(plan(Mend::Done))?, Standing::Open);
    Ok(())
}

/// Break: take an empty text or reason, a second line, a credential, or an id that no gripe has.
#[test]
fn a_gripe_is_one_line_without_a_credential() -> Outcome {
    let mut log = Log::new()?;
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let id = log.name(Which::New, "bo", "  Cold tea ", None)?.id;
    let before = log.text.clone();
    let mut refused = |which, text: &str| {
        let error = log.name(which, "bo", text, None).expect_err(text);
        error.downcast::<GripeError>().map(|error| *error)
    };
    assert!(matches!(refused(Which::New, "  ")?, GripeError::Empty));
    assert!(matches!(
        refused(Which::New, "Cold\ntea")?,
        GripeError::Control
    ));
    assert!(matches!(
        refused(Which::New, &secret)?,
        GripeError::Secret(_)
    ));
    let unknown = "G-0009".parse()?;
    assert!(
        matches!(refused(Which::Same(unknown), "Cold tea")?, GripeError::Unknown(id) if id == unknown)
    );
    let no = End::No {
        reason: " ".to_owned(),
    };
    assert!(log.end(id, no).is_err());
    assert_eq!(log.text, before);
    assert_eq!(log.gripes()?.by_cost()[0].text(), "Cold tea");
    Ok(())
}

/// Break: number a gripe after those a member may see.
#[test]
fn a_gripe_of_a_hidden_task_is_not_shown_and_keeps_its_id() -> Outcome {
    let mut log = Log::new()?;
    log.name(Which::New, "bo", "Cold tea", None)?;
    let shown = log.gripes()?.shown(|task| task != "T-0001");
    assert!(shown.by_cost().is_empty());
    let naming = Naming {
        at: now()?,
        by: "cy".to_owned(),
        row: None,
        text: "Cold tea".to_owned(),
        minutes: None,
        counts: None,
    };
    let Named::Recorded { gripe, .. } =
        shown.name(Which::Unsaid, naming, &log.approvals, plan(log.mend))?
    else {
        panic!("a hidden gripe is near");
    };
    assert_eq!(gripe.id.to_string(), "G-0002");
    Ok(())
}

/// Break: take a bare number, or round half a minute to none.
#[test]
fn time_lost_is_read_in_whole_minutes() {
    let read = |text: &str| text.parse::<Minutes>().map(|minutes| minutes.0).ok();
    assert_eq!(read("40m"), Some(40));
    assert_eq!(read("1h30m"), Some(90));
    assert_eq!(read("90s"), Some(2));
    for text in ["40", "10s", "-5m", "0m", "soon"] {
        assert_eq!(read(text), None, "{text}");
    }
}
