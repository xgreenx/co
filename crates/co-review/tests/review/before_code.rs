//! What a take asks about the points of the owner that its rows build, and what of the answers is kept.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};

use co_core::{
    AnsweredPoint,
    Assigned,
    Body,
    NamesChange as _,
    PointAnswer,
    PrLinked,
    PrTagged,
    RowsDesigned,
    ScopePlaces,
    TakeSaid,
};
use co_fixtures::tasks::{
    URL,
    commit_id,
    pull,
};
use co_review::{
    answers::StillAsks,
    at_rest::Moves,
    before_code::RowPoints,
    pr_row::RowOfPr,
    wanted::Wanted,
};
use co_store::{
    Next,
    Stood,
    Waits,
    raised::{
        Answer,
        Stands,
        TellsQuestions as _,
    },
    store::{
        Hand,
        Handed,
        Store,
        StoreError,
        Way,
    },
    task::Tasks as _,
};

use crate::{
    answers::Case,
    fixture::{
        LATER,
        Outcome,
        question,
        unanswered,
    },
};

/// A request of no row.
const OTHER: &str = "https://github.com/acme/app/pull/77";

/// The question to whoever takes a row, beside the one to its author.
const ASKED: &str = r#"
author = "Answer each."
asked_at_once = { small = 5, large = 5, lines = 10 }
[points]
before = "Do you build it as the owner asked?"
[points.question]
name = "as-asked"
text = "Is it built as the owner asked?"
card = "cards/developer.md:4"
"#;

impl Case {
    /// The points of [`Case::of_points`], with a free row `Oven` that builds P-0001.1 and P-0002.1, `Later` that builds
    /// them too, `Alone` that builds none, and `Silent` that leaves it open.
    fn of_free_rows() -> Outcome<Case> {
        let case = Case::of_points()?;
        case.frees_rows()?;
        Ok(case)
    }

    /// Has the plan hold the rows of [`Case::of_free_rows`] alone, and the take ask.
    fn frees_rows(&self) -> Outcome {
        self.set("questions.toml", ASKED)?;
        self.desk.hire("dev-a", "developer", "claude")?;
        let plan = "| task | owner | files | feature | points | state |\n|---|---|---|---|---|---|\n\
                    | Oven: it bakes [no build] | free (developer) | crates/oven.rs | Marks | 3 | open |\n\
                    | Later: it shows later [no build] | dry-peer | b.rs | Marks | 3 | open |\n\
                    | Alone: it stands alone [no build] | free (developer) | c.rs | none | 3 | open |\n\
                    | Silent: nobody said it [no build] | free (developer) | crates/oven.rs | | 3 | open |\n";
        fs::write(self.desk.path("plan.md"), plan)?;
        Ok(())
    }

    /// The rows that `dev-a` took are free again.
    fn lets_go(&self) -> Outcome {
        let path = self.desk.path("plan.md");
        let plan = fs::read_to_string(&path)?;
        let free = plan.replace("dev-a (took; was free (developer))", "free (developer)");
        assert_ne!(free, plan);
        fs::write(path, free)?;
        Ok(())
    }

    /// The ids of the rows that `dev-a` is offered.
    fn offered(&self) -> Outcome<Vec<String>> {
        let co = self.desk.co("dev-a");
        let roster = self.desk.store().roster()?;
        let free = co.free_rows(co.standing(&roster)?, &Moves::default())?.0;
        Ok(free.iter().map(|free| free.row.id().to_owned()).collect())
    }

    /// Takes `row` with `points`: why it is refused, or nothing.
    fn takes(&self, row: &str, points: &[&str]) -> Outcome<String> {
        self.takes_as("dev-a", row, points)
    }

    /// The same by the member `who`.
    fn takes_as(&self, who: &str, row: &str, points: &[&str]) -> Outcome<String> {
        let wanted = Wanted {
            rows: vec![row.to_owned()],
            said: TakeSaid {
                alone: Some("the test's".to_owned()),
                ..TakeSaid::default()
            },
            points: points
                .iter()
                .map(|point| point.parse())
                .collect::<Result<_, _>>()?,
            moves: Moves::default(),
        };
        let took = self.desk.co(who).take(self.desk.id(), wanted);
        Ok(took.err().map(|why| why.to_string()).unwrap_or_default())
    }

    /// The answers kept for `row`, each as `<point>=<answer>`.
    fn kept(&self, row: &str) -> Outcome<Vec<String>> {
        let task = self.desk.store().load(&self.desk.task)?;
        let said = task.points.get(row).into_iter().flatten();
        Ok(said
            .map(|(_, answer)| format!("{}", answer.answered))
            .collect())
    }
}

