//! The program of a look over models and a search that the test holds.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Condvar,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Repo,
    SystemClock,
    ToolUseId,
    Whole as _,
    company::REPOSITORY,
};
use co_memory::{
    described::{
        Measure,
        Says,
        Text,
        TextKind,
    },
    finder::{
        About,
        Purse,
        Step,
        Who,
        fit::{
            Answered,
            Cause,
            End,
            Fitting,
            Graded,
            Helpers,
            Look,
            Lost,
            Mind,
            Question,
            Quoted as _,
            Readable,
            Report,
            Unanswered,
            Way,
            Weighed,
            WorkState,
        },
    },
};
use co_session::session::Thread;
use jiff::Timestamp;

type Outcomes<T = ()> = Result<T, Box<dyn Error>>;

/// Longer than any look here takes.
pub(crate) const SOON: Duration = Duration::from_secs(20);

/// What was searched for.
#[derive(Debug, PartialEq)]
struct Searched {
    lines: Vec<(Measure, String)>,
    /// How many texts of each line.
    most: usize,
}

/// What answers a look, and what it was asked.
#[derive(Default)]
struct Models {
    /// What the one that reads says; none fails.
    reader: Option<&'static str>,
    /// What the one that sifts the situations says; none never answers.
    situations: Option<&'static str>,
    /// Places that the search finds for each line.
    near: Vec<(usize, f32)>,
    /// What the stronger one says; none fails.
    writer: Option<&'static str>,
    asked: Mutex<Vec<Question>>,
    searched: Mutex<Vec<Searched>>,
}

impl Models {
    /// The question that the stronger one got.
    fn read(&self) -> Option<String> {
        let asked = self.asked.lock().whole();
        let strong = asked.iter().find(|one| matches!(one.mind, Mind::Strong(_)));
        strong.map(|one| one.asks.clone())
    }
}

impl Helpers for Models {
    fn ask(&self, question: &Question) -> Result<Answered, Unanswered> {
        self.asked.lock().whole().push(question.clone());
        let says = match (&question.mind, question.schema) {
            (Mind::Strong(_), _) => self.writer,
            (Mind::Quick, Some(_)) => self.reader,
            (Mind::Quick, None) => match self.situations {
                Some(says) => Some(says).filter(|says| !says.is_empty()),
                None => {
                    // Nothing ever wakes it.
                    let (never, held) = (Condvar::new(), Mutex::new(()));
                    drop(never.wait_while(held.lock().whole(), |()| true));
                    None
                }
            },
        };
        let failed = Unanswered {
            lost: Lost::Failed(Cause::Model),
            dollars: 0.25,
        };
        let text = says.ok_or(failed)?.to_owned();
        Ok(Answered { text, dollars: 0.5 })
    }

    fn nearest(
        &self,
        _: &[Readable],
        lines: &[(Measure, String)],
        most: usize,
    ) -> Result<Vec<Vec<(usize, f32)>>, Unanswered> {
        self.searched.lock().whole().push(Searched {
            lines: lines.to_vec(),
            most,
        });
        Ok(lines.iter().map(|_| self.near.clone()).collect())
    }

    /// What stands in `/shops/<name>` or `$HOME/<name>` is of `acme/<name>`, and what stands in `/records` of the company's own.
    fn repository(&self, path: &str) -> Option<Repo> {
        if path.starts_with("/records") {
            return REPOSITORY.parse().ok();
        }
        let below = ["/shops/", "$HOME/"];
        let name = below.iter().find_map(|root| path.strip_prefix(root))?;
        let name = name.split('/').next()?;
        format!("acme/{name}").parse().ok()
    }
}

fn text(nth: usize, words: &str) -> Readable {
    Readable {
        text: Text {
            id: format!("N-{nth}"),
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
        },
        when: Vec::new(),
        gist: String::new(),
        holds: None,
    }
}

/// A look by `ways` over ten texts, which ends after `within`.
pub(crate) fn look(ways: &[Way], within: Duration) -> Look {
    let texts = (0..10).map(|nth| text(nth, &format!("Oven {nth} stays on all night.")));
    Look {
        about: About::Call {
            id: ToolUseId("toolu_1".to_owned()),
            tool: "Bash".to_owned(),
            input: r#"{"command":"oven off"}"#.to_owned(),
            failed: false,
        },
        state: WorkState {
            role: Some("baker".to_owned()),
            thread: Thread::Main,
            transcript: None,
            length: 0,
            at: Timestamp::now(),
        },
        texts: texts.collect(),
        ways: ways.iter().copied().collect(),
        writer: Some("strong-1".to_owned()),
        without: BTreeSet::new(),
        rests: BTreeSet::new(),
        folder: PathBuf::new(),
        jobs: PathBuf::new(),
        ends: Timestamp::now() + within,
    }
}

fn fitting(look: Look, models: &Arc<Models>) -> Fitting {
    look.fitting(Arc::<Models>::clone(models), &SystemClock)
}

