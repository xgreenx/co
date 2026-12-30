//! `co shape` from the question to what becomes of the answer, an `sh` script standing in for claude.

use std::{
    path::Path,
    thread,
    time::Duration,
};

use co_cli::cmd::{
    company::{
        LookTurns,
        Today,
    },
    daemon::designs::{
        FreshAsks,
        ToldDesigns,
    },
};
use co_core::{
    Sha,
    ShapeAsked,
    company::REPOSITORY,
};
use co_fixtures::{
    Program as _,
    github::{
        Answer,
        Repo as _,
        ScriptedGh,
    },
};
use co_github::{
    Copies,
    Mirrors,
};
use co_roles::roles::AGENTS;
use co_store::{
    roster::Began,
    settings::Settings,
};
use co_usage::Jobs;
use co_watch::{
    calls::{
        Design,
        KnowsDesigns as _,
        WaitsForDesign,
    },
    designasks::{
        AsksDesigns as _,
        Came,
    },
};

use super::*;
use crate::pr::NEW;

const PLAN: &str = "| row | owner | files | what | gives | state | points |\n|---|---|---|---|---|---|---|\n\
    | Oven | dry-developer | $OWN: src/oven | Bread is baked at any hour. | Fresh bread. | open | 5 |\n";
/// Keeps its arguments and the question, and answers with `answer` beside it.
const CLAUDE: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$@" > "$here/argv"
cat > "$here/asked"
cat "$here/answer"
"#;
/// `gh`, which knows one request.
const GH: &str = r#"#!/bin/sh
case "$*" in
"pr view "*) echo '{"url":"$URL","headRefOid":"$HEAD","baseRefName":"main","baseRefOid":"$HEAD","author":{"login":"ada"},"changedFiles":1,"state":"OPEN","headRefName":"oven","isDraft":false}' ;;
*) echo "no stand-in for gh $*" >&2; exit 1 ;;
esac
"#;

/// What claude prints when it answers `text`.
fn printed(text: &str) -> String {
    format!(
        r#"{{"type":"result","is_error":false,"result":"{text}","modelUsage":{{"claude-opus-5-5":{{"inputTokens":2,"outputTokens":40,"cacheReadInputTokens":0,"cacheCreationInputTokens":0,"webSearchRequests":0,"costUSD":0.7}}}},"total_cost_usd":0.7}}"#
    )
}

impl Desk {
    /// `co <args>` of the row's owner, claude being the script in `bin`.
    fn shaped(&self, bin: &Path, args: &[impl AsRef<str>]) -> Result<String, Refusal> {
        let mut env = self.env("developer");
        let path = format!("{}:/bin:/usr/bin", bin.display());
        env.0.insert("PATH".into(), path.into());
        let mut out = Vec::new();
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&self.build), SystemClock),
            out: &mut out,
        };
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        assert_eq!(ctx.run(action(&args))?, ExitCode::SUCCESS);
        Ok(String::from_utf8(out).expect("text"))
    }
}

