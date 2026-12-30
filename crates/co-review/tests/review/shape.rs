//! `co shape`: what a fresh architect is told of a row, who asks and how often, and what is counted.

use std::{
    fs,
    sync::LazyLock,
};

use co_core::{
    ARCHITECT,
    PrLinked,
    PrOutside,
    PrRow,
    Repo,
    ReposAdded,
    RouteName,
    Routed,
    Sha,
    ShapeAsked,
    ShapeSettled,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    assert_alike,
    pr,
    tasks::{
        REPO,
        commit_id,
        pull,
        repositories,
    },
};
use co_github::FileDiff;
use co_ledger::decisions::{
    Ends,
    Level,
    Reach,
};
use co_review::{
    company::Company,
    shape::{
        Asks,
        Looked,
        Reads,
        ShapeToml,
        Told,
        ToldInCall,
    },
};
use co_store::task::Tasks as _;

use crate::{
    decided::Decided as _,
    fixture::{
        Desk,
        HOLDS_TOKEN,
        Outcome,
        Refused as _,
        SECOND_REPO,
        member,
        token,
    },
};

const ONE: &str = pr!(21);
/// The commit whose code is read, and the one after a push.
static AT: LazyLock<Sha> = LazyLock::new(|| commit_id(&"a".repeat(40)));
static PUSHED: LazyLock<Sha> = LazyLock::new(|| commit_id(&"b".repeat(40)));
const LATER: &str = pr!(22);
const PLAN: &str = "| row | owner | files | what | why | gives | state | points |\n|---|---|---|---|---|---|---|---|\n\
    | Oven: rebuild the grate by hand | dev-9 (took; was free (developer)) | src/oven | Bread is baked at any hour. | \
    The oven is cold at night. | Fresh bread. | open | 5 |\n\
    | Door: oil it | dev-9 (took; was free (developer)) | src/door | The door is quiet. | | | open | 3 |\n\
    | Roof: tiles | dev-9 (took; was free (developer)) | src/roof | | | | open | 8 |\n";
const ANOTHER: &str = "I looked at the grate.\n\n`Another main object: the fire; falls away: the night rule; costs: a day`";

/// The shape `shape`, for the repository of the requests.
fn words(shape: &str) -> Looked<'_> {
    static OWN: LazyLock<Reads> = LazyLock::new(|| Reads {
        repos: repositories(&[REPO]),
        told: true,
    });
    Looked::Words { shape, reads: &OWN }
}

/// dev-9 has all three rows.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-3", "developer", "claude")?;
    desk.hire("arch-5", "architect", "claude")?;
    fs::write(desk.path("plan.md"), PLAN)?;
    for row in ["Oven", "Door", "Roof"] {
        let taken = Taken {
            role: "developer".into(),
            member: member("dev-9").id,
            name: "dev-9".into(),
            row: row.into(),
            repos: Vec::new(),
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        desk.write_as("dev-9", taken)?;
    }
    Ok(desk)
}

impl Desk {
    fn shapes(&self) -> Outcome<ShapeToml> {
        Ok(ShapeToml::of(self.co("dev-9").build)?.ok_or("no shape.toml")?)
    }

    /// The question about `row` as `key` asks it.
    fn posed(
        &self,
        key: &str,
        row: &str,
        looked: Looked<'_>,
    ) -> Outcome<Result<String, String>> {
        let settings = self.shapes()?;
        let posed = self.co(key).pose(&settings, self.id(), row, looked);
        Ok(posed
            .map(|posed| posed.text)
            .map_err(|error| error.to_string()))
    }

    /// `answer` came about the row Oven, in the code of `url` or in words.
    fn answered(&self, url: Option<&str>, answer: Option<&str>) -> Outcome {
        let asked = ShapeAsked {
            row: "Oven".into(),
            pr: url.map(|url| pull(url).into()),
            head: url.map(|_| AT.clone()),
            answer: answer.map(str::to_owned),
            failed: None,
            seconds: 90,
        };
        Ok(self.co("dev-9").note_shape(self.id(), asked)?)
    }

    /// `url` is for the row Oven.
    fn links_oven(&self, url: &str) -> Outcome {
        let (url, author) = (pull(url), String::new());
        let named = PrRow {
            url: url.clone().into(),
            row: "Oven".into(),
            beside: Vec::new(),
        };
        self.write_as(
            "dev-9",
            PrLinked {
                url: url.into(),
                author,
            },
        )?;
        self.write_as("dev-9", named)
    }
}