/// The places come by turns, each once, six at the most; the report names the others too. Breaks: put one way's finds before the
/// other's; hand a text over twice; or leave the places of a way with few finds empty.
#[test]
fn the_ways_take_turns() -> Outcomes {
    let models = Arc::new(Models {
        reader: Some(
            r#"{"found":[{"n":5,"words":"Oven 5 stays on","do":""},{"n":1,"words":"Oven 1 stays","do":""},{"n":6,"words":"Oven 6 stays","do":""},
                {"n":7,"words":"Oven 7 stays","do":""},{"n":8,"words":"Oven 8 stays","do":""},{"n":9,"words":"Oven 9 stays","do":""},
                {"n":2,"words":"Another line","do":""},{"n":99,"words":"Oven","do":""}]}"#,
        ),
        situations: Some("None but these:\n1, 3, 9"),
        near: vec![(0, 0.9), (4, 0.8), (1, 0.7)],
        writer: Some(r#"{"memories":[]}"#),
        ..Models::default()
    });
    let asked = look(&[Way::Situations, Way::Reader], SOON);
    let Fitting { bears, report, .. } = fitting(asked, &models);
    assert!(bears.is_empty());
    assert!(!report.is_failed(), "that none bears is an answer");
    let read = models.read().ok_or("the writer read nothing")?;
    let given: Vec<&str> = read
        .lines()
        .filter(|line| line.starts_with("Oven "))
        .collect();
    let of = |nth: usize| format!("Oven {nth} stays on all night.");
    assert_eq!(given, [0, 5, 1, 6, 7, 8].map(of));
    let named: Vec<usize> = report
        .ways
        .iter()
        .map(|(_, part)| part.named.len())
        .collect();
    assert_eq!(named, [2, 6]);
    assert!((report.dollars() - 1.5).abs() < 1e-9, "{report:?}");
    Ok(())
}

