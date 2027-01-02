//! What is read of a file of functions' code, and what not.

use co_facts::flow::{
    Block,
    Body,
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
                    of: vec![Value::Place(place(local))],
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

/// Break: let a file of some MB take as many GB once it is read.
#[test]
fn a_file_that_would_fill_the_memory_is_not_read() -> Result<(), NoFacts> {
    let mut draft = Draft::new("shop".to_owned());
    let path = draft.name("shop::fill".to_owned());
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
    let empty = Block {
        writes: Vec::new(),
        end: End::Return,
    };
    let too_many = 256 * 1024 * 1024 / size_of_val(&empty) + 1;
    let inside = Inside {
        locals: vec![result],
        blocks: vec![empty; too_many],
        crashes: Vec::new(),
    };
    draft.bodies.push((body, inside));
    let bytes = draft.written().expect("it is written");
    assert!(bytes.len() < 4 * 1024 * 1024, "{}", bytes.len());
    let read = CrateFacts::checked(&bytes).map(|facts| facts.name().to_owned());
    assert!(matches!(read, Err(NoFacts::TooMuch(256))), "{read:?}");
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
