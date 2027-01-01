//! `co slack`, on the binary.

use std::{
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
};

use co_reader::{
    Page,
    Shelf,
    SlackLevel,
};

/// The look-ups answer from the file alone: a home without a company, a session or a sign-in is enough.
/// Break: read the company's store before the file.
#[test]
fn the_look_ups_of_an_answer_are_served_from_its_file() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let file = home.path().join("shelf.json");
    let shelf = Shelf {
        pages: vec![Page {
            name: "versions".to_owned(),
            text: "shop on production: 1.4.2".to_owned(),
            level: SlackLevel::Company,
        }],
        ..Shelf::default()
    };
    fs::write(&file, serde_json::to_vec(&shelf)?)?;
    let mut look = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["slack", "look", "--git", "git"])
        .arg(&file)
        .env_clear()
        .env("HOME", home.path())
        .current_dir(home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"page","arguments":{"name":"versions"}}}"#;
    look.stdin
        .take()
        .ok_or("no input")?
        .write_all(call.as_bytes())?;
    let out = look.wait_with_output()?;

    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8(out.stdout)?;
    assert!(
        said.contains(r"#1\npage versions\n1: shop on production: 1.4.2\n"),
        "{said}"
    );
    Ok(())
}

#[test]
fn a_file_that_is_no_shelf_is_refused_by_its_name() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let file = home.path().join("shelf.json");
    fs::write(&file, "{}")?;
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["slack", "look", "--git", "git"])
        .arg(&file)
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .output()?;
    assert!(!out.status.success());
    let said = String::from_utf8(out.stderr)?;
    assert!(said.contains("shelf.json: missing field `files`"), "{said}");
    Ok(())
}
