//! Facts that a test puts together itself: of a crate with its tests, and of a type whose crate was not read.

use std::fs;

use super::{
    Says::{
        self,
        Holds,
        HoldsUnless,
        Not,
        NotUnless,
        Open,
    },
    says_of,
    told,
};
use co_intents::{
    Answer,
    Bound,
    Check,
    CrateFacts,
    Outcome,
    Program,
    Refused,
    Truth,
    facts::{
        Beside,
        Block,
        Body,
        Call,
        Draft,
        End,
        Inside,
        Kind,
        Local,
        Makes,
        Name,
        Place,
        Step,
        Test,
        Value,
        Write,
    },
};
use tempfile::TempDir;

/// A crate that is called `made`, in a file of its own.
fn draft(tests: bool) -> Draft {
    let mut draft = Draft::new("made".to_owned());
    draft.root = "src/lib.rs".to_owned();
    draft.tests = tests;
    draft
}

/// How a test puts a crate together.
trait Puts {
    /// A local, or the field `other::Other::path` of it.
    fn place(&mut self, local: usize, of_field: bool) -> Place<Name>;

    /// Adds a function without arguments, in which these writes stand before the call of a function with this argument.
    fn function(
        &mut self,
        name: &str,
        writes: Vec<Write<Name>>,
        call: (&str, Option<Value<Name>>, Place<Name>),
        behind: Vec<Write<Name>>,
    );
}

impl Puts for Draft {
    fn place(&mut self, local: usize, of_field: bool) -> Place<Name> {
        let field =
            of_field.then(|| Step::Field(self.name("other::Other::path".to_owned())));
        Place {
            local,
            steps: field.into_iter().collect(),
        }
    }

    fn function(
        &mut self,
        name: &str,
        writes: Vec<Write<Name>>,
        (calls, arg, result): (&str, Option<Value<Name>>, Place<Name>),
        behind: Vec<Write<Name>>,
    ) {
        let path = self.name(format!("made::{name}"));
        let to = self.name(format!("made::{calls}"));
        let body = Body {
            path,
            item: path,
            kind: Kind::Function,
            file: self.name("src/lib.rs".to_owned()),
            line: 1,
            args: 0,
            implements: None,
            of_type: None,
            written_by: None,
        };
        let call = End::Call(Box::new(Call {
            to,
            real: to,
            dynamic: false,
            args: arg.into_iter().collect(),
            given: Vec::new(),
            made_for: Vec::new(),
            result,
            types: Vec::new(),
            run: Vec::new(),
            hidden: Vec::new(),
            by: None,
            next: Some(1),
            line: 1,
        }));
        let local = Local {
            name: None,
            may_change: false,
            holds: false,
            lends: false,
            tells: false,
        };
        let inside = Inside {
            locals: vec![local; 3],
            blocks: vec![
                Block { writes, end: call },
                Block {
                    writes: behind,
                    end: End::Return,
                },
            ],
            crashes: Vec::new(),
        };
        self.bodies.push((body, inside));
    }
}

/// What the one check of `check` finds in the crates of these drafts, within a bound.
fn answer(drafts: Vec<Draft>, check: &str, bound: Bound) -> Answer {
    asked(drafts, check, bound).expect("an answer")
}

/// The same, where the check may be refused.
fn asked(drafts: Vec<Draft>, check: &str, bound: Bound) -> Result<Answer, Refused> {
    let folder = TempDir::new().expect("a folder");
    for (at, draft) in drafts.into_iter().enumerate() {
        let bytes = draft.written().expect("facts");
        fs::write(folder.path().join(format!("{at}.flow")), bytes).expect("a file");
    }
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let program = Program::new(&facts);
    let checks = Check::read(check).expect("a check");
    checks[0].run_within(&program, bound)
}

