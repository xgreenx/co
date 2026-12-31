//! `co-licences`: the licence texts of all code of others inside `co`, on standard output.

use std::{
    env,
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
};

use co_licences::{
    Checkout,
    Missing,
};

const USAGE: &str = "\
Writes the licence texts of all code of others inside the `co` program of the checkout that you stand in to standard output.

  co-licences <target triple>

`sh clippy/fetch.sh <version>` comes first. It exits 1 when a crate names a licence that licences/crates.toml does not
accept, a text is missing, or a line of crates.toml fits no crate.
";

fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let target = match words.as_slice() {
        [target] => target.to_str().filter(|target| !target.starts_with('-')),
        _ => None,
    };
    let (said, code) = match target.map(page) {
        Some(Ok(page)) => {
            let printed = io::stdout().write_all(page.as_bytes());
            return printed.map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS);
        }
        Some(Err(why)) => (format!("licences: {why}\n"), ExitCode::FAILURE),
        None => (USAGE.to_owned(), ExitCode::from(2)),
    };
    // Standard error may be closed; the exit code still tells the end.
    io::stderr().write_all(said.as_bytes()).ok();
    code
}

fn page(target: &str) -> Result<String, Missing> {
    let here = env::current_dir().map_err(|source| Missing::File {
        path: ".".into(),
        source,
    })?;
    Checkout::around(&here)?.page(target)
}
