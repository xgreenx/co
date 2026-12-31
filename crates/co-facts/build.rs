//! Names what makes the facts, by a digest of their form and of each clippy.

#[path = "src/code.rs"]
#[expect(
    unreachable_pub,
    reason = "the crate shows it to the build scripts of others"
)]
mod code;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let digest = code::Code {
        parts: &["src", "../../clippy"],
        without: &[],
    }
    .digest()?;
    println!("cargo::rustc-env=CO_FACTS_CODE={digest}");
    Ok(())
}