/// What a check says of each function of these crates, and whether it says that tests were read.
fn says(drafts: Vec<Draft>, check: &str) -> (Vec<(String, Says)>, bool) {
    let answer = answer(drafts, check, Bound::default());
    let places = answer.places.into_iter().map(|place| {
        let says = match place.truth {
            Truth::Holds => Holds,
            Truth::DoesNotHold(_) => Not,
            Truth::HoldsUnless(_) => HoldsUnless,
            Truth::DoesNotHoldUnless(_) => NotUnless,
            Truth::NotKnown(_) => Open,
        };
        let name = place.function.rsplit("::").next().unwrap_or_default();
        (name.to_owned(), says)
    });
    (places.collect(), answer.not_read.tests)
}

/// A crate that is built with its tests and without them holds each function twice.
#[test]
fn a_function_counts_once_beside_its_tests() {
    let crate_of = |tests| {
        let mut draft = draft(tests);
        let answer = draft.place(0, false);
        draft.function("calls", Vec::new(), ("act", None, answer), Vec::new());
        draft
    };
    let check = "check it\nfind call of act\nmust in calls";
    let once = told([("calls", Holds)]);
    assert_eq!(says(vec![crate_of(false)], check), (once.clone(), false));
    assert_eq!(
        says(vec![crate_of(false), crate_of(true)], check),
        (once, true)
    );
}

/// The crate that has the type may make one as well.
#[test]
fn a_field_of_a_type_that_was_not_read_is_not_told_by_its_setters() {
    let mut draft = draft(false);
    let (made, field) = (draft.place(1, false), draft.place(1, true));
    let path = draft.place(2, false);
    let set = Write {
        to: field.clone(),
        makes: Makes::Same,
        of: vec![Value::Place(path.clone())],
        line: 1,
    };
    draft.function("sets", Vec::new(), ("path", None, path), vec![set]);
    let answer = draft.place(0, false);
    let given = Some(Value::Place(field));
    draft.function(
        "writes",
        Vec::new(),
        ("write", given, answer.clone()),
        Vec::new(),
    );
    let fixed = Value::Fixed(draft.name("\"/tmp\"".to_owned()));
    let other = Write {
        to: made,
        makes: Makes::Made(draft.name("other::Other".to_owned())),
        of: vec![fixed],
        line: 1,
    };
    draft.function("makes", vec![other], ("act", None, answer), Vec::new());
    let check = "check it\nfind call of write\nmust arg 1 from call of path";
    assert_eq!(says(vec![draft], check).0, told([("writes", Open)]));
}

/// The name of each kind of the facts. A new kind does not compile here until it has a name, and then a case below.
trait Named {
    fn kind(&self) -> &'static str;
}

impl Named for Makes<Name> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Borrow => "borrow",
            Self::Made(_) => "made",
            Self::Closure(_) => "closure",
            Self::Tuple => "tuple",
            Self::VariantOf(_) => "variant_of",
            Self::Compared { .. } => "compared",
            Self::Not => "not",
            Self::Computed => "computed",
            Self::Untold => "untold",
        }
    }
}

impl Named for Step<Name> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Behind => "behind",
            Self::Variant(_) => "variant",
            Self::Field(_) => "field",
            Self::Part(_) => "part",
            Self::Element => "element",
        }
    }
}

impl Named for Value<Name> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Place(_) => "place",
            Self::Fixed(_) => "fixed",
            Self::Named(_) => "named",
            Self::Function(_) => "function",
            Self::Untold(_) => "untold",
        }
    }
}

impl Named for End<Name> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Call(_) => "call",
            Self::Switch { .. } => "switch",
            Self::Drop { .. } => "drop",
            Self::Go(_) => "go",
            Self::Return => "return",
            Self::Dead => "dead",
        }
    }
}

/// What is asked of a value that one write makes, whole or a part of it, behind this end of the block.
struct Asked {
    makes: Makes<Name>,
    of: Vec<Value<Name>>,
    step: Option<Step<Name>>,
    end: End<Name>,
}