/// Breaks: tell the row's own text, which holds the solution; the decisions for the whole task, which drown the question; or
/// leave out what is decided for the row.
#[test]
fn an_architect_reads_what_the_row_gives_and_what_is_decided_of_it() -> Outcome {
    let desk = desk()?;
    let task = desk.task.clone();
    let level = |rows: &[&str]| -> Outcome<Option<Reach>> {
        let rows = rows
            .iter()
            .map(|row| row.parse())
            .collect::<Result<_, _>>()?;
        let task = task.parse()?;
        Ok(Some(Reach::of(Level::Task { task, rows }, Ends::Task)?))
    };
    let repository = |repo: &str| -> Outcome<Option<Reach>> {
        Ok(Some(Reach::of(
            Level::Repository(repo.parse()?),
            Ends::Replaced,
        )?))
    };
    let own = pull(ONE).repo.to_string();
    desk.store().root().decide(
        &task,
        &[
            ("P-0001", "the grate stays iron", level(&["Oven"])?),
            ("P-0002", "the door is blue", level(&["Door"])?),
            ("P-0003", "all work ends in May", level(&[])?),
            ("P-0004", "no wood is painted", repository(&own)?),
            ("P-0005", "elsewhere it is", repository("acme/elsewhere")?),
        ],
    )?;
    desk.links_oven(ONE)?;
    let file = |name: &str, patch: Option<String>| FileDiff {
        filename: name.into(),
        status: "modified".into(),
        previous_filename: None,
        blob: None,
        patch,
        changes: 1,
    };
    let files = [
        file("src/long.rs", Some("+soot".repeat(50_000))),
        file("src/grate.rs", Some("@@ -1 +1 @@\n-still\n+turns".into())),
        file("grate.png", None),
    ];
    let pr = pull(ONE);
    let code = Looked::Code {
        pr: &pr,
        head: &AT,
        files: &files,
    };
    let text = desk.posed("dev-9", "Oven", code)??;
    for said in [
        "- what: Bread is baked at any hour.",
        "- gives: Fresh bread.",
        "- the grate stays iron\n",
        "- no wood is painted\n",
        "\nsrc/long.rs (modified): its lines are not shown here.\n",
        "\nsrc/grate.rs (modified):\n@@ -1 +1 @@\n-still\n+turns\n",
        "\ngrate.png (modified): its lines are not shown here.\n",
        "Read the code.",
    ] {
        assert!(text.contains(said), "{said} is missing in:\n{text}");
    }
    for left in ["by hand", "blue", "May", "elsewhere", "Read the shape."] {
        assert!(!text.contains(left), "{left} stands in:\n{text}");
    }
    let words = desk.posed("dev-9", "Oven", words("A grate that turns."))??;
    for said in [
        "A grate that turns.",
        "as it is today. This shape is not in it.",
        "The shape is for: src/oven\n",
        "Read the shape.",
    ] {
        assert!(words.contains(said), "{said} is missing in:\n{words}");
    }
    Ok(())
}

/// Breaks: let anybody ask; keep the architects from it, who review the row; ask twice at one moment, or never on
/// the code of a second request; or never again where no answer came in time; or let whoever wrote the code ask again after
/// each push, or an architect at the same commit.
#[test]
fn the_owner_of_a_row_asks_once_at_each_moment() -> Outcome {
    let desk = desk()?;
    let words = words("A grate that turns.");
    let refused = |key, row, looked| -> Outcome<String> {
        Ok(desk.posed(key, row, looked)?.err().unwrap_or_default())
    };
    assert!(refused("dev-3", "Oven", words)?.contains("only who has row Oven"));
    assert!(refused("dev-9", "Roof", words)?.contains("does not say in plain words"));
    desk.answered(None, None)?;
    assert!(
        desk.posed("dev-9", "Oven", words)?.is_ok(),
        "no answer came"
    );
    assert!(
        desk.posed("arch-5", "Oven", words)?.is_ok(),
        "an architect reviews it"
    );
    desk.answered(None, Some(ANOTHER))?;
    assert!(refused("dev-9", "Oven", words)?.contains("it is asked once"));
    let pr = pull(ONE);
    let code = Looked::Code {
        pr: &pr,
        head: &AT,
        files: &[],
    };
    assert!(refused("dev-9", "Oven", code)?.contains("is not for row Oven"));
    desk.links_oven(ONE)?;
    assert!(
        desk.posed("dev-9", "Oven", code)?.is_ok(),
        "the other moment"
    );
    desk.answered(Some(ONE), Some(ANOTHER))?;
    for key in ["dev-9", "arch-5"] {
        assert!(refused(key, "Oven", code)?.contains("it is asked once"));
    }
    let pushed = Looked::Code {
        pr: &pr,
        head: &PUSHED,
        files: &[],
    };
    assert!(refused("dev-9", "Oven", pushed)?.contains("it is asked once"));
    assert!(
        desk.posed("arch-5", "Oven", pushed)?.is_ok(),
        "an architect judges that the shape is another one"
    );
    desk.links_oven(LATER)?;
    let later = pull(LATER);
    let code = Looked::Code {
        pr: &later,
        head: &AT,
        files: &[],
    };
    assert!(desk.posed("dev-9", "Oven", code)?.is_ok(), "other code");
    Ok(())
}