impl Case {
    /// Whether nobody goes on with `row` now, for what it waits for.
    fn rests(&self, row: &str) -> Outcome<Option<String>> {
        let store = self.desk.store();
        let tasks = store.tasks()?.tasks;
        let told = self.desk.questions.of(&[self.desk.id().clone()])?;
        let waits = Waits::of(&tasks, |id| store.plan(id), &told)?;
        let plan = store.plan(&self.desk.task)?;
        let row = plan.every().iter().find(|one| one.id() == row);
        let row = row.ok_or("the row")?;
        Ok(waits
            .state(&self.desk.task, row)
            .wait()
            .map(|wait| wait.to_string()))
    }

    /// What the row `Oven`, which is in the chat of `dev-a`, waits for there while its request is a draft.
    fn chat_waits(&self) -> Outcome<Option<String>> {
        let row = format!("developer/work/{}/Oven", self.desk.id()).parse()?;
        self.desk.co("dev-a").given_to("c-1", [row])?;
        let stood = Stood {
            next: Next::Finish,
            merged: 0,
            requests: 1,
            moved: None,
            waits: true,
        };
        self.desk.stand_so(&["Oven"], &stood)?;
        let roster = self.desk.store().roster()?;
        let mut chats = self.desk.co("manager").chats(&roster)?;
        let chat = chats.remove("local_dev-a").ok_or("its chat")?;
        Ok(chat.waits)
    }

    /// Puts what `row` changes to the owner: what its taker reads.
    fn put(&self, row: &str) -> Outcome<String> {
        let mut co = self.desk.co("dev-a");
        let put = co.put_points(self.desk.id(), row, &self.desk.owner)?;
        Ok(put.to_string())
    }

    /// The first question to the owner stands as `stands`, answered with `answer`.
    fn stands(&self, stands: Stands, answer: Option<Answer>) -> Outcome {
        let asked = &self.desk.questions;
        asked.0.replace(Some(vec![question("Q-0101", stands)?]));
        let id = "Q-0101".parse()?;
        asked
            .1
            .replace(answer.map(|answer| (id, answer)).into_iter().collect());
        Ok(())
    }
}

/// Applies what is handed over, and writes a file beside the first of it.
struct Beside {
    store: Store,
    file: PathBuf,
    text: String,
    hands: Arc<AtomicUsize>,
}

impl Way for Beside {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        if self.hands.fetch_add(1, Ordering::Relaxed) == 0 {
            fs::write(&self.file, &self.text).expect("the file beside it");
        }
        let hand = self.store.take(handed, |_| Ok::<_, Box<dyn Error>>(()));
        Ok(hand.expect("a write that is applied"))
    }
}

impl Case {
    /// While the next write is handed over, `file` of the store changes as `change` makes it; how often one is handed over.
    fn beside(
        &mut self,
        file: &str,
        change: impl FnOnce(&str) -> String,
    ) -> Outcome<Arc<AtomicUsize>> {
        let root = self.desk.store().root().to_owned();
        let file = root.join(file);
        let before = fs::read_to_string(&file)?;
        let text = change(&before);
        assert_ne!(text, before);
        let hands = Arc::default();
        self.desk.handing(Beside {
            store: Store::folder(&root),
            file,
            text,
            hands: Arc::clone(&hands),
        });
        Ok(hands)
    }
}

/// Break: read the decisions while the take is written, and one noted beside it has the whole take decided again.
#[test]
fn a_take_reads_the_decisions_before_its_write() -> Outcome {
    let mut case = Case::of_free_rows()?;
    let noted = |log: &str| {
        let last = log.lines().last().unwrap_or_default();
        format!("{log}{}\n", last.replace("P-0002", "P-0003"))
    };
    let hands = case.beside("decisions/events.jsonl", noted)?;
    let given = ["P-0001.1=as asked", "P-0002.1=as asked"];
    assert_eq!(case.takes("Oven", &given)?, "");
    assert_eq!(hands.load(Ordering::Relaxed), 1);
    assert_eq!(case.kept("Oven")?, given);
    Ok(())
}

/// Break: go by what was read for the row as it stood before, and nobody answers the points of its new feature.
#[test]
fn a_row_that_changes_during_its_take_is_asked_about_as_it_stands() -> Outcome {
    let mut case = Case::of_free_rows()?;
    let plan = format!("{}/plan.md", case.desk.task);
    let hands = case.beside(&plan, |plan| {
        plan.replacen("oven.rs | Marks |", "oven.rs | Marks, Talk |", 1)
    })?;
    let why = case.takes("Oven", &["P-0001.1=as asked", "P-0002.1=as asked"])?;
    assert_eq!(hands.load(Ordering::Relaxed), 1);
    assert!(why.starts_with("nothing is taken yet."), "{why}");
    for point in ["- P-0001.2 ", "- P-0002.2 "] {
        assert!(why.contains(point), "{point}: {why}");
    }
    assert!(case.kept("Oven")?.is_empty());
    Ok(())
}