impl Asked {
    /// Adds a function that hands the value on, and answers its name.
    fn put(self, draft: &mut Draft, name: &str) {
        let (answer, value) = (draft.place(0, false), draft.place(1, false));
        let mut given = value.clone();
        given.steps.extend(self.step);
        let writes = Write {
            to: value,
            makes: self.makes,
            of: self.of,
            line: 1,
        };
        let written = Write {
            to: answer.clone(),
            makes: Makes::Made(draft.name("made::Written".to_owned())),
            of: vec![Value::Place(given)],
            line: 1,
        };
        draft.function(name, vec![writes], ("act", None, answer), vec![written]);
        let (_, inside) = draft.bodies.last_mut().expect("a function");
        inside.blocks[0].end = self.end;
    }
}

/// A yes or a no comes out of what the program has a rule for alone.
#[test]
fn each_kind_of_the_facts_has_an_answer() {
    const CHECK: &str = "check it\nfind make of Written\nmust arg 1 from call of path";
    let mut draft = draft(false);
    let path = Value::Function(draft.name("made::path".to_owned()));
    let fixed = Value::Fixed(draft.name("\"/tmp\"".to_owned()));
    let both = vec![path.clone(), fixed.clone()];
    let other = draft.name("other::Two".to_owned());
    let field = draft.name("other::Two::one".to_owned());
    let mut want = Vec::new();
    let mut ask = |draft: &mut Draft, name: String, asked: Asked, says: Says| {
        asked.put(draft, &name);
        want.push((name, says));
    };
    // What is made of both is from there in part alone.
    for (makes, of, says) in [
        (Makes::Same, vec![path.clone()], Holds),
        (Makes::Borrow, vec![path.clone()], Holds),
        (Makes::Made(other), both.clone(), Open),
        (Makes::Closure(other), vec![path.clone()], Open),
        (Makes::Tuple, both.clone(), Open),
        (Makes::VariantOf(other), vec![path.clone()], Holds),
        (
            Makes::Compared {
                test: Test::Less,
                total: true,
            },
            both.clone(),
            Open,
        ),
        (Makes::Not, vec![path.clone()], Holds),
        (Makes::Computed, both.clone(), Open),
        (Makes::Untold, vec![path.clone()], Open),
    ] {
        let name = format!("makes_{}", makes.kind());
        let (step, end) = (None, End::Go(1));
        ask(
            &mut draft,
            name,
            Asked {
                makes,
                of,
                step,
                end,
            },
            says,
        );
    }
    for (step, of_made, of_tuple) in [
        (Step::Behind, Open, Open),
        (Step::Variant(draft.name("Else".to_owned())), Open, Open),
        (Step::Field(field), Open, Open),
        (Step::Part(1), Open, Not),
        (Step::Element, Open, Open),
    ] {
        for (makes, says) in [(Makes::Made(other), of_made), (Makes::Tuple, of_tuple)] {
            let name = format!("step_{}_of_{}", step.kind(), makes.kind());
            let asked = Asked {
                makes,
                of: both.clone(),
                step: Some(step.clone()),
                end: End::Go(1),
            };
            ask(&mut draft, name, asked, says);
        }
    }
    let unset = draft.place(2, false);
    let unread = Value::Function(draft.name("other::unread".to_owned()));
    for (at, (value, says)) in [
        (Value::Place(unset.clone()), Open),
        (fixed, Not),
        (Value::Named(draft.name("other::NAME".to_owned())), Not),
        (path.clone(), Holds),
        (unread, Open),
        (Value::Untold(Vec::new()), Open),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("value_{}_{at}", value.kind());
        let asked = Asked {
            makes: Makes::Same,
            of: vec![value],
            step: None,
            end: End::Go(1),
        };
        ask(&mut draft, name, asked, says);
    }
    let first = draft.name("other::first".to_owned());
    let call = Call {
        to: first,
        real: first,
        dynamic: false,
        args: vec![path.clone()],
        given: Vec::new(),
        made_for: Vec::new(),
        result: draft.place(1, false),
        types: Vec::new(),
        run: Vec::new(),
        hidden: Vec::new(),
        by: None,
        next: Some(1),
        line: 1,
    };
    let switch = End::Switch {
        on: Value::Untold(Vec::new()),
        values: Vec::new(),
        other: 1,
    };
    let drop = End::Drop {
        of: unset,
        runs: Vec::new(),
        next: 1,
        line: 1,
    };
    for (end, says) in [
        // What a function that was not read makes of it is not told.
        (End::Call(Box::new(call)), Open),
        (switch, Holds),
        (drop, Holds),
        (End::Go(1), Holds),
        // Nothing leads on from there, and the value is the one that it was given.
        (End::Return, Holds),
        (End::Dead, Holds),
    ] {
        let name = format!("end_{}", end.kind());
        let asked = Asked {
            makes: Makes::Same,
            of: vec![path.clone()],
            step: None,
            end,
        };
        ask(&mut draft, name, asked, says);
    }
    want.sort_by(|(one, _), (other, _)| one.cmp(other));
    assert_eq!(says(vec![draft], CHECK).0, want);
}

