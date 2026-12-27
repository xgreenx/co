//! What `git cat-file --batch` prints, read object by object.

use co_github::{
    GitObject,
    GitObjectError,
    GitObjects,
};

/// The blob `data` with the id `id`.
fn blob(id: &str, data: &str) -> GitObject {
    GitObject {
        id: id.to_owned(),
        kind: "blob".to_owned(),
        data: data.as_bytes().to_vec(),
    }
}

/// Each name's answer is its own, whatever the one before it holds. Break: leave out the newline git writes after an
/// object, and the next one's line is not found.
#[test]
fn each_name_gets_its_own_object_or_none() {
    let mut read =
        GitObjects::of(b"aa blob 4\na\nb\n\nHEAD:gone from here missing\nbb blob 0\n\n");
    assert_eq!(read.read(), Ok(Some(blob("aa", "a\nb\n"))));
    assert_eq!(read.read(), Ok(None));
    assert_eq!(read.read(), Ok(Some(blob("bb", ""))));
    assert_eq!(read.read(), Err(GitObjectError::NoHeader));
}

/// An answer that ends too early, or a line of another form, is an error and never an object. Break: take what is there
/// for the whole object.
#[test]
fn a_cut_answer_is_no_object() {
    assert_eq!(
        GitObjects::of(b"aa blob 9\nhalf").read(),
        Err(GitObjectError::Short)
    );
    let odd = Err(GitObjectError::Header(
        "fatal: not a git repository".to_owned(),
    ));
    assert_eq!(GitObjects::of(b"fatal: not a git repository\n").read(), odd);
}
