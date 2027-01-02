//! What is read of a file of functions' code, and what not.

use co_facts::flow::{
    Block,
    Body,
    Call,
    CrateFacts,
    Draft,
    End,
    Inside,
    Kind,
    Local,
    Makes,
    NoFacts,
    Place,
    Value,
    Write,
};

/// A crate of one function, `fill`, with two locals and two blocks: the first gives `local` to what it gives back and goes to
/// the block `next`.
fn written(local: usize, next: usize, args: usize) -> Vec<u8> {
    let mut draft = Draft::new("shop".to_owned());
    let path = draft.name("shop::fill".to_owned());
    let file = draft.name("src/lib.rs".to_owned());
    let place = |local| Place {
        local,
        steps: Vec::new(),
    };
    let body = Body {
        path,
        item: path,
        kind: Kind::Function,
        file,
        line: 3,
        args,
        implements: None,
        of_type: None,
        written_by: None,
    };
    let inside = Inside {
        locals: [None, Some(draft.name("cup".to_owned()))]
            .map(|name| Local {
                name,
                may_change: false,
                holds: false,
                lends: false,
                tells: false,
            })
            .into(),
        blocks: vec![
            Block {
                writes: vec![Write {
                    to: place(0),
                    makes: Makes::Same,
                    of: vec![Value::Place(place(local))].into(),
                    line: 4,
                }],
                end: End::Go(next),
            },
            Block {
                writes: Vec::new(),
                end: End::Return,
            },
        ],
        crashes: Vec::new(),
    };
    draft.files.push(file);
    draft.bodies.push((body, inside));
    draft.written().expect("it is written")
}

/// Breaks: refuse a whole file, or lose what it says.
#[test]
fn a_whole_file_is_read() -> Result<(), NoFacts> {
    let facts = CrateFacts::checked(&written(1, 1, 1))?;
    assert_eq!(facts.name(), "shop");
    let paths: Vec<_> = facts.bodies().map(|body| body.path).collect();
    assert_eq!(paths, ["shop::fill"]);
    assert_eq!(facts.inside(0).locals[1].name, Some("cup"));
    Ok(())
}

/// Breaks: lose a value of a write, or read them in another order, by how many there are.
#[test]
fn a_write_keeps_each_of_its_values() -> Result<(), NoFacts> {
    let mut draft = Draft::new("shop".to_owned());
    let path = draft.name("shop::fill".to_owned());
    let all = ["tea", "milk", "sugar"];
    let values = all.map(|text| Value::Fixed(draft.name(text.to_owned())));
    let writes = (0..=all.len()).map(|many| Write {
        to: Place {
            local: 0,
            steps: Vec::new(),
        },
        makes: Makes::Tuple,
        of: values[..many].to_vec().into(),
        line: 4,
    });
    let inside = Inside {
        locals: vec![Local {
            name: None,
            may_change: false,
            holds: false,
            lends: false,
            tells: false,
        }],
        blocks: vec![Block {
            writes: writes.collect(),
            end: End::Return,
        }],
        crashes: Vec::new(),
    };
    let body = Body {
        path,
        item: path,
        kind: Kind::Function,
        file: path,
        line: 3,
        args: 0,
        implements: None,
        of_type: None,
        written_by: None,
    };
    draft.bodies.push((body, inside));
    let facts = CrateFacts::checked(&draft.written().expect("it is written"))?;
    let inside = facts.inside(0);
    for (many, write) in inside.blocks[0].writes.iter().enumerate() {
        let read = write.of.iter().map(|value| match value {
            Value::Fixed(text) => *text,
            other => panic!("{other:?}"),
        });
        assert_eq!(read.collect::<Vec<_>>(), all[..many]);
    }
    assert_eq!(inside.blocks[0].writes.len(), all.len() + 1);
    Ok(())
}

/// Breaks: let a file pass whose digest is right and which names a local, a block or an argument that the function has not:
/// whoever follows it would end.
#[test]
fn a_file_that_leads_astray_is_not_read() {
    for (local, next, args) in [(2, 1, 1), (1, 2, 1), (1, 1, 2)] {
        let bytes = written(local, next, args);
        let read = CrateFacts::checked(&bytes);
        assert!(matches!(read, Err(NoFacts::Astray)), "{read:?}");
    }
}

/// Breaks: let a file of some MB take as many GB once it is read, in its lists or in the calls that stand beside them.
#[test]
fn a_file_that_would_fill_the_memory_is_not_read() -> Result<(), NoFacts> {
    const MB: usize = 1024 * 1024;
    let named = || {
        let mut draft = Draft::new("shop".to_owned());
        let path = draft.name("shop::fill".to_owned());
        (draft, path)
    };
    let (_, path) = named();
    let body = Body {
        path,
        item: path,
        kind: Kind::Function,
        file: path,
        line: 3,
        args: 0,
        implements: None,
        of_type: None,
        written_by: None,
    };
    let result = Local {
        name: None,
        may_change: false,
        holds: false,
        lends: false,
        tells: false,
    };
    let call = Call {
        to: path,
        real: path,
        dynamic: false,
        args: Vec::new().into(),
        result: Place {
            local: 0,
            steps: Vec::new(),
        },
        types: Box::default(),
        run: Box::default(),
        hidden: Box::default(),
        by: None,
        next: None,
        line: 3,
    };
    let beside = size_of_val(&call);
    for (end, beside, most) in [
        (End::Return, 0, 8 * MB),
        (End::Call(Box::new(call)), beside, 20 * MB),
    ] {
        let block = Block {
            writes: Vec::new(),
            end,
        };
        let too_many = 256 * MB / (size_of_val(&block) + beside) + 1;
        let inside = Inside {
            locals: vec![result.clone()],
            blocks: vec![block; too_many],
            crashes: Vec::new(),
        };
        let (mut draft, _) = named();
        draft.bodies.push((body.clone(), inside));
        let bytes = draft.written().expect("it is written");
        assert!(bytes.len() < most, "{}", bytes.len());
        let read = CrateFacts::checked(&bytes).map(|facts| facts.name().to_owned());
        assert!(matches!(read, Err(NoFacts::TooMuch(256))), "{read:?}");
    }
    // The next one begins anew.
    CrateFacts::checked(&written(1, 1, 1)).map(drop)
}

/// Breaks: end, or read something, at a file that was cut off or of which one byte is another.
#[test]
fn a_damaged_file_is_not_read() {
    let whole = written(1, 1, 1);
    for at in 0..whole.len() {
        assert!(CrateFacts::checked(&whole[..at]).is_err(), "cut at {at}");
        let mut other = whole.clone();
        other[at] ^= 1;
        assert!(CrateFacts::checked(&other).is_err(), "another byte at {at}");
    }
}