/// Breaks: let the row go on before he is asked; ask the owner about a point built as asked, or twice about one, answered or not;
/// keep no number, and the row goes on; let the row rest once he answered; or let another row rest with it.
#[test]
fn a_changed_point_is_put_to_the_owner_and_its_row_alone_rests_until_he_answers()
-> Outcome {
    let case = Case::of_free_rows()?;
    let changed = "P-0001.1=changed: a count; why: a list is long";
    assert_eq!(case.takes("Oven", &[changed, "P-0002.1=as asked"])?, "");
    let held = case
        .rests("Oven")?
        .ok_or("nobody asked him, and it goes on")?;
    assert!(
        held.starts_with("is held until the owner is asked about P-0001.1"),
        "{held}"
    );
    assert_eq!(case.chat_waits()?, None, "its member asks him");
    let told = case.put("Oven")?;
    assert_eq!(
        told,
        "Q-0101 asks the owner about P-0001.1, changed: a count; why: a list is long\n\
         Row Oven rests until he answers: build nothing of it before.\n"
    );
    assert_eq!(case.put("Oven")?, "", "he is asked once");
    let asked = case.desk.owner.0.borrow();
    let [asked] = &asked[..] else {
        return Err("one question".into());
    };
    assert_eq!(asked.about.to_string(), format!("{}/Oven", case.desk.task));
    assert_eq!(
        (asked.proposed.as_str(), asked.why.as_str()),
        ("a count", "a list is long")
    );
    assert_eq!(asked.request, None);

    case.stands(unanswered(), None)?;
    let rests = case.rests("Oven")?.ok_or("it goes on")?;
    assert!(rests.contains("Q-0101"), "{rests}");
    for other in ["Later", "Alone"] {
        assert_eq!(case.rests(other)?, None, "{other}");
    }
    let ended = Stands::Ended(LATER.parse()?);
    case.stands(ended, Some(Answer::Words("no".to_owned())))?;
    assert_eq!(case.rests("Oven")?, None);
    assert_eq!(case.put("Oven")?, "", "he answered it");
    Ok(())
}

/// Breaks: keep the first answer; ask again about the same proposal, its reason said anew or not; keep the old question for a
/// new one, or leave it on the owner's list without a word; not ask again where the question was taken back, or let the row
/// go on then; or let somebody else answer for the row.
#[test]
fn whoever_has_the_row_answers_a_point_anew_while_it_is_in_work() -> Outcome {
    let case = Case::of_free_rows()?;
    let asked = ["P-0001.1=as asked", "P-0002.1=as asked"];
    assert_eq!(case.takes("Oven", &asked)?, "");
    let answer = |key: &str, text: &str| -> Outcome<String> {
        let mut co = case.desk.co(key);
        let said = co.answer_points(case.desk.id(), &["Oven"], &[text.parse()?]);
        Ok(said.err().map(|why| why.to_string()).unwrap_or_default())
    };
    let changed = "P-0001.1=changed: a count; why: a list is long";
    case.desk.hire("dev-b", "developer", "claude")?;
    assert!(answer("dev-b", changed)?.contains("is not yours"));
    assert_eq!(answer("dev-a", changed)?, "");
    assert_eq!(case.kept("Oven")?, [changed, "P-0002.1=as asked"]);
    assert!(case.put("Oven")?.starts_with("Q-0101 "));
    assert_eq!(answer("dev-a", changed)?, "");
    assert_eq!(case.put("Oven")?, "", "the same proposal");
    let reason = "P-0001.1=changed: a count; why: a list is too long for a phone";
    assert_eq!(answer("dev-a", reason)?, "");
    assert_eq!(
        case.put("Oven")?,
        "",
        "the same proposal for another reason"
    );
    let ended = Stands::Ended(LATER.parse()?);
    case.stands(ended, Some(Answer::TakenBack))?;
    let held = case.rests("Oven")?.ok_or("his question is taken back")?;
    assert!(held.contains("is asked about P-0001.1"), "{held}");
    assert!(case.put("Oven")?.starts_with("Q-0102 "));
    let other = "P-0001.1=changed: a sum; why: a count says too little";
    let anew = |text: &str| -> Outcome<Vec<String>> {
        let mut co = case.desk.co("dev-a");
        let said = co.answer_points(case.desk.id(), &["Oven"], &[text.parse()?])?;
        Ok(said
            .left
            .iter()
            .map(|StillAsks(asked)| asked.to_string())
            .collect())
    };
    assert_eq!(anew(other)?, ["Q-0102"], "he is still asked about a count");
    assert!(case.put("Oven")?.starts_with("Q-0103 "));
    let id = "Q-0103".parse()?;
    let yes = Answer::Words("yes".to_owned());
    case.desk.questions.1.replace(vec![(id, yes)]);
    assert!(anew("P-0001.1=as asked")?.is_empty(), "he answered it");
    Ok(())
}

