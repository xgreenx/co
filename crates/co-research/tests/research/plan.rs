//! What a plan holds, and what it is refused for.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    CompanyRoles,
    Home,
};
use co_research::{
    Asks,
    Design,
    Lack,
    Name,
    Over,
    Part,
    Past,
    Plan,
    Research,
    ResearchError,
    ResearchToml,
};
use tempfile::TempDir;

/// The texts of a new research, by their paths.
const TEXTS: [&str; 6] = [
    "asks/new-way.md",
    "cases/better-known/accepted.md",
    "cases/better-known/goals.md",
    "cases/better-known/key.md",
    "cases/right-as-it-is/accepted.md",
    "cases/right-as-it-is/goals.md",
];

/// A new research, and the folder it stands in.
pub(crate) struct Desk {
    _root: TempDir,
    pub(crate) research: Research,
}

impl Desk {
    /// As `co research new` leaves it.
    fn new() -> Desk {
        let root = tempfile::tempdir().unwrap();
        let research = Research::at(&root.path().join("all"), &name("wallet"));
        research.create().unwrap();
        Desk {
            _root: root,
            research,
        }
    }

    /// With each question answered and each text written.
    pub(crate) fn ready() -> Desk {
        let desk = Desk::new();
        desk.edits("question = \"\"", "question = \"Which question helps?\"");
        for line in ["[bar]", "hits_percent = 50", "false_alarms_percent = 0"] {
            desk.edits(&format!("# {line}"), line);
        }
        for text in TEXTS {
            desk.writes(text, text);
        }
        for case in ["better-known", "right-as-it-is"] {
            desk.writes(&format!("cases/{case}/code/a.sol"), "contract A {}");
        }
        desk
    }

    pub(crate) fn at(&self, file: &str) -> PathBuf {
        self.research.folder().join(file)
    }

    pub(crate) fn writes(&self, file: &str, text: &str) {
        fs::write(self.at(file), text).unwrap();
    }

    /// Writes `new` for each `old` in the plan, which holds it.
    pub(crate) fn edits(&self, old: &str, new: &str) {
        let text = fs::read_to_string(self.at(Research::FILE)).unwrap();
        assert!(text.contains(old), "{old}");
        self.writes(Research::FILE, &text.replace(old, new));
    }

    pub(crate) fn adds(&self, text: &str) {
        let plan = fs::read_to_string(self.at(Research::FILE)).unwrap();
        self.writes(Research::FILE, &format!("{plan}\n{text}"));
    }

    pub(crate) fn plan(&self) -> Result<Plan, ResearchError> {
        self.research
            .plan(&CompanyRoles::of([("architect", false)]))
    }

    /// All that the plan lacks.
    fn lacks(&self) -> Vec<Lack> {
        match self.plan() {
            Err(ResearchError::NotReady { lacks, .. }) => lacks.all().to_vec(),
            other => panic!("{other:?}"),
        }
    }
}

pub(crate) fn name(name: &str) -> Name {
    name.parse().unwrap()
}

fn missing(of: &str, file: PathBuf) -> Lack {
    Lack::Text {
        of: of.to_owned(),
        file,
    }
}

/// Break: stop at the first thing that is lacking, and whoever writes the plan runs the command once for each.
#[test]
fn a_new_research_is_told_all_that_is_still_to_write_at_once() {
    let desk = Desk::new();
    let code = |case: &str| Lack::Code {
        case: name(case),
        folder: desk.at(&format!("cases/{case}/code")),
    };
    let lacks = desk.lacks();
    assert_eq!(lacks[..2], [Lack::Question, Lack::Bar]);
    for lack in ["better-known", "right-as-it-is"].map(code) {
        assert!(lacks.contains(&lack), "{lack}");
    }
    let texts = lacks.iter().filter_map(|lack| match lack {
        Lack::Text { file, .. } => Some(file.clone()),
        _ => None,
    });
    let mut texts: Vec<_> = texts.collect();
    texts.sort();
    assert_eq!(texts, TEXTS.map(|text| desk.at(text)));
    assert_eq!(lacks.len(), 2 + 2 + TEXTS.len());
}

