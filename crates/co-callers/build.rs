//! Names what makes an index, by a digest of [`Code::OF_INDEX`]: an index that other code made is made anew.

use co_facts::Code;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let digest = Code::OF_INDEX.digest()?;
    println!("cargo::rustc-env=CO_CALLERS_CODE={digest}");
    Ok(())
}