/// A call is searched for by what its input says, by meaning and by words apart, among all texts; one whose input was cut by what is
/// left of it. Breaks: search for the names of its fields or the signs of JSON; lose the string that was cut; join the meaning into the
/// ranking by words; or count the first of a ranking alone.
#[test]
fn a_call_is_searched_by_what_its_input_says() {
    for (given, says) in [
        (
            r#"{"command":"oven \"off\"\nlight on","times":3,"at":[{"door":"back: 2"},"é"],"now":true}"#,
            "oven \"off\"\nlight on\nback: 2\né",
        ),
        (
            r#"{"file_path": "list.md", "content": "Ten\nloaves\"#,
            "list.md\nTen\nloaves",
        ),
        (r#"{"file_path": "list.md", "cont"#, "list.md\ncont"),
    ] {
        let models = Arc::new(Models {
            situations: Some("none"),
            ..Models::default()
        });
        let mut asked = look(&[Way::Situations], SOON);
        if let About::Call { input, .. } = &mut asked.about {
            *input = given.to_owned();
        }
        fitting(asked, &models);
        let lines = [Measure::Meaning, Measure::Words].map(|by| (by, says.to_owned()));
        let searched = Searched {
            lines: lines.to_vec(),
            most: 10,
        };
        assert_eq!(*models.searched.lock().whole(), [searched]);
    }
}

/// Breaks: search for no words, by which the oldest texts are as near as any; or have a model sift them.
#[test]
fn a_call_that_says_nothing_finds_nothing() {
    let models = Arc::new(Models {
        situations: Some("1"),
        near: vec![(0, 0.9)],
        ..Models::default()
    });
    let mut asked = look(&[Way::Situations], SOON);
    if let About::Call { input, .. } = &mut asked.about {
        *input = r#"{"times":3}"#.to_owned();
    }
    let found = fitting(asked, &models);
    assert!(models.searched.lock().whole().is_empty());
    assert!(models.asked.lock().whole().is_empty());
    assert!(found.bears.is_empty() && !found.report.is_failed());
}

/// Break: tell the judge of a review that is handed in that its worker stopped.
#[test]
fn the_judge_of_a_review_knows_that_it_goes_on() -> Outcomes {
    let models = Arc::new(Models {
        reader: Some(r#"{"found":[{"n":3,"words":"Oven 3 stays","do":""}]}"#),
        writer: Some(r#"{"memories":[]}"#),
        ..Models::default()
    });
    let asked = Look {
        about: About::Review("It opens early.".to_owned()),
        ..look(&[Way::Reader], SOON)
    };
    fitting(asked, &models);
    let read = models.read().ok_or("the writer read nothing")?;
    for part in [
        "Now: it hands in its review of a change, to which it can still add a finding",
        "THE REVIEW THAT IT HANDS IN:\nIt opens early.",
    ] {
        assert!(read.contains(part), "no {part} in {read}");
    }
    assert!(!read.contains("ended its turn"), "{read}");
    Ok(())
}

/// Without a writer the best three are handed over by turns, and no model judges them. Breaks: ask one all the same; hand over all that
/// was found; or count a writer among what the look may cost.
#[test]
fn without_a_writer_the_best_three_are_handed_over() {
    let models = Arc::new(Models {
        reader: Some(
            r#"{"found":[{"n":5,"words":"Oven 5 stays on","do":""},{"n":1,"words":"Oven 1 stays","do":""}]}"#,
        ),
        situations: Some("1, 2, 3"),
        near: vec![(0, 0.9), (4, 0.8), (1, 0.7)],
        ..Models::default()
    });
    let asked = Look {
        writer: None,
        ..look(&[Way::Situations, Way::Reader], SOON)
    };
    let most = asked.most();
    let found = fitting(asked, &models);
    let ids: Vec<&str> = found.bears.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(ids, ["N-0", "N-5", "N-4"]);
    assert!(models.read().is_none(), "nobody judges");
    assert!(found.report.writer.is_none() && !found.report.is_failed());
    assert!((found.most - most).abs() < 1e-9, "{}", found.most);
}

/// The cause of each part that failed stands in the report, the judge's too, and none where a part was late. Breaks: take an answer that
/// nobody can read for a dead model; or name a cause of a late one.
#[test]
fn a_part_that_failed_names_its_cause() -> Outcomes {
    let models = Arc::new(Models {
        reader: Some("no JSON"),
        near: vec![(4, 0.8)],
        writer: Some("none of it"),
        situations: Some("1"),
        ..Models::default()
    });
    let both = &[Way::Situations, Way::Reader];
    let Fitting { report, .. } = fitting(look(both, SOON), &models);
    let causes: Vec<_> = report.ways.iter().map(|(_, part)| part.cause).collect();
    assert_eq!(causes, [None, Some(Cause::Unread)]);
    assert_eq!(report.writer.ok_or("no judge")?.cause, Some(Cause::Unread));
    let late = fitting(
        look(&[Way::Situations], Duration::from_secs(4)),
        &Arc::new(Models {
            near: vec![(4, 0.9)],
            ..Models::default()
        }),
    );
    let (_, part) = &late.report.ways[0];
    assert_eq!((part.end, part.cause), (End::Late, None));
    let told = serde_json::to_string(&Cause::SignIn)?;
    assert_eq!(told, r#""sign-in""#);
    Ok(())
}

/// The small models read what a decision settles, as it was recorded. Break: take it out of the words, where a question may hold a line
/// that begins as it does.
#[test]
fn the_reader_gets_what_a_decision_settles() -> Outcomes {
    let models = Arc::new(Models {
        reader: Some(r#"{"found":[]}"#),
        ..Models::default()
    });
    let mut asked = look(&[Way::Reader], SOON);
    let decided = &mut asked.texts[2].text;
    decided.words =
        "Asked: Which?\nSettles: the old rule.\n\"Shut it.\"\nSettles: The oven is shut."
            .to_owned();
    decided.says = Some(Says {
        words: "Shut it.".to_owned(),
        settles: "The oven is shut.".to_owned(),
    });
    // The program reads the look as the daemon writes it.
    let asked: Look = serde_json::from_slice(&serde_json::to_vec(&asked)?)?;
    fitting(asked, &models);
    let asked = models.asked.lock().whole();
    let long = &asked.first().ok_or("nobody was asked")?.long;
    assert!(
        long.contains("\n2 [every member] The oven is shut.\n"),
        "{long}"
    );
    assert!(!long.contains("old rule"), "{long}");
    Ok(())
}

/// What the search found goes on where the model that sifts it fails, and the report says so. Breaks: lose what was found; or tell of an
/// unsifted list as of a sifted one.
#[test]
fn an_unsifted_list_goes_on_and_is_told() {
    let models = Arc::new(Models {
        situations: Some(""),
        near: vec![(0, 0.9), (4, 0.8)],
        ..Models::default()
    });
    let asked = Look {
        writer: None,
        ..look(&[Way::Situations], SOON)
    };
    let found = fitting(asked, &models);
    assert_eq!(found.bears.len(), 2);
    let (_, part) = &found.report.ways[0];
    assert_eq!((part.end, part.cause), (End::Failed, Some(Cause::Model)));
    assert_eq!(part.named, ["N-0", "N-4"]);
}

/// A way that never answers costs its own part alone, and the look still ends in its time. Breaks: wait for the last way; give up the
/// whole look; or say of a look in which nothing answered that nothing fits.
#[test]
fn a_late_way_loses_its_own_part() {
    let models = Arc::new(Models {
        reader: Some(r#"{"found":[{"n":3,"words":"Oven 3 stays","do":""}]}"#),
        near: vec![(4, 0.9)],
        writer: Some(
            r#"{"memories":[{"n":1,"touches":"","where":"","worth":3,"proof":"Stays on ALL night","say":"Leave it on."}]}"#,
        ),
        ..Models::default()
    });
    let began = Instant::now();
    let both = &[Way::Situations, Way::Reader];
    let Fitting { bears, report, .. } =
        fitting(look(both, Duration::from_secs(4)), &models);
    assert!(began.elapsed() < Duration::from_secs(4));
    assert_eq!(bears.len(), 1, "{report:?}");
    assert_eq!(bears[0].id, "N-3");
    let ends: Vec<End> = report.ways.iter().map(|(_, part)| part.end).collect();
    assert_eq!(ends, [End::Late, End::Answered]);
    assert!(!report.is_failed());
    assert!(report.ways[0].1.dollars > 0.0, "nobody knows what it cost");

    let silent = Arc::new(Models::default());
    let none = fitting(look(&[Way::Reader], SOON), &silent);
    assert!(none.report.is_failed() && none.report.writer.is_none());
    let unread = Arc::new(Models {
        reader: models.reader,
        ..Models::default()
    });
    let none = fitting(look(&[Way::Reader], SOON), &unread);
    assert!(none.report.is_failed(), "{:?}", none.report);
}

/// What the writer keeps has its words in the text. Breaks: take a proof that stands nowhere, one of two words, or a number of
/// no text.
#[test]
fn what_is_kept_is_proven() {
    for (answer, kept) in [
        (
            r#""n":1,"worth":3,"proof":"stays on all night","say":"a""#,
            1,
        ),
        (
            r#""n":1,"worth":3,"proof":"goes off at night","say":"a""#,
            0,
        ),
        (r#""n":1,"worth":3,"proof":"all night","say":"a""#, 0),
        (
            r#""n":1,"worth":3,"proof":"stays on all night","say":" ""#,
            0,
        ),
        (
            r#""n":1,"worth":2,"proof":"stays on all night","say":"a""#,
            0,
        ),
        (
            r#""n":0,"worth":3,"proof":"stays on all night","say":"a""#,
            0,
        ),
        (
            r#""n":7,"worth":3,"proof":"stays on all night","say":"a""#,
            0,
        ),
    ] {
        let writer = format!(r#"{{"memories":[{{"touches":"","where":"",{answer}}}]}}"#);
        let models = Arc::new(Models {
            reader: Some(r#"{"found":[{"n":3,"words":"Oven 3 stays","do":""}]}"#),
            writer: Some(writer.leak()),
            ..Models::default()
        });
        let found = fitting(look(&[Way::Reader], SOON), &models);
        assert_eq!(found.bears.len(), kept, "{answer}");
    }
}

/// Two are kept at the most, in the order of the list. Breaks: keep all that are worth enough; keep one that is worth less; or take the
/// place of one without a proof.
#[test]
fn two_at_the_most_are_kept() {
    let of = |n: usize, worth: u8, proof: &str| {
        format!(
            r#"{{"n":{n},"touches":"","where":"","worth":{worth},"proof":"{proof}","say":"a"}}"#
        )
    };
    let good = "stays on all night";
    let graded = [
        of(1, 2, good),
        of(2, 3, "nowhere in it"),
        of(3, 3, good),
        of(4, 3, good),
        of(5, 3, good),
    ];
    let models = Arc::new(Models {
        reader: Some(
            r#"{"found":[{"n":5,"words":"Oven 5 stays","do":""},{"n":1,"words":"Oven 1 stays","do":""},{"n":6,"words":"Oven 6 stays","do":""},{"n":7,"words":"Oven 7 stays","do":""},{"n":8,"words":"Oven 8 stays","do":""}]}"#,
        ),
        writer: Some(format!(r#"{{"memories":[{}]}}"#, graded.join(",")).leak()),
        ..Models::default()
    });
    let found = fitting(look(&[Way::Reader], SOON), &models);
    let ids: Vec<&str> = found.bears.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(ids, ["N-6", "N-7"]);
}

/// What the reader has takes none of the places, and with nothing left no judge is asked. Breaks: fill the places first; pay for a judge
/// of nothing; or give a text the grade of another one.
#[test]
fn what_the_reader_has_takes_no_place() {
    let models = Arc::new(Models {
        reader: Some(
            r#"{"found":[{"n":5,"words":"Oven 5 stays","do":""},{"n":1,"words":"Oven 1 stays","do":""}]}"#,
        ),
        writer: Some(
            r#"{"memories":[{"n":1,"touches":"","where":"","worth":3,"proof":"Stays on all night","say":"a"}]}"#,
        ),
        ..Models::default()
    });
    let but = |ids: &[&str]| Look {
        without: ids.iter().map(|id| (*id).to_owned()).collect(),
        ..look(&[Way::Reader], SOON)
    };
    let weighed = |found: &Fitting| -> Vec<(String, Option<u8>)> {
        let all = found.weighed.iter();
        all.map(|one| (one.id.clone(), one.worth)).collect()
    };
    let both = fitting(but(&[]), &models);
    let passed_over = ("N-1".to_owned(), None);
    assert_eq!(weighed(&both), [("N-5".to_owned(), Some(3)), passed_over]);
    let found = fitting(but(&["N-5"]), &models);
    assert_eq!(weighed(&found), [("N-1".to_owned(), Some(3))]);
    assert_eq!(found.bears[0].id, "N-1");
    assert_eq!(found.report.ways[0].1.named, ["N-5", "N-1"]);
    let none = fitting(but(&["N-5", "N-1"]), &models);
    assert!(none.report.writer.is_none() && !none.report.is_failed());
}

/// A baker's step `about`, where the transcript at `path` ends.
fn baker_at(path: &Path, about: About) -> Outcomes<Step> {
    Ok(Step {
        who: Who {
            member: "local_baker".parse()?,
            name: "baker".parse()?,
            session: "local_baker".parse()?,
        },
        conversation: "5f1c0000-0000-4000-8000-0000000000a7".parse()?,
        thread: Thread::Main,
        about,
        known_as: String::new(),
        at: Timestamp::now(),
        transcript: Some(path.to_owned()),
        length: fs::metadata(path)?.len(),
    })
}

/// What was weighed stays out for twenty calls of its reader: what was worth 0 or 1 at every step, and what was worth more, or got no
/// grade, at the same kind of step. Breaks: weigh it again sooner; keep what is near to the work out at another kind; keep a text out
/// for another reader, or for ever; or take a word of a text that a command gets for a program.
#[test]
fn what_was_weighed_stays_out_for_twenty_calls() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let step = |calls: usize, tool: &str, input: &str| -> Result<Step, Box<dyn Error>> {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use"}]}}"#;
        fs::write(&path, format!("{line}\n").repeat(calls))?;
        baker_at(
            &path,
            About::Call {
                id: ToolUseId("toolu_1".to_owned()),
                tool: tool.to_owned(),
                input: input.to_owned(),
                failed: false,
            },
        )
    };
    let weighed = Weighed::default();
    let pushes = r#"{"command":"cd /shop && GIT_DIR=x git push origin main 2>&1 | tail -3 <<'END'\nrm all\nEND"}"#;
    let graded = |id: &str, worth| Graded {
        id: id.to_owned(),
        key: text(0, id).text.key(),
        worth,
    };
    weighed.add(
        &step(1, "Bash", pushes)?,
        vec![
            graded("N-0", Some(0)),
            graded("N-5", Some(1)),
            graded("N-1", Some(2)),
            graded("N-9", None),
        ],
    );
    for (calls, tool, input, is_out) in [
        (2, "Bash", pushes, true),
        (
            20,
            "Bash",
            r#"{"command":"git push origin fix; tail -5"}"#,
            true,
        ),
        (
            2,
            "Bash",
            r#"{"command":"/usr/bin/git push origin y"}"#,
            true,
        ),
        (
            2,
            "Bash",
            r#"{"command":"git commit -m 'a; git push origin y'"}"#,
            false,
        ),
        (
            2,
            "Bash",
            r#"{"command":"git push origin x && rm all"}"#,
            false,
        ),
        (2, "Read", r#"{"file_path":"/shop/a.rs"}"#, false),
    ] {
        let held = weighed.still(&step(calls, tool, input)?);
        for id in ["N-1", "N-9"] {
            assert_eq!(held.contains_key(id), is_out, "{id} {calls} {input}");
        }
        for id in ["N-0", "N-5"] {
            assert!(held.contains_key(id), "{id} {calls} {input}");
        }
    }
    let sub = Step {
        thread: Thread::Sub("a1".to_owned()),
        ..step(2, "Bash", pushes)?
    };
    assert!(weighed.still(&sub).is_empty());
    assert!(weighed.still(&step(21, "Bash", pushes)?).is_empty());

    weighed.add(
        &step(1, "Edit", r#"{"file_path":"/shop/a.rs"}"#)?,
        vec![graded("N-2", Some(2))],
    );
    for (path, is_out) in [
        ("/shop/b.rs", true),
        ("/shop/b.md", false),
        ("/b.rs", false),
    ] {
        let held =
            weighed.still(&step(2, "Edit", &format!(r#"{{"file_path":"{path}"}}"#))?);
        assert_eq!(held.contains_key("N-2"), is_out, "{path}");
    }
    Ok(())
}

/// A grade is for the work at hand. Breaks: let it rest at the words that end a turn or at a review, or come up at the next call behind
/// these; let what was far from the work before a prompt rest behind it, where no look ever began for that prompt, or where the older look
/// ends only then; or forget what was weighed for the prompt itself.
#[test]
fn a_prompt_ends_the_rest() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    fs::write(&path, "{}\n")?;
    let call = || baker_at(&path, look(&[], SOON).about);
    let weighed = Weighed::default();
    let far = || {
        vec![Graded {
            id: "N-1".to_owned(),
            key: text(1, "").text.key(),
            worth: Some(0),
        }]
    };
    let before = call()?;
    weighed.add(&before, far());
    for (about, is_out) in [
        (About::Words("Baked.".to_owned()), false),
        (About::Review("It burns.".to_owned()), false),
        (before.about.clone(), true),
    ] {
        let step = baker_at(&path, about)?;
        weighed.came(&step);
        let held = weighed.still(&step);
        assert_eq!(held.contains_key("N-1"), is_out, "{:?}", step.about);
    }
    let prompt = baker_at(&path, About::Prompt("Now sweep.".to_owned()))?;
    weighed.came(&prompt);
    assert!(weighed.still(&call()?).is_empty(), "no look for the prompt");
    weighed.add(&before, far());
    assert!(weighed.still(&call()?).is_empty(), "the older look ended");
    weighed.add(&prompt, far());
    assert!(weighed.still(&call()?).contains_key("N-1"));
    Ok(())
}

/// Of two looks that ran at once the one for the older step may end last. Breaks: take its grade for the newest.
#[test]
fn the_latest_step_has_the_grade() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let weighed = Weighed::default();
    let mut steps = Vec::new();
    for lines in ["{}\n", "{}\n{}\n"] {
        fs::write(&path, lines)?;
        steps.push(baker_at(&path, look(&[], SOON).about)?);
    }
    for (step, worth) in steps.iter().zip([0, 3]).rev() {
        let graded = Graded {
            id: "N-1".to_owned(),
            key: text(1, "").text.key(),
            worth: Some(worth),
        };
        weighed.add(step, vec![graded]);
    }
    assert!(weighed.still(&steps[1]).is_empty());
    Ok(())
}

/// What was worth enough to be shown comes up again at the next step of the same kind, by its newest grade: nobody may have read it.
/// Breaks: let it rest; let an older grade count; or let what is worth less come up.
#[test]
fn what_is_worth_showing_never_rests() -> Outcomes {
    let weighed = Weighed::default();
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    fs::write(&path, "{}\n")?;
    let step = baker_at(&path, look(&[], SOON).about)?;
    for (grades, is_out) in [
        (vec![3], false),
        (vec![2], true),
        (vec![2, 3], false),
        (vec![3, 2], true),
    ] {
        let id = format!("N-{grades:?}");
        for worth in &grades {
            let graded = Graded {
                id: id.clone(),
                key: text(0, &id).text.key(),
                worth: Some(*worth),
            };
            weighed.add(&step, vec![graded]);
        }
        assert_eq!(weighed.still(&step).contains_key(&id), is_out, "{id}");
    }
    Ok(())
}

/// The whole line in which the copied words stand is shown. Breaks: cut it at the words; or stop at a letter of several bytes.
#[test]
fn a_copied_part_gives_its_whole_line() {
    let text = "Asked: may it cool?\nNever open the oven — not «before» ten.\nÜber Nacht bleibt er an.";
    for (words, line) in [
        (
            "open the OVEN",
            Some("Never open the oven — not «before» ten."),
        ),
        (
            "oven, not before ten",
            Some("Never open the oven — not «before» ten."),
        ),
        ("über nacht bleibt", Some("Über Nacht bleibt er an.")),
        ("the oven", None),
        ("open an oven", None),
        ("", None),
    ] {
        assert_eq!(text.line_of(words), line, "{words}");
    }
    assert_eq!("Ask first.".line_of("ask first"), Some("Ask first."));
}

/// The steps before the call reach the models, and a transcript that grew since does not. Breaks: read it to its end.
#[test]
fn the_models_read_the_steps_before() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let before = concat!(
        r#"{"type":"user","isSidechain":false,"cwd":"/work/shop","message":{"content":"Bake ten loaves."}}"#,
        "\n",
        r#"{"type":"assistant","isSidechain":false,"message":{"content":[{"type":"text","text":"I begin."},{"type":"tool_use","name":"Bash","input":{"command":"oven on"}}]}}"#,
        "\n",
        r#"{"type":"user","isSidechain":false,"message":{"content":[{"type":"tool_result","is_error":true,"content":[{"type":"text","text":"no gas"}]}]}}"#,
        "\n",
        r#"{"type":"user","isSidechain":true,"message":{"content":"A helper's words."}}"#,
        "\n",
    );
    let after =
        r#"{"type":"user","isSidechain":false,"message":{"content":"Said later."}}"#;
    fs::write(&path, format!("{before}{after}\n"))?;
    let models = Arc::new(Models {
        reader: Some(r#"{"found":[]}"#),
        ..Models::default()
    });
    let mut asked = look(&[Way::Reader], SOON);
    asked.state.transcript = Some(path);
    asked.state.length = before.len() as u64;
    fitting(asked, &models);
    let asked = models.asked.lock().whole();
    let now = &asked[0].asks;
    for part in [
        "The worker: baker, in the folder /work/shop.",
        "WHAT IT WAS TOLD, the newest last:\nBake ten loaves.",
        "SAYS: I begin.\nCALLS Bash: {\"command\":\"oven on\"}\nFAILED: no gas",
        "THE CALL THAT JUST ENDED:\nBash {\"command\":\"oven off\"}",
    ] {
        assert!(now.contains(part), "{part}: {now}");
    }
    for part in ["helper", "Said later"] {
        assert!(!now.contains(part), "{now}");
    }
    Ok(())
}

/// No look begins past the dollars of a day, one that never tells counts whole, and the next day begins anew. Breaks: count what a
/// look told alone; forget it with the daemon; or give a new day what an older one left.
#[test]
fn a_day_has_its_dollars() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("state").join(Purse::FILE);
    let (today, tomorrow) = ("2026-01-01".parse()?, "2026-01-02".parse()?);
    let purse = Purse::at(path.clone());
    assert!(
        !purse.takes(today, 0.5, 0.0)?,
        "without a limit none begins"
    );
    assert!(purse.takes(today, 0.5, 1.0)?);
    assert!(purse.takes(today, 0.5, 1.0)?);
    let purse = Purse::at(path);
    assert!(!purse.takes(today, 0.5, 1.0)?);
    purse.returns(today, 0.4)?;
    assert!(!purse.takes(today, 0.5, 1.0)?);
    purse.returns(today, 0.4)?;
    assert!(purse.takes(today, 0.5, 1.0)?);
    assert!(purse.takes(tomorrow, 0.9, 1.0)?);
    purse.returns(today, 0.9)?;
    assert!(!purse.takes(tomorrow, 0.5, 1.0)?);
    let both = look(&[Way::Situations, Way::Reader], SOON);
    let one = look(&[Way::Situations], SOON);
    assert!(both.most() > one.most());
    let unjudged = Look {
        writer: None,
        ..one.clone()
    };
    assert!(one.most() > unjudged.most());
    Ok(())
}

/// The judge reads the passages of the worker's start that are nearest to the texts, and what it finds said there is left out and
/// named in the report, however much it is worth, as long as the step keeps to it. Breaks: hand that over; leave out what the step
/// goes against; have it weighed at each step; lose the other text with it; give the judge the whole start, or a ban without the heading that makes it one; or read
/// the start up to the step alone, behind which a conversation's first prompt has it.
#[test]
fn what_the_start_says_is_left_out() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let card = "CARD\\n## Ovens\\n**Ask first**\\nOpen the doors of the shop.\\n**Never**\\n- Turn an oven off before the morning.\\n\
                ## Money\\nCount the money twice each evening.";
    let start = format!(
        r#"{{"type":"attachment","attachment":{{"type":"prompt_snapshot","systemPrompt":["{card}"]}}}}"#
    );
    fs::write(&path, format!("{start}\n"))?;
    let judged = |n: usize, told: bool, against: &str| {
        format!(
            r#"{{"n":{n},"told":{told},"against":"{against}","touches":"","where":"","worth":3,"proof":"stays on all night","say":"a"}}"#
        )
    };
    let answer = [
        judged(1, true, ""),
        judged(2, false, ""),
        judged(3, true, "oven off"),
    ];
    let models = Arc::new(Models {
        reader: Some(
            r#"{"found":[{"n":5,"words":"Oven 5 stays","do":""},{"n":1,"words":"Oven 1 stays","do":""},{"n":6,"words":"Oven 6 stays","do":""}]}"#,
        ),
        writer: Some(format!(r#"{{"memories":[{}]}}"#, answer.join(",")).leak()),
        ..Models::default()
    });
    let mut asked = look(&[Way::Reader], SOON);
    asked.state.transcript = Some(path);
    assert_eq!(asked.state.length, 0, "the start stands behind the step");
    let found = fitting(asked.clone(), &models);
    let ids: Vec<&str> = found.bears.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(ids, ["N-1", "N-6"]);
    assert_eq!(found.report.told, ["N-5"]);
    let grades: Vec<_> = found.weighed.iter().map(|one| one.worth).collect();
    let why = "what is worth showing never rests, so what is left out is graded below it";
    assert_eq!(grades, [Some(2), Some(3), Some(3)], "{why}");
    let own = found.report.grades.iter().map(|(_, grade)| *grade);
    let own: Vec<_> = own.collect();
    assert_eq!(own, [Some(3); 3], "the log tells what the judge gave");
    let read = models.read().ok_or("the judge read nothing")?;
    let passages = "PASSAGES OF WHAT THE WORKER WAS STARTED WITH:\n\n## Ovens\n**Never**\n- Turn an oven off before the morning.\n\n";
    assert!(read.contains(passages), "{read}");

    asked.state.transcript = None;
    models.asked.lock().whole().clear();
    fitting(asked, &models);
    let read = models.read().ok_or("the judge read nothing")?;
    assert!(read.contains("STARTED WITH:\n\nnone is known\n"), "{read}");
    Ok(())
}

/// A file of instructions may hold data in a line without an end. Break: give the judge the whole line, and the question is as dear
/// as the line is long.
#[test]
fn a_passage_of_the_start_has_an_end() -> Outcomes {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("talk.jsonl");
    let line = format!("Turn no oven off: {}", "é".repeat(9_000));
    let start = format!(
        r#"{{"type":"attachment","attachment":{{"type":"prompt_snapshot","systemPrompt":["{line}\nCount the money twice each evening."]}}}}"#
    );
    fs::write(&path, format!("{start}\n"))?;
    let models = Arc::new(Models {
        reader: Some(r#"{"found":[{"n":5,"words":"Oven 5 stays","do":""}]}"#),
        writer: Some(r#"{"memories":[]}"#),
        ..Models::default()
    });
    let mut asked = look(&[Way::Reader], SOON);
    asked.state.transcript = Some(path);
    fitting(asked, &models);
    let read = models.read().ok_or("the judge read nothing")?;
    let passage = read
        .lines()
        .find(|line| line.starts_with("Turn no oven off"));
    let passage = passage.ok_or("the judge read no passage")?;
    assert_eq!(passage.chars().count(), 3_000);
    Ok(())
}

/// A step behind a conversation in which a command was called.
struct Behind {
    about: About,
    before: &'static str,
    /// The folder that it stands in.
    folder: &'static str,
}

impl Behind {
    /// The place of the first text that is left at it, and how many were not given to a way.
    fn left(self) -> Outcomes<(usize, usize)> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("talk.jsonl");
        let called = format!(
            r#"{{"type":"assistant","cwd":"{}","message":{{"content":[{{"type":"tool_use","id":"t","name":"Bash","input":{{"command":"{}"}}}}]}}}}"#,
            self.folder, self.before
        );
        fs::write(&path, format!("{called}\n"))?;
        let models = Arc::new(Models {
            situations: Some("1"),
            near: vec![(0, 0.9)],
            ..Models::default()
        });
        let mut asked = look(&[Way::Situations], SOON);
        asked.about = self.about;
        asked.writer = None;
        asked.state.length = fs::metadata(&path)?.len();
        asked.state.transcript = Some(path);
        let held: [&[&str]; 5] = [
            &["acme/oven"],
            &["acme/door"],
            &["acme/door", "acme/ov*"],
            &["acme/[", "acme/door"],
            &[],
        ];
        asked.texts.truncate(held.len());
        for (one, held) in asked.texts.iter_mut().zip(held) {
            one.text.repositories = held.iter().map(|name| (*name).to_owned()).collect();
        }
        let Fitting { bears, report, .. } = fitting(asked, &models);
        let searched = models.searched.lock().whole();
        let most = searched.first().ok_or("nothing was searched")?.most;
        assert_eq!(most + report.elsewhere, held.len());
        let first = bears.first().ok_or("nothing came")?;
        let first = first.id.trim_start_matches("N-").parse()?;
        Ok((first, report.elsewhere))
    }
}

/// A text that holds for other repositories than those that the step or the ones before it name takes no place in the search.
/// Breaks: take the folder that the conversation stands in alone for the work's, or leave its texts out; leave out a text where
/// one of the two sides is not known, or one that holds in one of several; miss one that is named by itself, by a link, a call
/// to GitHub or below the home; take any two words with a slash for one; take a program that a command runs for the work, or a
/// program that is written for none; take the company's records for the work that they tell of; take one that no text names for
/// another than those they do; or take a prompt for a part of the work before it.
#[test]
fn a_text_for_another_repository_takes_no_place() -> Outcomes {
    let call = |command: &str| About::Call {
        id: ToolUseId("toolu_1".to_owned()),
        tool: "Bash".to_owned(),
        input: format!(r#"{{"command":"{command}"}}"#),
        failed: false,
    };
    let prompt = |words: &str| About::Prompt(words.to_owned());
    let edit = |path: &str| About::Call {
        id: ToolUseId("toolu_1".to_owned()),
        tool: "Edit".to_owned(),
        input: format!(r#"{{"file_path":"{path}"}}"#),
        failed: false,
    };
    let (yard, oven) = ("/shops/yard", "/shops/oven");
    for (about, before, folder, first, elsewhere) in [
        (call("cd /shops/oven && ls"), "ls", yard, 0, 1),
        (call("cat '/shops/door/list.md'"), "ls", yard, 1, 1),
        (call("ls"), "cat /shops/oven/a.rs", yard, 0, 1),
        (call("ls /shops/door"), "cat /shops/oven/a.rs", yard, 0, 0),
        (call("cat /shops/yard/a"), "ls", yard, 0, 0),
        (call("cat /shops/yard/a"), "ls /shops/door", yard, 1, 1),
        (call("ls"), "ls", yard, 0, 0),
        (call("ls /tmp/oven"), "ls", yard, 0, 0),
        (call("cat /records/plan.md"), "ls", yard, 0, 0),
        (call("cat /records/plan.md"), "ls /shops/door", yard, 1, 1),
        (call("ls"), "ls", oven, 0, 0),
        (call("cat /shops/door/a.rs"), "ls", oven, 0, 0),
        (call("gh pr view 12 --repo Acme/Door"), "ls", yard, 1, 1),
        (
            call("gh pr view 12 -R acme/door"),
            "ls /shops/oven",
            yard,
            0,
            0,
        ),
        (
            call("open https://github.com/acme/door/pull/12"),
            "ls",
            yard,
            1,
            1,
        ),
        (
            call("git clone git@github.com:acme/door.git"),
            "ls",
            yard,
            1,
            1,
        ),
        (
            call("see https://github.com/acme/door."),
            "ls /shops/oven",
            yard,
            0,
            0,
        ),
        (
            call("cat src/main acme/door/a.md"),
            "ls /shops/oven",
            yard,
            0,
            1,
        ),
        (call("cat $HOME/door/a.rs"), "ls", yard, 1, 1),
        (call("/shops/door/run"), "ls /shops/oven", yard, 0, 1),
        (call("ls; /shops/door/run a"), "ls /shops/oven", yard, 0, 1),
        (edit("/shops/door/run"), "ls /shops/oven", yard, 0, 0),
        (call("ls src/main"), "ls", oven, 0, 0),
        (call("gh api repos/acme/door/pulls/1"), "ls", yard, 1, 1),
        (
            call("gh api /repos/acme/door"),
            "ls /shops/oven",
            yard,
            0,
            0,
        ),
        (
            call("open https://api.github.com/repos/acme/door"),
            "ls",
            yard,
            1,
            1,
        ),
        (call("code --at acme/door@1a2b3c"), "ls", yard, 1, 1),
        (prompt("Go on."), "cat /shops/door/a.rs", yard, 0, 0),
        (
            prompt("Mend this and/or that."),
            "cat /shops/door/a",
            yard,
            0,
            0,
        ),
        (
            prompt("See /records/plan.md."),
            "cat /shops/door/a",
            yard,
            0,
            0,
        ),
        (prompt("See acme/door#12."), "ls", yard, 1, 1),
        (prompt("See acme/door#12."), "ls /shops/oven", yard, 0, 0),
        (prompt("Mend /shops/door/a.rs."), "ls", yard, 1, 1),
        (
            About::Words("Done.".to_owned()),
            "cat /shops/door/a",
            yard,
            1,
            1,
        ),
    ] {
        let told = format!("{about:?} after {before} in {folder}");
        let behind = Behind {
            about,
            before,
            folder,
        };
        assert_eq!(behind.left()?, (first, elsewhere), "{told}");
    }
    Ok(())
}

/// Breaks: lose a grade, or that the judge passed over a text; name as resting what its reader has or what no way named; or read no line
/// that was written before.
#[test]
fn the_report_tells_where_a_text_was_lost() -> Outcomes {
    let models = Arc::new(Models {
        situations: Some("1, 2, 3, 4"),
        near: vec![(0, 0.9), (1, 0.8), (2, 0.7), (3, 0.6)],
        writer: Some(
            r#"{"memories":[{"n":1,"touches":"","where":"","worth":1,"proof":"","say":""}]}"#,
        ),
        ..Models::default()
    });
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
    let asked = Look {
        without: ids(&["N-0"]),
        rests: ids(&["N-0", "N-1", "N-9"]),
        ..look(&[Way::Situations], SOON)
    };
    let Fitting { report, .. } = fitting(asked, &models);
    assert_eq!(report.rested, ["N-1"]);
    let grades = [("N-2".to_owned(), Some(1)), ("N-3".to_owned(), None)];
    assert_eq!(report.grades, grades);
    let line = serde_json::to_string(&report)?;
    assert!(!line.contains("Oven"), "{line}");
    assert_eq!(serde_json::from_str::<Report>(&line)?, report);
    let before: Report = serde_json::from_str(r#"{"ways":[],"writer":null}"#)?;
    assert_eq!(before, Report::default());
    Ok(())
}