/// A library and its program share their names: what the program has is not what it calls in the library.
#[test]
fn a_program_is_told_apart_from_its_library() {
    let mut library = draft(false);
    let answer = library.place(0, false);
    library.function("make", Vec::new(), ("fixed", None, answer), Vec::new());
    let mut program = draft(false);
    program.root = "src/main.rs".to_owned();
    let answer = program.place(0, false);
    let good = ("path", None, answer.clone());
    program.function("make@program", Vec::new(), good, Vec::new());
    let (one, other) = (program.place(1, false), program.place(2, false));
    for (name, calls, made) in [
        ("of_library@program", "make", one),
        ("of_program@program", "make@program", other),
    ] {
        let given = Value::Place(made.clone());
        let write = Write {
            to: answer.clone(),
            makes: Makes::Made(program.name("made::Written@program".to_owned())),
            of: vec![given],
            line: 1,
        };
        program.function(name, Vec::new(), (calls, None, made), vec![write]);
    }
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(vec![library, program], check).0,
        told([("of_library", Open), ("of_program", Holds)])
    );
}

/// A program in which each of so many functions answers what the next one does and the last one what `path` answers, and
/// `writes` makes something of what the first one answers.
fn made_in(steps: usize) -> Draft {
    let mut draft = draft(false);
    let answer = draft.place(0, false);
    for step in 0..steps {
        let next = match step + 1 == steps {
            true => "path".to_owned(),
            false => format!("step{}", step + 1),
        };
        let call = (next.as_str(), None, answer.clone());
        draft.function(&format!("step{step}"), Vec::new(), call, Vec::new());
    }
    let made = draft.place(1, false);
    let write = Write {
        to: answer,
        makes: Makes::Made(draft.name("made::Written".to_owned())),
        of: vec![Value::Place(made.clone())],
        line: 1,
    };
    draft.function("writes", Vec::new(), ("step0", None, made), vec![write]);
    draft
}

#[test]
fn a_value_is_followed_through_many_functions() {
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(vec![made_in(21_000)], check).0,
        told([("writes", Holds)])
    );
}

/// A function that answers itself, and two that answer each other.
#[test]
fn functions_that_answer_one_another_lead_to_no_answer() {
    let mut draft = draft(false);
    let answers = [
        ("round", "round"),
        ("one", "other_one"),
        ("other_one", "one"),
    ];
    for (name, answer) in answers {
        let of = |draft: &mut Draft, path: &str| {
            vec![Value::Function(draft.name(format!("made::{path}")))]
        };
        let back = Write {
            to: draft.place(0, false),
            makes: Makes::Same,
            of: of(&mut draft, answer),
            line: 1,
        };
        let made = Write {
            to: draft.place(0, false),
            makes: Makes::Made(draft.name("made::Written".to_owned())),
            of: of(&mut draft, name),
            line: 2,
        };
        let call = ("path", None, draft.place(1, false));
        draft.function(name, vec![back], call, Vec::new());
        let call = ("path", None, draft.place(1, false));
        draft.function(&format!("writes_{name}"), Vec::new(), call, vec![made]);
    }
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(vec![draft], check).0,
        told([
            ("writes_one", Open),
            ("writes_other_one", Open),
            ("writes_round", Open)
        ])
    );
}

