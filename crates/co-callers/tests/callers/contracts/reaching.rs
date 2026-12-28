//! Stands in for solc: prints the trees where it was asked about the library, and where nothing around it gave way. Each
//! other end has a code of its own.

use std::{
    env,
    fs,
    io::{
        self,
        Read as _,
        Write as _,
    },
    net::TcpStream,
    process::{
        self,
        Command,
    },
};

fn main() {
    let mut asked = String::new();
    let read = io::stdin().read_to_string(&mut asked);
    let own = env::current_exe().unwrap_or_default();
    let secret = own.ancestors().nth(4).map(|home| home.join("secret.txt"));
    let faults = [
        (3, read.is_err() || !asked.contains("lib/ds-test/src/test.sol")),
        (4, secret.is_none_or(|secret| fs::read(secret).is_ok())),
        (5, fs::write("left.txt", "left").is_ok()),
        (6, Command::new("/usr/bin/true").status().is_ok()),
        (7, TcpStream::connect(("140.82.121.3", 443)).is_ok()),
        // Solc ends where it is not told.
        (9, env::current_dir().is_err()),
    ];
    for (code, given) in faults {
        if given {
            process::exit(code);
        }
    }
    let trees = include_bytes!(env!("TREES"));
    if io::stdout().write_all(trees).is_err() {
        process::exit(8);
    }
}