#[test]
fn a_plan_holds_its_texts_and_its_first_round_asks_all_at_once() {
    let desk = Desk::ready();
    desk.edits(
        "[[case]]\nname = \"better-known\"",
        "[[case]]\nname = \"seen\"",
    );
    desk.adds(
        "[[case]]\nname = \"kept\"\ngoals = \"cases/better-known/goals.md\"\naccepted = \
         \"cases/better-known/accepted.md\"\nkey = \"cases/better-known/key.md\"\ncode = \
         \"cases/better-known/code\"\ndecides = true\n",
    );
    let plan = desk.plan().unwrap();
    let steps = Asks::Steps(vec!["asks/new-way.md".to_owned()]);
    assert_eq!(
        [&plan.arms[0].asks, &plan.arms[1].asks],
        [&Asks::Today, &steps]
    );
    let key = Design::Better("cases/better-known/key.md".to_owned());
    assert_eq!(
        [&plan.cases[0].design, &plan.cases[1].design],
        [&key, &Design::Good]
    );
    let round = plan.round(&Part::default(), &Past::default()).unwrap();
    let asked = |arm: &str, case: &str| {
        let asks = round.asks();
        asks.filter(|ask| ask.arm.name == name(arm) && ask.case.name == name(case))
            .count()
    };
    for arm in ["today", "new-way"] {
        let asked = ["seen", "right-as-it-is", "kept"].map(|case| asked(arm, case));
        assert_eq!(asked, [3, 3, 0], "{arm}");
    }
}

/// Break: count an answer of two steps as one; go on with the settings' price after a round has told; or look at the round
/// alone where all of them together cost too much.
#[test]
fn a_round_costs_by_the_steps_of_its_answers_and_waits_above_either_limit() {
    let desk = Desk::ready();
    desk.edits(
        "[\"asks/new-way.md\"]",
        "[\"asks/new-way.md\", \"asks/new-way.md\"]",
    );
    let mut settings = ResearchToml::of(&Build::compiled()).unwrap().unwrap();
    settings.step_dollars = 0.5;
    // Three runs on two cases, of one step and of two.
    let plan = desk.plan().unwrap();
    let price = |past: &Past| {
        let round = plan.round(&Part::default(), &Past::default());
        round.unwrap().price(past, &settings)
    };
    let first = price(&Past::default());
    assert_eq!((first.round, first.before), (9.0, 0.0));
    let told = |steps: usize, dollars: f64| {
        price(&Past {
            steps: (steps, dollars),
            dollars,
            ..Past::default()
        })
    };
    // The sample's limits: 25 dollars a round, 75 a research.
    let [cheap, dear, last] = [told(10, 7.5), told(10, 10.0), told(80, 60.0)];
    assert_eq!([cheap.round, dear.round, last.round], [13.5, 18.0, 13.5]);
    assert_eq!([cheap.most(), dear.most()], [20.25, 27.0]);
    assert_eq!(
        [first, cheap, dear, last].map(|price| price.over(&settings)),
        [
            None,
            None,
            Some(Over::Round(25.0)),
            Some(Over::Research(75.0))
        ]
    );
    let home = Home::at("/home/ada");
    assert!(settings.folder(&home).starts_with(Path::new("/home/ada")));
}