/// The first place takes all that the check may take. The second one would be a plain no, and nobody looked at it.
#[test]
fn a_place_behind_the_bound_is_no_yes_and_no_no() {
    let program = || {
        let mut draft = made_in(1_000);
        let write = Write {
            to: draft.place(0, false),
            makes: Makes::Made(draft.name("made::Written".to_owned())),
            of: vec![Value::Fixed(draft.name("7".to_owned()))],
            line: 2,
        };
        let call = ("other", None, draft.place(1, false));
        draft.function("writes_fixed", Vec::new(), call, vec![write]);
        vec![draft]
    };
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(program(), check).0,
        told([("writes", Holds), ("writes_fixed", Not)])
    );
    let bound = Bound {
        steps: 100,
        ..Bound::default()
    };
    let ended = answer(program(), check, bound);
    assert_eq!(ended.counted(), (0, 0, 2), "{ended}");
    let told = ended.to_string();
    assert_eq!(told.matches("ended at its bound").count(), 2, "{told}");
}

/// Functions that each run the next one, far more than a look at all of them for each could take.
#[test]
fn a_long_way_through_functions_is_followed() {
    const LENGTH: usize = 4000;
    let mut draft = draft(false);
    for at in 0..LENGTH {
        let calls = match at {
            0 => "checked".to_owned(),
            at => format!("runs_{}", at - 1),
        };
        let answer = draft.place(0, false);
        draft.function(
            &format!("runs_{at}"),
            Vec::new(),
            (&calls, None, answer),
            Vec::new(),
        );
    }
    let answer = draft.place(0, false);
    let last = format!("runs_{}", LENGTH - 1);
    draft.function("behind", Vec::new(), (&last, None, answer), Vec::new());
    let (_, behind) = draft.bodies.last_mut().expect("a function");
    let mut act = behind.blocks[0].clone();
    if let End::Call(call) = &mut act.end {
        call.next = Some(2);
    }
    behind.blocks.insert(1, act);
    let act = draft.name("made::act".to_owned());
    let (_, behind) = draft.bodies.last_mut().expect("a function");
    if let End::Call(call) = &mut behind.blocks[1].end {
        (call.to, call.real) = (act, act);
    }
    let check = "check it\nfind call of act\nmust after call of checked";
    assert_eq!(says(vec![draft], check).0, told([("behind", Holds)]));
}

/// The beginning of a name is no folder.
#[test]
fn a_folder_is_compared_by_whole_names() {
    let below = |folder: &str| {
        let mut draft = draft(false);
        let result = draft.place(0, false);
        draft.function("calls", Vec::new(), ("act", None, result), Vec::new());
        let check = format!("check it\nfind call of act\nmust in {folder}");
        let answer = asked(vec![draft], &check, Bound::default());
        answer.map(says_of).ok()
    };
    assert_eq!(below("src/"), Some(told([("calls", Holds)])));
    assert_eq!(below("src/li"), None);
}

/// A word that stands in a file which no crate read leaves the check open, as one in a function that was left out does.
#[test]
fn a_file_that_no_crate_read_is_found_by_its_words() {
    let mut draft = draft(false);
    let result = draft.place(0, false);
    draft.function("calls", Vec::new(), ("act", None, result), Vec::new());
    let read = draft.name("src/lib.rs".to_owned());
    let unread = draft.name("src/windows.rs".to_owned());
    let word = draft.name("act".to_owned());
    draft.files = vec![read];
    draft.around = [(read, Vec::new()), (unread, vec![word])]
        .map(|(file, words)| Beside { file, words })
        .into();
    let check = "check it\nfind call of act\nmust in calls";
    let answer = answer(vec![draft], check, Bound::default());
    assert_eq!(
        answer
            .not_read
            .named
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["`act` stands in src/windows.rs, which was not read"]
    );
    assert_eq!(answer.outcome(), Outcome::Open);
}
