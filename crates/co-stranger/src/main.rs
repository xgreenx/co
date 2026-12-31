//! `co-stranger`: the way from the program alone to a reviewed change, gone on this Mac.

use std::{
    env,
    fs,
    io::{
        self,
        Write as _,
    },
    path::Path,
    process::ExitCode,
};

use co_core::Home;
use co_stranger::{
    Interrupt,
    Proof,
};

const USAGE: &str = "\
Goes a stranger's way on a Mac: from the program alone and an empty folder to a reviewed change on the main branch.
Run at the top of the repository, by a user who has no company yet.

  co-stranger <program>    exits 0 when the change is on the main branch, else 1 at the first step that failed

It prints how long each step took, in the summary of a GitHub job too. Interrupted, it ends what it started, removes what
it made and exits 1.
";
/// The rules of the sandbox, in the repository.
const PROFILE: &str = "scripts/stranger/sandbox.sb";

fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let [program] = words.as_slice() else {
        // Standard error may be closed; the exit code still tells the end.
        io::stderr().write_all(USAGE.as_bytes()).ok();
        return ExitCode::from(2);
    };
    match goes(program.as_ref()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            writeln!(io::stderr(), "co-stranger: {why}").ok();
            ExitCode::FAILURE
        }
    }
}

fn goes(program: &Path) -> io::Result<bool> {
    let proof = Proof {
        profile: fs::canonicalize(PROFILE)?,
        user: fs::canonicalize(Home::of_user()?.path())?,
        path: "/usr/bin:/bin:/usr/sbin:/sbin".into(),
        refused: 10,
        summary: env::var_os("GITHUB_STEP_SUMMARY").map(Into::into),
        interrupt: Interrupt::by_signal()?,
    };
    proof.goes(program, &mut io::stdout())
}
