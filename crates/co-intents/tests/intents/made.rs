//! Facts that a test puts together itself: of a crate with its tests, and of a type whose crate was not read.

use std::fs;

use super::{
    Says::{
        self,
        Holds,
        Not,
        Open,
    },
    told,
};
use co_intents::{
    Check,
    CrateFacts,
    Program,
    Truth,
    facts::{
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
        let call = End::Call(Call {
            to,
            real: to,
            dynamic: false,
            args: arg.into_iter().collect(),
            result,
            types: Vec::new(),
            run: Vec::new(),
            next: Some(1),
            line: 1,
        });
        let local = Local {
            name: None,
            may_change: false,
            holds: false,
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
        };
        self.bodies.push((body, inside));
    }
}

/// What a check says of each function of these crates, and whether it says that tests were read.
fn says(drafts: Vec<Draft>, check: &str) -> (Vec<(String, Says)>, bool) {
    let folder = TempDir::new().expect("a folder");
    for (at, draft) in drafts.into_iter().enumerate() {
        let bytes = draft.written().expect("facts");
        fs::write(folder.path().join(format!("{at}.facts")), bytes).expect("a file");
    }
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let program = Program::new(&facts);
    let checks = Check::read(check).expect("a check");
    let answer = checks[0].run(&program).expect("an answer");
    let places = answer.places.into_iter().map(|place| {
        let says = match place.truth {
            Truth::Holds => Holds,
            Truth::DoesNotHold(_) => Not,
            Truth::NotKnown(_) => Open,
        };
        let name = place.function.rsplit("::").next().unwrap_or_default();
        (name.to_owned(), says)
    });
    (places.collect(), answer.tests)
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

/// A list of a crate that was not read may answer any one of what lies in it.
#[test]
fn one_piece_read_by_a_function_that_was_not_read_is_not_known() {
    let mut draft = draft(false);
    let (answer, list) = (draft.place(0, false), draft.place(1, false));
    let first = draft.place(2, false);
    let path = Value::Function(draft.name("made::path".to_owned()));
    let fixed = Value::Fixed(draft.name("\"/tmp\"".to_owned()));
    for (name, holds) in [
        ("of_one", vec![path.clone()]),
        ("of_two", vec![fixed, path]),
    ] {
        let lists = Write {
            to: list.clone(),
            makes: Makes::Tuple,
            of: holds,
            line: 1,
        };
        let writes = Write {
            to: answer.clone(),
            makes: Makes::Made(draft.name("made::Written".to_owned())),
            of: vec![Value::Place(first.clone())],
            line: 1,
        };
        let given = Some(Value::Place(list.clone()));
        let call = ("first", given, first.clone());
        draft.function(name, vec![lists], call, vec![writes]);
    }
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(vec![draft], check).0,
        told([("of_one", Holds), ("of_two", Open)])
    );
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

/// Each function answers what the next one does, and the last one answers what is asked for.
#[test]
fn a_value_that_is_made_in_too_many_steps_is_not_known() {
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    let made_in = |steps: usize| {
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
        says(vec![draft], check).0
    };
    assert_eq!(made_in(1_000), told([("writes", Holds)]));
    assert_eq!(made_in(21_000), told([("writes", Open)]));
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
