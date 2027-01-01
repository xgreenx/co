//! Names what makes an index, by a digest of the code of this crate but for `apart`, of the facts' form, of what tells deployed
//! contracts from others, and of each clippy: an index that other code made is made anew.

use co_facts::Code;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let digest = Code {
        parts: &[
            "src",
            "../co-facts/src",
            "../co-core/src/solidity.rs",
            "../../clippy",
        ],
        without: &["src/apart.rs", "src/apart"],
    }
    .digest()?;
    println!("cargo::rustc-env=CO_CALLERS_CODE={digest}");
    Ok(())
}