/// Breaks: let the row go on after his no, by another point's answer too; leave out his words; take the proposal he refused
/// once more; count a question taken back as a no; or ask again once he said yes or the point is built as he asked.
#[test]
fn a_point_is_open_again_once_the_owner_did_not_say_yes() -> Outcome {
    let case = Case::of_free_rows()?;
    let (count, sum) = (
        "P-0001.1=changed: a count; why: a list is long",
        "P-0001.1=changed: a sum; why: a count says too little",
    );
    let points = |given: &[&str]| -> Outcome<String> {
        let given: Vec<_> = given
            .iter()
            .map(|point| point.parse())
            .collect::<Result<_, _>>()?;
        let mut co = case.desk.co("dev-a");
        let said = co.answer_points(case.desk.id(), &["Oven"], &given);
        Ok(said.map_or_else(|why| why.to_string(), |said| said.to_string()))
    };
    let answers = |id: &str, answer: Answer| -> Outcome {
        let asked = &case.desk.questions;
        let ended = Stands::Ended(LATER.parse()?);
        asked.0.replace(Some(vec![question(id, ended)?]));
        asked.1.replace(vec![(id.parse()?, answer)]);
        Ok(())
    };
    let built = "P-0002.1=as asked";
    let again = || -> Outcome<String> {
        case.lets_go()?;
        case.takes("Oven", &[])
    };
    assert_eq!(case.takes("Oven", &[count, built])?, "");
    assert!(case.put("Oven")?.starts_with("Q-0101 "));
    assert_eq!(points(&[built])?, "", "he has not answered");
    answers("Q-0101", Answer::TakenBack)?;
    assert_eq!(points(&[built])?, "", "it is asked anew");

    answers("Q-0101", Answer::Words("No, show the list".to_owned()))?;
    let no = "The owner did not say yes to Q-0101: \"No, show the list\"";
    let other = points(&[built])?;
    assert!(other.starts_with("Not answered yet: P-0001.1 "), "{other}");
    assert!(other.contains(no), "{other}");
    let same = points(&[count])?;
    let open = again()?;
    assert!(open.starts_with("nothing is taken yet."), "{open}");
    assert!(open.contains("- P-0001.1 ") && open.contains(no), "{open}");
    assert!(!open.contains("- P-0002.1 "), "{open}");
    for refused in [same, case.takes("Oven", &[count])?] {
        assert!(
            refused.starts_with("P-0001.1 is proposed as before."),
            "{refused}"
        );
        assert!(refused.contains(no), "{refused}");
    }

    assert_eq!(case.takes("Oven", &[sum])?, "", "another proposal");
    assert!(case.put("Oven")?.starts_with("Q-0102 "));
    answers("Q-0102", Answer::Wordless)?;
    let wordless = points(&[built])?;
    assert!(
        wordless.ends_with("did not say yes to Q-0102\n"),
        "{wordless}"
    );
    answers("Q-0102", Answer::Words("Yes, a sum".to_owned()))?;
    assert_eq!(points(&[built])?, "", "he said yes");
    assert_eq!(again()?, "", "he said yes");
    answers("Q-0102", Answer::Words("no".to_owned()))?;
    assert_eq!(points(&["P-0001.1=as asked"])?, "");
    assert_eq!(again()?, "", "it is built as he asked");
    Ok(())
}