/// Each edit takes one answer away. Break: leave out the check that its line names.
#[test]
fn a_plan_without_one_answer_is_refused_for_that_one() {
    let today =
        "[[arm]]\nname = \"today\"\nasks = \"today\"\nrole = \"architect\"\nruns = 3\n";
    let other = "[[arm]]\nname = \"new-way\"\nasks = [\"asks/new-way.md\"]\nrole = \"architect\"\nruns = 3\n";
    let key = "key = \"cases/better-known/key.md\"";
    let better = "[[case]]\nname = \"better-known\"";
    let outside = |path: &str| Lack::Outside {
        of: "case better-known, what counts as a hit".to_owned(),
        path: path.into(),
    };
    let cases: [(&str, String, Vec<Lack>); 14] = [
        (
            "Which question helps?",
            " ".to_owned(),
            vec![Lack::Question],
        ),
        (
            "hits_percent = 50",
            "hits_percent = 0".to_owned(),
            vec![Lack::LowBar],
        ),
        (today, String::new(), vec![Lack::Today(0)]),
        (
            today,
            format!("{today}{}", today.replacen("today", "again", 1)),
            vec![Lack::Today(2)],
        ),
        (other, String::new(), vec![Lack::OtherWay]),
        (key, "good = true".to_owned(), vec![Lack::Hit]),
        (better, format!("{better}\ndecides = true"), vec![Lack::Hit]),
        ("good = true", key.to_owned(), vec![Lack::Good]),
        (
            "good = true",
            String::new(),
            vec![Lack::Good, Lack::KeyOrGood(name("right-as-it-is"))],
        ),
        (
            key,
            format!("{key}\ngood = true"),
            vec![Lack::KeyOrGood(name("better-known"))],
        ),
        (
            "\"right-as-it-is\"",
            "\"better-known\"".to_owned(),
            vec![Lack::Twice(name("better-known"))],
        ),
        (
            "[\"asks/new-way.md\"]",
            "[]".to_owned(),
            vec![Lack::Steps(name("new-way"))],
        ),
        (
            key,
            "key = \"../key.md\"".to_owned(),
            vec![outside("../key.md")],
        ),
        (
            key,
            "key = \"/etc/hosts\"".to_owned(),
            vec![outside("/etc/hosts")],
        ),
    ];
    for (old, new, lacks) in cases {
        let desk = Desk::ready();
        desk.edits(old, &new);
        assert_eq!(desk.lacks(), lacks, "{new:?} in place of {old:?}");
    }

    let desk = Desk::ready();
    desk.writes("cases/better-known/key.md", " \n");
    let of = "case better-known, what counts as a hit";
    assert_eq!(
        desk.lacks(),
        [missing(of, desk.at("cases/better-known/key.md"))]
    );

    let refused = desk
        .research
        .plan(&CompanyRoles::of([("developer", false)]));
    let told = refused.unwrap_err().to_string();
    assert!(
        told.contains("arm today: the company has no role `architect`"),
        "{told}"
    );
}

#[test]
fn a_plan_that_says_something_else_is_refused_with_its_place() {
    for (old, new, says) in [
        (
            "asks = \"today\"",
            "asks = \"yesterday\"",
            "`asks` is \"today\" or a list of files",
        ),
        ("runs = 3", "runs = 0", "nonzero"),
        (
            "hits_percent = 50",
            "hits_percent = 101",
            "101 percent is more than all",
        ),
        ("name = \"today\"", "name = \"Today's\"", "is no name"),
        ("good = true", "god = true", "god"),
    ] {
        let desk = Desk::ready();
        desk.edits(old, new);
        let told = desk.plan().unwrap_err().to_string();
        assert!(
            told.contains(says) && told.contains(Research::FILE),
            "{told}"
        );
    }
}

/// Break: write over the research that stands.
#[test]
fn a_research_is_made_once_and_one_that_nobody_made_is_told() {
    let desk = Desk::ready();
    let again = desk.research.create();
    assert!(matches!(again, Err(ResearchError::Exists(_))), "{again:?}");
    assert!(desk.plan().is_ok());
    let none = Research::at(desk.research.folder(), &name("none"));
    let none = none.plan(&CompanyRoles::default());
    assert!(matches!(none, Err(ResearchError::Unknown(_))), "{none:?}");
}

/// Break: tell of a word that every agent reads anyway, and nobody reads the warning any more.
#[test]
fn a_question_that_shares_a_rare_word_with_a_key_is_told() {
    let desk = Desk::ready();
    desk.writes(
        "asks/new-way.md",
        "Which Struct repeats a policy? Which amount is said twice?",
    );
    desk.writes(
        "cases/better-known/key.md",
        "One policy struct holds the amount twice.",
    );
    desk.writes("cases/better-known/goals.md", "It pays an amount.");
    let plan = desk.plan().unwrap();
    let hints = |ordinary| -> Vec<String> {
        plan.hints(ordinary)
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    let told = |words: &str| {
        format!(
            "arm new-way shares {words} with the key of better-known: does the question carry the answer?"
        )
    };
    assert_eq!(hints(""), [told("`policy`, `struct`, `twice`")]);
    assert_eq!(hints("Is it done twice?"), [told("`policy`, `struct`")]);
    assert_eq!(hints("twice policy struct"), Vec::<String>::new());
}
