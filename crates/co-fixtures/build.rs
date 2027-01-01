//! Writes the one program that each stand-in of a test is a link to.

use std::{
    env,
    fs::{
        self,
        Permissions,
    },
    io,
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

/// Runs the text beside the name it was started by, as if that text stood in its own file.
const STAND_IN: &str = "#!/bin/sh\n. \"${0%/*}/.${0##*/}.text\"\n";

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    let out = env::var_os("OUT_DIR").ok_or(io::ErrorKind::NotFound)?;
    let program = Path::new(&out).join("stand-in");
    if program.exists() {
        fs::remove_file(&program)?;
    }
    fs::write(&program, STAND_IN)?;
    // A test that wrote through its link would change the stand-ins of all others.
    fs::set_permissions(&program, Permissions::from_mode(0o555))
}