/// Breaks: say that nobody looked at a commit that has its answer; show the answer about another commit, or a try that
/// brought none; or tell it to whoever has nothing to do with the row.
#[test]
fn the_answer_about_a_commit_is_there_for_whoever_may_ask() -> Outcome {
    let desk = desk()?;
    desk.links_oven(ONE)?;
    let pr = pull(ONE);
    let at = |key: &str, head: &Sha| -> Outcome<Result<Option<String>, String>> {
        let told = desk.co(key).looked_at(desk.id(), "Oven", (&pr, head));
        Ok(told
            .map(|told| told.and_then(|told| told.asked.answer))
            .map_err(|error| error.to_string()))
    };
    desk.answered(Some(ONE), None)?;
    assert_eq!(at("dev-9", &AT)?, Ok(None), "no answer came");
    desk.answered(Some(ONE), Some(ANOTHER))?;
    desk.answered(Some(ONE), None)?;
    for key in ["dev-9", "arch-5"] {
        assert_eq!(at(key, &AT)?, Ok(Some(ANOTHER.to_owned())), "{key}");
        assert_eq!(at(key, &PUSHED)?, Ok(None), "{key}");
    }
    let refused = at("dev-3", &AT)?.err().unwrap_or_default();
    assert!(refused.contains("only who has row Oven"), "{refused}");
    Ok(())
}

/// Breaks: read a shape against a repository that the row does not name; or refuse a row that names none, or keep silent
/// about it.
#[test]
fn a_shape_is_read_against_the_repositories_that_the_row_names() -> Outcome {
    let desk = desk()?;
    let read = |row: &str| -> Outcome<Reads> {
        Ok(desk.co("dev-9").repos_to_read(desk.id(), row)?)
    };
    let asked = |row: &str, reads: &Reads| {
        let shape = "A quiet hinge.";
        desk.posed("dev-9", row, Looked::Words { shape, reads })
    };
    let untold = "Nothing tells which of them the shape is for";
    let more = ReposAdded {
        repos: vec![SECOND_REPO.to_owned()],
    };
    desk.write_as("manager", more)?;
    let both = repositories(&[REPO, SECOND_REPO]);
    let all = read("Oven")?;
    assert_eq!((&all.repos, all.told), (&both, false));
    let text = asked("Oven", &all)??;
    assert!(text.contains(untold), "{text}");
    let named = PLAN
        .replace("src/oven", &format!("{SECOND_REPO}: src/oven"))
        .replace(
            "src/door",
            &format!("{REPO}: src/door; {SECOND_REPO}: src/bell"),
        );
    fs::write(desk.path("plan.md"), named)?;
    let second = repositories(&[SECOND_REPO]);
    assert_eq!(read("Oven")?.repos, second);
    let named = read("Door")?;
    assert_eq!((&named.repos, named.told), (&both, true));
    let text = asked("Door", &named)??;
    assert!(!text.contains(untold), "{text}");
    let holds = format!("each in a folder of its full name: {REPO}, {SECOND_REPO}.");
    assert!(text.contains(&holds), "{text}");
    Ok(())
}