impl Desk {
    /// The row Oven is its developer's, claude's stand-in answers `answer`, and an architect is on the staff.
    fn with_oven(answer: &str) -> Desk {
        let desk = Desk::new();
        desk.plans(&PLAN.replace("$OWN", &REPOSITORY));
        let by = session("local_developer");
        let written = desk
            .case
            .folder
            .append(desk.task(), &by, takes("Oven"), None);
        written.expect("the take");
        let main = desk.case.folder.suite().root();
        git(main, &["init", "-q", "-b", "main"]);
        git(main, &["commit", "-q", "--allow-empty", "-m", "main"]);
        git(main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let bin = desk.bin();
        fs::create_dir_all(&bin).expect("a folder");
        bin.join("claude").script(CLAUDE).expect("claude");
        fs::write(bin.join("answer"), printed(answer)).expect("an answer");
        desk.case.hire("arch-5", "architect");
        desk
    }

    /// Where the programs stand, and what claude's stand-in keeps.
    fn bin(&self) -> PathBuf {
        self.case.home.path().join("bin")
    }

    /// main's newest commit holds the architect's card, which nobody asked for yet; the checkout holds another text.
    fn with_card(self) -> Desk {
        let main = self.case.folder.suite().root();
        // The desk has a link to the sample's roles there.
        fs::remove_file(main.join(".claude")).expect("the link");
        fs::create_dir_all(main.join(AGENTS)).expect("a folder");
        let card = main.join(AGENTS).join("architect.md");
        fs::write(&card, "You are an architect.").expect("a card");
        git(main, &["add", AGENTS]);
        git(main, &["commit", "-q", "-m", "the card"]);
        git(main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        fs::write(&card, "Not merged yet.").expect("another card");
        self
    }

    /// The question about the shape in words, whose answer goes to `member`.
    fn words_to(&self, member: &str) -> Result<String, Refusal> {
        let words = self.saved("shape.md", "A grate that turns.");
        let task = self.task();
        let ask = [
            "shape",
            "ask",
            task,
            "Oven",
            "--body-file",
            &words,
            "--to",
            member,
        ];
        self.shaped(&self.bin(), &ask)
    }
}

/// Breaks: ask with another card than the architect's of main's newest commit, or only once somebody laid it; keep
/// no answer, and the same question is asked again; send the architect the shape without the answer, or somebody else both; or keep silent about a proposal that nobody settled.
#[test]
fn an_owner_asks_about_a_shape_and_says_what_becomes_of_the_answer() {
    let desk = Desk::with_oven(
        "Fine.\\nAnother main object: the fire; falls away: the night rule; costs: a day",
    );
    let nobody = desk.words_to("dry-developer").expect_err("a member");
    assert!(nobody.to_string().contains("no member by name"), "{nobody}");

    let refused = desk.words_to("architect").expect_err("no card is there");
    assert!(refused.to_string().contains("architect.md"), "{refused}");
    let desk = desk.with_card();

    let told = desk.words_to("architect").expect("an answer");
    assert!(told.contains("**Another main object for"), "{told}");
    let sent = desk.sent.inbox("architect").concat();
    assert!(
        sent.starts_with("A grate that turns.\n")
            && sent.contains("**Another main object"),
        "{sent}"
    );
    let noted =
        |name: &str| fs::read_to_string(desk.bin().join(name)).expect("claude ran");
    assert!(noted("argv").contains("\nYou are an architect.\n"));
    assert!(noted("asked").contains("A grate that turns."));
    let again = desk.words_to("architect").expect_err("it was asked");
    assert!(again.to_string().contains("it is asked once"), "{again}");

    let not = ["shape", "not", desk.task(), "Oven", "the fire is rented"];
    assert_eq!(
        desk.shaped(&desk.bin(), &not).expect("noted"),
        "Noted: not taken.\n"
    );
}

/// Break: send it to the role all the same, and it waits for whoever of the role is free at work of their own; or to the place
/// where no chat comes to it.
#[test]
fn a_shape_waits_in_a_place_of_its_own_where_an_architect_s_chat_comes_to_it() {
    let desk = Desk::with_oven("Fine.\\nAnother main object: none").with_card();
    // A write through a link would change the sample of all tests.
    for (file, text) in [
        (
            "exchange.toml",
            "for = [\"architect\"]\nbegins = \"begins.jsonl\"\n".to_owned(),
        ),
        (
            "routing.toml",
            fs::read_to_string(desk.build.join("routing.toml"))
                .expect("the routing")
                .replacen("fresh_start = [\"dev-2\"]", "fresh_start = \"all\"", 1),
        ),
    ] {
        fs::remove_file(desk.build.join(file)).expect("the link");
        fs::write(desk.build.join(file), text).expect("a setting");
    }
    desk.case.staff(Change::Began(Began {
        at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
        session: "local_arch-5".to_owned(),
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-000000000001".to_owned(),
        empty: true,
    }));
    desk.words_to("architect").expect("an answer");
    assert_eq!(desk.sent.inbox("architect"), [""; 0]);
    let place = format!("architect/research/{}/Oven", desk.task());
    assert_eq!(desk.sent.inbox(&place).len(), 1);
}

/// The folder of a test stands at no commit of the request. Break: ask about the code without a look at where the folder
/// stands, and the architect judges other code.
#[test]
fn code_is_asked_about_only_from_a_folder_at_its_head() {
    let desk = Desk::with_oven("Another main object: none").with_card();
    let gh = GH.replace("$URL", NEW).replace("$HEAD", &"a".repeat(40));
    desk.bin().join("gh").stand_in(&gh).expect("gh");
    let ask = ["shape", "ask", desk.task(), "Oven", "--code", NEW];
    let refused = desk.shaped(&desk.bin(), &ask);
    let refused = refused.expect_err("another commit").to_string();
    assert!(
        refused.contains(&format!("check {NEW} out here at aaaaaaa first")),
        "{refused}"
    );
    assert!(!desk.bin().join("argv").exists(), "claude started");
}

/// Breaks: print or send a credential that the answer quotes, or refuse the answer for it; or lose the answer where its
/// price can't be written down. Each time it would be paid for again.
#[test]
fn an_answer_that_was_paid_for_is_kept_without_its_credential() {
    let token = format!("ghp_{}", "a".repeat(36));
    let desk =
        Desk::with_oven(&format!("It holds {token}\\nAnother main object: the fire"))
            .with_card();
    let env = desk.env("developer");
    let company = co_cli::Company::new(&env, Build::at(&desk.build), SystemClock);
    let members = company.members_dir().expect("the members");
    let state = company.state_dir().expect("the state");
    let jobs = Jobs::of(&members, &state).log("local_developer");
    fs::create_dir_all(jobs).expect("a folder in the way of the price");

    let told = desk.words_to("architect").expect("an answer");
    let sent = desk.sent.inbox("architect").concat();
    for text in [&told, &sent] {
        assert!(
            text.contains("The answer held a credential") && !text.contains(&token),
            "{text}"
        );
    }
    let again = desk.words_to("architect").expect_err("it was asked");
    assert!(again.to_string().contains("it is asked once"), "{again}");
}

/// The request 7 of `acme/station` for the row Oven, whose code an architect with an empty memory reads.
struct Station {
    desk: Desk,
    head: Sha,
    of: WaitsForDesign,
    /// Tells where it stands, once for each question.
    github: ScriptedGh,
}

impl Station {
    fn new(answer: &str) -> Station {
        let desk = Desk::with_oven(answer);
        let origin = desk.case.home.path().join("origin/acme/station.git");
        fs::create_dir_all(origin.join("src")).expect("a folder");
        origin.init("main");
        fs::write(origin.join("src/grate.rs"), "still").expect("written");
        let base = origin.commit_all("start");
        fs::write(origin.join("src/grate.rs"), "turns").expect("written");
        let head: Sha = origin
            .commit_all("the grate turns")
            .parse()
            .expect("a commit");
        let pr = pull("https://github.com/acme/station/pull/7");
        let linked = PrLinked {
            url: pr.clone().into(),
            author: String::new(),
        };
        let row = PrRow {
            url: pr.clone().into(),
            row: "Oven".into(),
            beside: Vec::new(),
        };
        let by = session("local_developer");
        for event in [linked.into(), row.into()] {
            let written = desk.case.folder.append(desk.task(), &by, event, None);
            written.expect("the link");
        }
        let of = WaitsForDesign {
            pr,
            task: desk.task().to_owned(),
            author: "local_developer".to_owned(),
        };
        let told = format!(
            r#"{{"url":"{}","headRefOid":"{head}","baseRefName":"main","baseRefOid":"{base}","author":{{"login":"ada"}},"changedFiles":1,"state":"OPEN","headRefName":"next","isDraft":false}}"#,
            of.pr
        );
        let github = ScriptedGh::new(&[(); 3].map(|()| Answer::ok(told.clone())));
        Station {
            desk,
            head,
            of,
            github,
        }
    }

    fn settings(&self) -> Settings {
        Settings::of(&Build::at(&self.desk.build)).expect("settings")
    }

    fn jobs(&self) -> Jobs {
        let home = self.desk.case.home.path();
        Jobs::of(&home.join("members"), &home.join("state"))
    }

    fn turns(&self) -> LookTurns {
        LookTurns::of(&self.desk.case.home.path().join("members"))
    }

    /// What came of the question, which no answer stood in the way of.
    fn asked(&self) -> ShapeAsked {
        match self.asks().ask(&self.of) {
            Came::Asked(came) => came.asked,
            Came::Stood => panic!("nobody asked before"),
        }
    }

    fn asks(&self) -> FreshAsks {
        let home = self.desk.case.home.path();
        let mut env = self.desk.env("developer");
        let path = format!("{}:/bin:/usr/bin", self.desk.bin().display());
        env.0.insert("PATH".into(), path.into());
        FreshAsks {
            store: Arc::clone(self.desk.case.folder.shared()),
            settings: self.settings(),
            github: Arc::new(self.github.gh()),
            copies: Arc::new(Copies::of(Mirrors {
                folder: home.join("copies"),
                source: Source {
                    address: format!("file://{}/", home.join("origin").display()),
                    protocol: "file",
                    login: FetchLogin::Nobody,
                    checkouts: Default::default(),
                },
                forks: Arc::default(),
            })),
            jobs: self.jobs(),
            turns: self.turns(),
            main: self.desk.case.folder.suite().root().to_owned(),
            home: Home::at(home),
            env,
        }
    }

    /// What the calls know of it, in a daemon that asks or in one that does not.
    fn design(&self, asks: bool) -> Design {
        let told = ToldDesigns {
            store: Arc::clone(self.desk.case.folder.shared()),
            settings: self.settings(),
            asks,
        };
        told.design(&self.of.task, &self.of.pr, &self.head)
    }
}

/// Breaks: have the architect read another commit, or a folder that is there after it; leave the change out of what it is
/// told; count the price for nobody; let a copy's daemon wait for an answer that nobody asks for; or ask again.
#[test]
fn the_daemon_has_the_code_of_a_request_read_and_keeps_the_answer() {
    let station = Station::new("Fine.\\nAnother main object: the fire");
    let bin = station.desk.bin();
    let reads = CLAUDE.replace(
        "cat > ",
        "cat src/grate.rs > \"$here/read\"\npwd > \"$here/at\"\ncat > ",
    );
    bin.join("claude").script(&reads).expect("claude");
    assert_eq!(station.design(false), Design::Unasked);
    assert_eq!(station.design(true), Design::Waits);
    let failed = station.asked();
    let why = failed.failed.as_deref().unwrap_or_default();
    assert!(why.contains("architect.md"), "{why}");
    assert_eq!(
        (failed.row.as_str(), failed.head),
        ("Oven", Some(station.head.clone()))
    );

    let station = Station {
        desk: station.desk.with_card(),
        ..station
    };
    let asks = station.asks();
    let asked = station.asked();
    assert_eq!(asked.proposes(), Some("the fire"), "{asked:?}");
    let noted = |name: &str| fs::read_to_string(bin.join(name)).expect("claude ran");
    assert_eq!(noted("read"), "turns");
    assert!(noted("asked").contains("-still\n"), "{}", noted("asked"));
    assert!(
        !Path::new(noted("at").trim()).exists(),
        "its folder is gone"
    );
    let counted = fs::read_to_string(station.jobs().log("local_developer"));
    assert_eq!(counted.expect("the price").lines().count(), 1);

    asks.note(&station.of, &asked).expect("kept");
    let Design::Told(line) = station.design(true) else {
        panic!("it is answered");
    };
    assert!(
        line.contains("it proposes another main object, the fire."),
        "{line}"
    );
    fs::remove_file(bin.join("argv")).expect("claude ran");
    assert!(matches!(asks.ask(&station.of), Came::Stood));
    assert!(!bin.join("argv").exists(), "claude started again");
}

/// Breaks: pay for a second look at a commit that the daemon had looked at; or want a clone at it for an answer that is
/// there.
#[test]
fn a_member_reads_the_answer_that_the_daemon_got_about_the_same_commit() {
    let station = Station::new("Fine.\\nAnother main object: the fire");
    let station = Station {
        desk: station.desk.with_card(),
        ..station
    };
    station
        .asks()
        .note(&station.of, &station.asked())
        .expect("kept");
    let bin = station.desk.bin();
    fs::remove_file(bin.join("argv")).expect("claude ran");
    let url = station.of.pr.to_string();
    let gh = GH
        .replace("$URL", &url)
        .replace("$HEAD", station.head.as_str());
    bin.join("gh").stand_in(&gh).expect("gh");
    let ask = ["shape", "ask", station.desk.task(), "Oven", "--code", &url];
    let told = station.desk.shaped(&bin, &ask).expect("the answer");
    assert!(
        told.contains("this answer stands:")
            && told.contains("**Another main object for T-0001/Oven:** the fire"),
        "{told}"
    );
    assert!(!bin.join("argv").exists(), "claude started again");
}

/// Break: start a question while another one about the request runs, and both are paid for.
#[test]
fn a_question_waits_for_the_one_that_runs_and_takes_its_answer() {
    let station = Station::new("Fine.\\nAnother main object: the fire");
    let station = Station {
        desk: station.desk.with_card(),
        ..station
    };
    let first = station.asks().ask(&station.of);
    let Came::Asked(first) = first else {
        panic!("nobody asked before");
    };
    let mut said = false;
    let refused = station
        .turns()
        .take_within(&station.of.pr, Duration::ZERO, || {
            said = true;
            Ok(())
        });
    let refused = refused
        .expect_err("the first one is not written")
        .to_string();
    assert!(said && refused.contains("ask again later"), "{refused}");
    let bin = station.desk.bin();
    fs::remove_file(bin.join("argv")).expect("claude ran");

    let asks = station.asks();
    thread::scope(|scope| {
        let second = scope.spawn(|| asks.ask(&station.of));
        asks.note(&station.of, &first.asked).expect("kept");
        drop(first);
        assert!(matches!(second.join().expect("an end"), Came::Stood));
    });
    assert!(!bin.join("argv").exists(), "claude started again");
}

/// Breaks: have the architect read the folder that the command is typed in; or what the main checkout's folder holds
/// beside its main branch.
#[test]
fn a_shape_in_words_is_read_against_the_newest_files_of_the_row_s_repository() {
    let desk = Desk::with_oven("Fine.\\nAnother main object: none").with_card();
    let reads = CLAUDE.replace(
        "cat > ",
        &format!(
            "cat {AGENTS}/architect.md > \"$here/read\"\npwd > \"$here/at\"\ncat > "
        ),
    );
    desk.bin().join("claude").script(&reads).expect("claude");
    desk.words_to("architect").expect("an answer");
    let noted =
        |name: &str| fs::read_to_string(desk.bin().join(name)).expect("claude ran");
    assert_eq!(noted("read"), "You are an architect.");
    let asked = noted("asked");
    let holds = format!("the whole repository {} as it is today", &*REPOSITORY);
    assert!(asked.contains(&holds), "{asked}");
    assert!(
        !Path::new(noted("at").trim()).exists(),
        "its folder is gone"
    );
}

/// Break: keep an empty text as the answer, and the row has had its question.
#[test]
fn an_empty_answer_counts_as_none() {
    let desk = Desk::with_oven("").with_card();
    let told = desk.words_to("architect").expect("a try");
    assert!(told.contains("the answer was empty"), "{told}");
    let answer = printed("Fine.\\nAnother main object: none");
    fs::write(desk.bin().join("answer"), answer).expect("an answer");
    let told = desk.words_to("architect").expect("an answer");
    assert!(told.contains("**No other main object"), "{told}");
}

/// Break: write the answer as it came. The store refuses it three times, and what was paid for is lost.
#[test]
fn the_daemon_keeps_an_answer_without_its_credential() {
    let token = format!("ghp_{}", "a".repeat(36));
    let station =
        Station::new(&format!("It holds {token}\\nAnother main object: the fire"));
    let station = Station {
        desk: station.desk.with_card(),
        ..station
    };
    let asks = station.asks();
    let asked = station.asked();
    assert!(
        asked
            .answer
            .as_deref()
            .is_some_and(|text| text.contains(&token))
    );
    asks.note(&station.of, &asked).expect("kept");

    let task = station.desk.case.folder.shared().shared(&station.of.task);
    let task = task.expect("the task");
    let kept = task.shape_in_code(&station.of.pr).expect("an answer");
    let kept = kept.asked.answer.as_deref().unwrap_or_default();
    assert!(
        kept.contains("The answer held a credential") && !kept.contains(&token),
        "{kept}"
    );
}

/// Breaks: lay two repositories into one folder; or leave out one that did not fetch without a word, and the architect reads less
/// than the question says.
#[test]
fn several_repositories_lie_apart_and_the_question_names_the_missing_one() {
    let home = tempfile::tempdir().expect("a folder");
    let origins = home.path().join("origin");
    for repo in ["acme/station", "acme/track"] {
        let origin = origins.join(format!("{repo}.git"));
        fs::create_dir_all(&origin).expect("a folder");
        origin.init("main");
        fs::write(origin.join("about"), repo).expect("written");
        origin.commit_all("start");
    }
    let repos = ["acme/station", "acme/gone", "acme/track"]
        .map(|repo| repo.parse().expect("a repository"));
    let today = Today {
        source: Source {
            address: format!("file://{}/", origins.display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        },
    };
    let laid = today.laid(&repos).expect("two of them fetch");
    for repo in ["acme/station", "acme/track"] {
        let about = laid.folder.path().join(repo).join("about");
        assert_eq!(fs::read_to_string(about).expect("its file"), repo);
    }
    assert_eq!(
        laid.told(),
        "\nThe files of acme/gone are missing: they did not fetch.\n"
    );
}