/// Breaks: give the row before each point is answered; leave out the owner's words; ask of a row that builds none; or ask
/// where the settings hold no such question, or drop an answer unsaid there.
#[test]
fn a_take_asks_about_each_point_of_the_owner_before_the_code() -> Outcome {
    let case = Case::of_free_rows()?;
    let task = &case.desk.task;
    let why = case.takes("Oven", &["P-0001.1=as asked"])?;
    assert!(why.starts_with("nothing is taken yet."), "{why}");
    assert!(why.contains("Do you build it as the owner asked?"), "{why}");
    let open = format!(
        "- P-0002.1 {task}/Marks, one of 2 features, under all the owner's words of the decision, since nobody named \
         its part: \"Show the marks. Talk too.\" (row Oven)"
    );
    assert!(why.contains(&open), "{why}");
    assert!(!why.contains("- P-0001.1"), "it is answered: {why}");
    let command = "--point 'P-0001.1=as asked' --point \"P-0002.1=<answer>\"`";
    assert!(why.ends_with(command), "{why}");
    assert!(case.kept("Oven")?.is_empty());

    let why = case.takes("Oven", &[])?;
    assert!(
        why.contains(&format!(
            "- P-0001.1 {task}/Marks: \"Show the marks\" (row Oven)"
        )),
        "{why}"
    );
    assert_eq!(case.takes("Alone", &[])?, "");

    let case = Case::of_free_rows()?;
    let silent = ASKED.replace("before = \"Do you build it as the owner asked?\"\n", "");
    case.set("questions.toml", &silent)?;
    let unasked = case.takes("Oven", &["P-0001.1=as asked"])?;
    assert!(unasked.contains("leave out its `--point`"), "{unasked}");
    assert_eq!(case.takes("Oven", &[])?, "");
    Ok(())
}

impl Case {
    /// `dev-a` is in the task, and links a request that is for no row yet.
    fn links_a_request(&self) -> Outcome {
        let linked = PrLinked {
            url: pull(OTHER).into(),
            author: String::new(),
        };
        let assigned = Assigned {
            role: "developer".to_owned(),
            member: "local_dev-a".to_owned(),
            name: "dev-a".to_owned(),
            repo: None,
            reviews: String::new(),
        };
        self.desk.write_as("manager", assigned)?;
        self.desk.write_as("dev-a", linked)?;
        Ok(())
    }
}

/// Breaks: ask a session that is no standing member, or the author of a design: the link takes no row for either.
#[test]
fn a_link_asks_nothing_of_a_row_that_it_does_not_take() -> Outcome {
    let case = Case::of_free_rows()?;
    let id = case.desk.id();
    case.links_a_request()?;
    let name = pull(OTHER).name();
    let asked = |who: &str| -> Outcome<bool> {
        let co = case.desk.co(who);
        let oven = vec![co.open_row(id, "Oven")?];
        Ok(co.rows_answered(id, Some(&name), oven, &[]).is_err())
    };
    assert!(!asked("developer")?, "it is no standing member");
    assert!(asked("dev-a")?);
    let seat = PrTagged {
        url: pull(OTHER).into(),
        importance: "design:architect".to_owned(),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
    };
    case.desk.write_as("manager", seat)?;
    assert!(!asked("dev-a")?, "it is a design");
    Ok(())
}

/// Breaks: link the member's only open row, which it has not begun, with a point unanswered; ask again of a request that is
/// for its row already; take an answer about a row that the link does not take; end the conversation as at another piece; or take the row where the points are open by
/// the time of the write.
#[test]
fn a_link_that_takes_a_row_asks_about_its_points_before_it() -> Outcome {
    let case = Case::of_free_rows()?;
    let id = case.desk.id();
    let plan = case
        .desk
        .file("plan.md")
        .replacen("free (developer)", "dev-a", 1);
    fs::write(case.desk.path("plan.md"), plan)?;
    let request = pull(OTHER);
    case.links_a_request()?;
    let points = |given: &[&str]| -> Outcome<Vec<AnsweredPoint>> {
        Ok(given
            .iter()
            .map(|point| point.parse())
            .collect::<Result<_, _>>()?)
    };
    let both = points(&["P-0001.1=as asked", "P-0002.1=as asked"])?;
    let mut co = case.desk.co("dev-a");
    let name = request.name();

    let open = co
        .rows_answered(id, Some(&name), Vec::new(), &both[..1])
        .expect_err("P-0002.1 is open")
        .to_string();
    assert!(
        open.starts_with("the row begins once P-0002.1 has an answer."),
        "{open}"
    );
    assert!(
        open.contains("Do you build it as the owner asked?"),
        "{open}"
    );
    assert!(
        open.ends_with("Run it again with --point \"P-0002.1=<answer>\""),
        "{open}"
    );

    let row = co.open_row(id, "Oven")?;
    let RowOfPr::Untaken(_, why) = co.row_of(id, &request, Some(row))? else {
        return Err("the row is taken with its points open".into());
    };
    assert!(why.reason().contains("P-0001.1, P-0002.1 has"), "{why:?}");
    assert!(case.kept("Oven")?.is_empty());

    assert!(
        co.rows_answered(id, Some(&name), Vec::new(), &[])?
            .is_empty()
    );
    let silent = vec![co.open_row(id, "Silent")?];
    let refused = co
        .rows_answered(id, None, silent, &[])
        .expect_err("Silent names no feature")
        .to_string();
    assert!(
        refused.starts_with("Silent of T-0001 names no feature"),
        "{refused}"
    );
    let alone = vec![co.open_row(id, "Alone")?];
    let stray = co
        .rows_answered(id, None, alone, &both[..1])
        .expect_err("Alone builds no point")
        .to_string();
    assert!(stray.contains("leave out its `--point`"), "{stray}");

    let oven = vec![co.open_row(id, "Oven")?];
    let answered = co.rows_answered(id, Some(&name), oven, &both)?.pop();
    let taken = co.row_of(id, &request, answered)?;
    assert!(matches!(taken, RowOfPr::Taken(_)), "{taken:?}");
    assert_eq!(
        case.kept("Oven")?,
        ["P-0001.1=as asked", "P-0002.1=as asked"]
    );
    let events = case.desk.store().events(id.as_str())?;
    let joins = events.iter().find_map(|event| match &event.body {
        Body::Taken(taken) => taken.said.joins.clone(),
        _ => None,
    });
    assert_eq!(joins.as_deref(), Some("Oven"), "it is work under way");
    let oven = vec![co.open_row(id, "Oven")?];
    assert_eq!(
        co.rows_answered(id, Some(&name), oven, &[])?.len(),
        1,
        "it is begun"
    );
    Ok(())
}

