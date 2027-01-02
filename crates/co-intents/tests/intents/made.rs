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

/// A local, or the field `other::Other::path` of it.
fn place(draft: &mut Draft, local: usize, of_field: bool) -> Place<Name> {
    let field =
        of_field.then(|| Step::Field(draft.name("other::Other::path".to_owned())));
    Place {
        local,
        steps: field.into_iter().collect(),
    }
}

/// Adds a function without arguments, in which these writes stand before the call of a function with this argument.
fn function(
    draft: &mut Draft,
    name: &str,
    writes: Vec<Write<Name>>,
    (calls, arg, result): (&str, Option<Value<Name>>, Place<Name>),
    behind: Vec<Write<Name>>,
) {
    let path = draft.name(format!("made::{name}"));
    let to = draft.name(format!("made::{calls}"));
    let body = Body {
        path,
        item: path,
        kind: Kind::Function,
        file: draft.name("src/lib.rs".to_owned()),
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
    draft.bodies.push((body, inside));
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
        let answer = place(&mut draft, 0, false);
        function(
            &mut draft,
            "calls",
            Vec::new(),
            ("act", None, answer),
            Vec::new(),
        );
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
    let (made, field) = (place(&mut draft, 1, false), place(&mut draft, 1, true));
    let path = place(&mut draft, 2, false);
    let set = Write {
        to: field.clone(),
        makes: Makes::Same,
        of: vec![Value::Place(path.clone())],
        line: 1,
    };
    function(
        &mut draft,
        "sets",
        Vec::new(),
        ("path", None, path),
        vec![set],
    );
    let answer = place(&mut draft, 0, false);
    let given = Some(Value::Place(field));
    function(
        &mut draft,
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
    function(
        &mut draft,
        "makes",
        vec![other],
        ("act", None, answer),
        Vec::new(),
    );
    let check = "check it\nfind call of write\nmust arg 1 from call of path";
    assert_eq!(says(vec![draft], check).0, told([("writes", Open)]));
}

/// A library and its program share their names: what the program has is not what it calls in the library.
#[test]
fn a_program_is_told_apart_from_its_library() {
    let mut library = draft(false);
    let answer = place(&mut library, 0, false);
    function(
        &mut library,
        "make",
        Vec::new(),
        ("fixed", None, answer),
        Vec::new(),
    );
    let mut program = draft(false);
    program.root = "src/main.rs".to_owned();
    let answer = place(&mut program, 0, false);
    let good = ("path", None, answer.clone());
    function(&mut program, "make@program", Vec::new(), good, Vec::new());
    let (one, other) = (place(&mut program, 1, false), place(&mut program, 2, false));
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
        function(
            &mut program,
            name,
            Vec::new(),
            (calls, None, made),
            vec![write],
        );
    }
    let check = "check it\nfind make of Written\nmust arg 1 from call of path";
    assert_eq!(
        says(vec![library, program], check).0,
        told([("of_library", Open), ("of_program", Holds)])
    );
}
