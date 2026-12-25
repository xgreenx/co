//! Names the folder cargo puts this build into: a program without a settings file serves the sample there, and where a
//! note beside its copy names that folder.

use std::env;
use std::ffi::OsStr;
use std::path::Path;

fn main() -> Result<(), &'static str> {
    println!("cargo::rerun-if-changed=build.rs");
    let out = env::var_os("OUT_DIR").ok_or("no OUT_DIR")?;
    // `target/debug` of `target/debug/build/<this crate and its hash>/out`.
    let output = Path::new(&out)
        .ancestors()
        .find(|folder| folder.file_name() == Some(OsStr::new("build")))
        .and_then(Path::parent)
        .and_then(Path::to_str)
        .ok_or("OUT_DIR lies in no `build` folder that UTF-8 names")?;
    println!("cargo::rustc-env=CO_OUTPUT={output}");
    Ok(())
}