/// Breaks: ask whoever links a design about the points of its row, which the link does not take.
#[test]
fn a_design_is_asked_for_no_point_of_its_row() -> Outcome {
    let case = Case::of_free_rows()?;
    let id = case.desk.id();
    let design = pull(OTHER);
    let seat = PrTagged {
        url: design.clone().into(),
        importance: "design:developer".to_owned(),
        groups: vec![vec!["developer".to_owned()]],
        holds: ScopePlaces::default(),
    };
    let assigned = Assigned {
        role: "developer".to_owned(),
        member: "local_dev-a".to_owned(),
        name: "dev-a".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    case.desk.write_as("manager", assigned)?;
    case.desk.write_as("manager", seat)?;
    let co = case.desk.co("dev-a");
    let oven = || -> Outcome<_> { Ok(vec![co.open_row(id, "Oven")?]) };
    let named = co.rows_answered(id, Some(&design.name()), oven()?, &[])?;
    assert_eq!(named.len(), 1, "it is a design of the row");

    let work = co.rows_answered(id, None, oven()?, &[]);
    let open = work.expect_err("work on the row is asked").to_string();
    assert!(open.contains("P-0001.1, P-0002.1"), "{open}");
    Ok(())
}

/// Breaks: keep no answer, or one under another row; or ask a later taker again what stands answered.
#[test]
fn the_answers_of_a_take_stand_under_its_row() -> Outcome {
    let case = Case::of_free_rows()?;
    let changed = "P-0001.1=changed: a count; why: a list is long";
    let left = "P-0002.1=in Later: the marks show there";
    assert_eq!(case.takes("Oven", &[changed, left])?, "");
    assert_eq!(case.kept("Oven")?, [changed, left]);
    assert!(case.kept("Later")?.is_empty());

    case.lets_go()?;
    assert_eq!(case.takes("Oven", &[])?, "", "each point stands answered");
    let task = case.desk.store().load(&case.desk.task)?;
    let first = task
        .points
        .get("Oven")
        .and_then(|said| said.values().next());
    let first = first.map(|said| &said.answered.answer);
    assert!(matches!(first, Some(PointAnswer::Changed(_))));
    Ok(())
}

/// Breaks: write the take of a row whose change no question can put to the owner: a proposal too long for one, or his words.
#[test]
fn a_change_that_no_question_can_put_to_the_owner_gives_no_row() -> Outcome {
    let long = "a count ".repeat(50);
    let changed = format!("P-0001.1=changed: {long}; why: a list is long");
    let case = Case::of_free_rows()?;
    let why = case.takes("Oven", &[&changed, "P-0002.1=as asked"])?;
    assert!(why.contains("say it shorter"), "{why}");
    assert!(case.kept("Oven")?.is_empty());

    let ledger = case.desk.store().root().join("decisions/events.jsonl");
    let said = fs::read_to_string(&ledger)?;
    let many = said.replace("Show the marks. Talk too.", &"Show the marks. ".repeat(50));
    assert_ne!(many, said);
    fs::write(&ledger, many)?;
    let changed = "P-0002.1=changed: a count; why: a list is long";
    let why = case.takes("Oven", &["P-0001.1=as asked", changed])?;
    assert!(
        why.contains("P-0002.1 are too long for one question"),
        "{why}"
    );
    assert!(case.kept("Oven")?.is_empty());
    let plan = case.desk.file("plan.md");
    assert!(
        plan.contains("| Oven: it bakes [no build] | free (developer) |"),
        "{plan}"
    );
    Ok(())
}

/// Breaks: let two rows leave a point to each other; or see that only where the second names the first at once.
#[test]
fn no_rows_leave_a_point_to_each_other() -> Outcome {
    let case = Case::of_free_rows()?;
    let plan = case.desk.file("plan.md");
    let between = "| Between: it shows between [no build] | free (developer) | d.rs | Marks | 3 | open |\n";
    let plan = plan.replace("dry-peer", "free (developer)") + between;
    fs::write(case.desk.path("plan.md"), plan)?;
    for who in ["dev-b", "dev-c"] {
        case.desk.hire(who, "developer", "claude")?;
    }
    let to = |row: &str| format!("P-0001.1=in {row}: it is there");
    let built = "P-0002.1=as asked";
    assert_eq!(case.takes("Oven", &[&to("Between"), built])?, "");
    let back = case.takes_as("dev-b", "Between", &[&to("Oven"), built])?;
    assert!(
        back.contains("P-0001.1 is left to Between by Oven"),
        "{back}"
    );
    assert_eq!(
        case.takes_as("dev-b", "Between", &[&to("Later"), built])?,
        ""
    );
    let round = case.takes_as("dev-c", "Later", &[&to("Oven"), built])?;
    assert!(
        round.contains("P-0001.1 is left to Later by Between"),
        "{round}"
    );
    assert_eq!(
        case.takes_as("dev-c", "Later", &["P-0001.1=as asked", built])?,
        ""
    );
    Ok(())
}

/// Breaks: take an answer about a point the row does not build; or leave a point to the row itself, to one that is not
/// there, or to one that does not build it.
#[test]
fn an_answer_is_about_a_point_of_the_row_and_leaves_it_to_one_that_builds_it() -> Outcome
{
    let case = Case::of_free_rows()?;
    let other = "P-0002.1=as asked";
    let stray = case.takes("Alone", &[other])?;
    assert!(
        stray.contains("no row that you take builds P-0002.1"),
        "{stray}"
    );
    for (row, says) in [
        ("Oven", "by Oven itself"),
        ("Gone", "Gone is no open row of"),
        ("Alone", "Alone does not name"),
    ] {
        let left = format!("P-0001.1=in {row}: it is there");
        let why = case.takes("Oven", &[&left, other])?;
        assert!(why.contains(says), "{why}");
    }
    assert!(case.kept("Oven")?.is_empty());
    Ok(())
}

/// Breaks: let a draft leave out a point; or refuse one that answers each, in a list or not.
#[test]
fn a_draft_of_a_design_answers_each_point_of_its_row() -> Outcome {
    let case = Case::of_points()?;
    let store = case.desk.store();
    let points = RowPoints::of_design(store.as_ref(), &pull(URL))?;
    let told = points.to_string();
    let task = &case.desk.task;
    assert!(
        told.contains(&format!("\n- P-0001.1 {task}/Marks: \"Show the marks\"")),
        "{told}"
    );
    let first = "One table.\n- `P-0001.1=changed: a count; why: a list is long`";
    let why = points.answered_in(first).err().ok_or("a refusal")?;
    let why = why.to_string();
    assert!(why.contains("- P-0002.1 "), "{why}");
    assert!(!why.contains("- P-0001.1 "), "{why}");
    points.answered_in(&format!("{first}\nP-0002.1=as asked"))?;
    let none = RowPoints::of_design(store.as_ref(), &pull(OTHER))?;
    none.answered_in("One table.")?;
    assert_eq!(none.to_string(), "");
    Ok(())
}

/// Breaks: ask whoever takes a part of a design about a point that the design answered; or show the answer without the
/// owner's own words, or that of another row.
#[test]
fn a_part_of_a_design_is_not_asked_again_and_shows_what_the_owner_said() -> Outcome {
    let case = Case::of_points()?;
    case.answers_as_designed()?;
    case.frees_rows()?;
    assert!(case.takes("Oven", &[])?.contains("- P-0001.1 "));
    let split = RowsDesigned {
        rows: vec!["Oven".to_owned()],
        of: "Stream".to_owned(),
        url: pull(URL),
        commit: commit_id("aa"),
    };
    case.desk.write_as("local_developer", split)?;
    assert_eq!(case.takes("Oven", &[])?, "");

    let agreed = |row: &str| -> Outcome<Vec<String>> {
        let task = case.desk.store().load(&case.desk.task)?;
        let said = case.desk.co("dev-a").agreed(&task, row)?;
        Ok(said.iter().map(ToString::to_string).collect())
    };
    let changed = "P-0001.1, changed: a count; why: a list is long. ";
    assert_eq!(
        agreed("Oven")?,
        [
            format!("{changed}Q-0101 asks the owner"),
            "P-0002.1, as asked".to_owned(),
        ]
    );
    let words = Answer::Words("Yes, with the sum".to_owned());
    case.stands(Stands::Ended(LATER.parse()?), Some(words))?;
    let owner = "The owner answered Q-0101: \"Yes, with the sum\"";
    assert_eq!(agreed("Oven")?[0], format!("{changed}{owner}"));
    assert!(agreed("Later")?.is_empty());
    Ok(())
}

/// Breaks: give a row whose cell says nothing, or whose table has no such column; ask it of a company that asks nothing
/// about points; or offer one whose take is refused.
#[test]
fn a_row_that_leaves_its_feature_open_is_given_to_nobody() -> Outcome {
    let case = Case::of_free_rows()?;
    let path = case.desk.path("plan.md");
    let plan = fs::read_to_string(&path)?;
    // A row of another file, whose feature is none of those that the refusal names.
    fs::write(&path, plan.replace("| b.rs | Marks |", "| b.rs | Scales |"))?;
    case.set("questions.toml", "")?;
    assert_eq!(case.offered()?, ["Oven", "Alone", "Silent"]);
    case.set("questions.toml", ASKED)?;
    assert_eq!(case.offered()?, ["Oven", "Alone"]);
    let refused = case.takes("Silent", &[])?;
    let says = "Silent of T-0001 names no feature, so nobody knows what the owner asked of it. Ask ";
    assert!(refused.starts_with(says), "{refused}");
    let ends = "or `none` where it builds nothing of the owner's. Rows of the same files name Marks.";
    assert!(refused.ends_with(ends), "{refused}");

    let plan = fs::read_to_string(&path)?;
    let said = plan.replace("| crates/oven.rs | | 3", "| crates/oven.rs | none | 3");
    assert_ne!(said, plan);
    fs::write(&path, said)?;
    assert_eq!(case.takes("Silent", &[])?, "");

    let bare =
        "| task | owner | state |\n|---|---|---|\n| Bare | free (developer) | open |\n";
    fs::write(&path, bare)?;
    assert!(
        case.takes("Bare", &[])?
            .starts_with("Bare of T-0001 names no feature")
    );
    case.set("questions.toml", "")?;
    assert_eq!(case.takes("Bare", &[])?, "");
    Ok(())
}

/// Breaks: read the scopes, which no question before the code names, to learn whether a take asks one.
#[test]
fn an_offer_and_a_take_read_no_scopes() -> Outcome {
    let case = Case::of_free_rows()?;
    case.set("scopes.toml", "no scope")?;
    assert_eq!(case.offered()?, ["Oven", "Alone"]);
    let refused = case.takes("Silent", &[])?;
    assert!(refused.contains("names no feature"), "{refused}");
    Ok(())
}

/// Breaks: let a row that leaves its feature open join one that names its own, whose take is then refused; or part the two in
/// a company that asks nothing about points.
#[test]
fn a_silent_row_joins_no_take_that_asks_about_points() -> Outcome {
    for asks in [true, false] {
        let case = Case::of_free_rows()?;
        if !asks {
            case.set("questions.toml", "")?;
        }
        let path = case.desk.path("plan.md");
        let plan = fs::read_to_string(&path)?;
        fs::write(&path, plan.replace("| 3 | open |", "| 0 | open |"))?;
        let wanted = Wanted {
            rows: vec!["Oven".to_owned()],
            said: TakeSaid::default(),
            points: match asks {
                true => vec!["P-0001.1=as asked".parse()?, "P-0002.1=as asked".parse()?],
                false => Vec::new(),
            },
            moves: Moves::default(),
        };
        let took = case.desk.co("dev-a").take(case.desk.id(), wanted);
        assert_eq!(took.map(|took| took.row.id().to_owned())?, "Oven");
        let plan = case.desk.file("plan.md");
        let silent = plan.lines().find(|line| line.starts_with("| Silent"));
        let is_free = silent.is_some_and(|line| line.contains("| free (developer) |"));
        assert_eq!(is_free, asks);
    }
    Ok(())
}
