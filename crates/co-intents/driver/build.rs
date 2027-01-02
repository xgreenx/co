//! Tells the driver where its compiler lies: it links that one's library, and crates are read by its standard library.

use std::{
    env,
    error::Error,
    process::Command,
};

fn main() -> Result<(), Box<dyn Error>> {
    let rustc = env::var_os("RUSTC").ok_or("cargo names no compiler")?;
    let output = Command::new(rustc).args(["--print", "sysroot"]).output()?;
    let sysroot = String::from_utf8(output.stdout)?;
    let sysroot = sysroot.trim_end();
    println!("cargo::rustc-link-arg-bins=-Wl,-rpath,{sysroot}/lib");
    println!("cargo::rustc-env=DRIVER_SYSROOT={sysroot}");
    println!("cargo::rerun-if-changed=build.rs");
    Ok(())
}