/// Breaks: have the daemon start an agent on the code of somebody outside the staff; leave a request to it that nobody can
/// be asked about, and its architect is never called; name the first row though it says nothing in plain words; or refuse
/// the daemon, which is no member.
#[test]
fn the_daemon_asks_about_the_code_of_the_staff_alone() -> Outcome {
    let desk = desk()?;
    let (one, later) = (pull(ONE), pull(LATER));
    let asks = |url| -> Outcome<(Asks, Option<String>)> {
        let store = desk.store();
        let task = store.load(desk.id().as_str())?;
        let shipped = desk.co("dev-9");
        let daemon = Company::watcher(shipped.config, shipped.build, store);
        Ok((
            daemon.asks_about(&task, url)?,
            daemon.row_to_ask(&task, url)?,
        ))
    };
    let rows = |url: &str, row: &str, beside: &[&str]| -> Outcome {
        desk.links_oven(url)?;
        let named = PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: beside.iter().map(|&row| row.to_owned()).collect(),
        };
        desk.write_as("dev-9", named)
    };
    rows(ONE, "Roof", &[])?;
    assert_eq!(asks(&one)?, (Asks::Nobody, None));
    rows(ONE, "Roof", &["Oven"])?;
    assert_eq!(asks(&one)?, (Asks::Daemon, Some("Oven".to_owned())));

    let shipped = desk.co("dev-9");
    let daemon = Company::watcher(shipped.config, shipped.build, desk.store());
    let code = Looked::Code {
        pr: &one,
        head: &AT,
        files: &[],
    };
    daemon.pose(&desk.shapes()?, desk.id(), "Oven", code)?;

    rows(LATER, "Oven", &[])?;
    let outside = PrOutside {
        url: later.clone(),
        author: "grace".to_owned(),
    };
    desk.write_as("dev-9", outside)?;
    assert_eq!(asks(&later)?, (Asks::Member, Some("Oven".to_owned())));
    Ok(())
}

/// Breaks: say nothing of a try that brought no answer; show it although an answer came before it; or pass over that the
/// request stands at another commit now.
#[test]
fn an_architects_call_says_in_a_line_what_came_of_the_question() -> Outcome {
    let desk = desk()?;
    desk.links_oven(ONE)?;
    let line = |head| -> Outcome<Option<String>> {
        let task = desk.store().load(desk.id().as_str())?;
        Ok(ToldInCall::of(&task, &pull(ONE), head).map(|told| told.to_string()))
    };
    assert_eq!(line(&AT)?, None, "nobody asked");
    desk.answered(Some(ONE), None)?;
    let asked =
        "- **An architect with an empty memory was asked about its design at `aaaaaaa`";
    assert_eq!(
        line(&AT)?,
        Some(format!("{asked}:** no answer came: no reason is known."))
    );
    desk.answered(Some(ONE), Some(ANOTHER))?;
    desk.answered(Some(ONE), None)?;
    let whole = "The questions of your role show the whole answer.";
    let object = "the fire; falls away: the night rule; costs: a day";
    assert_eq!(
        line(&PUSHED)?,
        Some(format!(
            "{asked}, and the request has moved since:** it proposes another main object, {object}. You judge that. {whole}"
        ))
    );
    desk.answered(Some(ONE), Some("Another main object: none"))?;
    assert_eq!(
        line(&AT)?,
        Some(format!(
            "{asked}:** it proposes no other main object. {whole}"
        ))
    );
    Ok(())
}

/// Breaks: refuse an answer that was paid for since it quotes a credential, so that it is asked and paid for again; or cut
/// only the line that is known for one, and keep what stands below it, as a key's body does.
#[test]
fn an_answer_that_quotes_a_credential_is_kept_without_its_words() -> Outcome {
    let desk = desk()?;
    let quotes = |answer: String| ShapeAsked {
        row: "Oven".into(),
        pr: None,
        head: None,
        answer: Some(answer),
        failed: None,
        seconds: 90,
    };
    let mut co = desk.co("dev-9");
    let asked = quotes(format!("It holds\n{}\nits body\n{ANOTHER}", token()));
    assert_eq!(
        co.note_shape(desk.id(), asked.clone()).refused(),
        HOLDS_TOKEN
    );
    let kept = co.without_credentials(asked);
    assert_alike!(
        kept,
        quotes(
            "The answer held a credential, so its words are left out, and so is another main object if it named one."
                .into()
        )
    );
    co.note_shape(desk.id(), kept)?;
    let again = desk.posed("dev-9", "Oven", words("A grate that turns."))?;
    assert!(
        again
            .err()
            .is_some_and(|why| why.contains("it is asked once"))
    );
    Ok(())
}

/// Breaks: settle an answer twice; or ask the next time as if the proposal had not been refused.
#[test]
fn a_proposal_that_is_not_taken_is_told_to_the_next_architect() -> Outcome {
    let desk = desk()?;
    let none = desk
        .co("dev-9")
        .settle_shape(desk.id(), "Oven", None)
        .refused();
    assert!(none.contains("no answer about row Oven"), "{none}");
    desk.answered(None, Some(ANOTHER))?;
    let settled =
        desk.co("dev-9")
            .settle_shape(desk.id(), "Oven", Some("the fire is rented"))?;
    let refused = ShapeSettled {
        row: "Oven".into(),
        pr: None,
        refused: Some("the fire is rented".into()),
    };
    assert_alike!(settled, refused);
    desk.co("dev-9")
        .settle_shape(desk.id(), "Oven", None)
        .refused();
    desk.links_oven(ONE)?;
    let pr = pull(ONE);
    let text = desk.posed(
        "dev-9",
        "Oven",
        Looked::Code {
            pr: &pr,
            head: &AT,
            files: &[],
        },
    )??;
    let told = "- Not taken: the fire; falls away: the night rule; costs: a day. Why: the fire is rented\n";
    assert!(text.contains(told), "{text}");
    Ok(())
}

/// Breaks: say it of a small row where no architect agrees the route; keep silent of a large one; or say it once the shape
/// was asked about.
#[test]
fn a_taker_reads_of_the_question_where_an_architect_agrees() -> Outcome {
    let desk = desk()?;
    let hint = |name: &str| -> Outcome<String> {
        let task = desk.store().reading().load(&desk.task)?;
        let rows = desk.store().reading().plan(&desk.task)?.rows();
        let row = rows.iter().find(|row| row.id() == name).ok_or("the row")?;
        Ok(desk.co("dev-9").asks_words(&task, row)?)
    };
    assert_eq!(hint("Door")?, "", "no architect agrees");
    assert!(!hint("Oven")?.is_empty(), "it is large");
    let routed = Routed {
        route: RouteName::Direct,
        answers: Default::default(),
        agree: vec![ARCHITECT.to_owned()],
        note: String::new(),
    };
    desk.write_as("manager", routed)?;
    let told = hint("Door")?;
    assert!(
        told.contains("`co shape ask T-0001 Door --body-file"),
        "{told}"
    );
    assert!(hint("Oven")?.contains("--to <the architect>"));
    desk.answered(None, Some(ANOTHER))?;
    assert_eq!(hint("Oven")?, "");
    Ok(())
}

/// Breaks: name a row that has a request; one that was asked about; or another member's.
#[test]
fn who_asks_an_architect_hears_of_its_row_without_a_request() -> Outcome {
    let desk = desk()?;
    let beside = |key: &str| -> Outcome<String> { Ok(desk.co(key).asks_beside()?) };
    assert!(beside("dev-9")?.contains("`co shape ask T-0001 "));
    assert_eq!(beside("dev-3")?, "", "it has no row");
    let linked = PrRow {
        url: pull(ONE).into(),
        row: "Door".into(),
        beside: vec!["Roof".into()],
    };
    desk.write_as("dev-9", linked)?;
    assert!(beside("dev-9")?.contains("`co shape ask T-0001 Oven "));
    desk.answered(None, Some(ANOTHER))?;
    assert_eq!(beside("dev-9")?, "");
    Ok(())
}

/// Breaks: keep silent about why no answer came; or read an answer that was cut, or one without the last line, as a shape that is good.
#[test]
fn an_answer_says_what_its_none_is_worth() -> Outcome {
    let task = "T-0001".parse()?;
    let told = |answer: Option<&str>| {
        let asked = ShapeAsked {
            row: "Oven".into(),
            pr: None,
            head: None,
            answer: answer.map(str::to_owned),
            failed: Some("claude: the limit of its money.".into()),
            seconds: 240,
        };
        Told {
            task: &task,
            asked: &asked,
            open: true,
        }
        .to_string()
    };
    assert!(told(None).starts_with(
        "No answer about T-0001/Oven came in 240 s: claude: the limit of its money. That"
    ));
    let none = told(Some("Fine.\nAnother main object: none\n"));
    assert!(none.contains("is no proof that a shape is good"), "{none}");
    assert!(
        told(Some(ANOTHER))
            .starts_with("**Another main object for T-0001/Oven:** the fire;")
    );
    Ok(())
}
