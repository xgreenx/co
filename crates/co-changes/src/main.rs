//! `co-changes`: the notes in `changes/`, and the number of the version that tells them.

use std::{
    env,
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
};

use co_changes::{
    Checkout,
    Refused,
    Uncut,
    short,
};

const USAGE: &str = "\
The changes that no version has yet, in the checkout that you stand in.

  co-changes              prints the next version's part of CHANGELOG.md, or what is wrong with a note
  co-changes cut <x.y.z>  writes that part into CHANGELOG.md under its number and deletes the notes
  co-changes text <link>  prints the newest version's part for its release: one too long for GitHub ends with <link>
  co-changes check <rev>  exits 1 when CHANGELOG.md has a line under `Not released yet` that <rev> has not
  co-changes number due   prints the number that is due, or why none is on standard error
  co-changes number       opens the draft of the number that is due and prints its link

`number` needs `gh`, and git with a name to sign off with. After it:

  git fetch origin <its branch> && git switch <its branch>
  co pr link <task> <its link>        links it to the task that it is for, from its branch
  gh pr ready <its link>              has it tested and reviewed

Where the request is refused, call it again: the branch waits for it. Where the request conflicts with `main`, or after
the cut a `.do.md` came to `main` or a note there changed or went, close it, delete its branch and call this again.
";

fn main() -> ExitCode {
    let words: Vec<_> = env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let (said, code) = match answer(&words) {
        Ok(text) => {
            let printed = io::stdout().write_all(text.as_bytes());
            return printed.map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS);
        }
        Err(Ended::Usage) => (USAGE.to_owned(), ExitCode::from(2)),
        Err(Ended::Uncut(Uncut::NotDue(why))) => (format!("{why}\n"), ExitCode::SUCCESS),
        Err(Ended::Uncut(Uncut::Refused(why))) => (format!("{why}\n"), ExitCode::FAILURE),
    };
    // Standard error may be closed; the exit code still tells the end.
    io::stderr().write_all(said.as_bytes()).ok();
    code
}

/// Why a call has nothing for standard output.
enum Ended {
    Usage,
    Uncut(Uncut),
}

impl<E: Into<Uncut>> From<E> for Ended {
    fn from(why: E) -> Self {
        Self::Uncut(why.into())
    }
}

fn answer(words: &[&str]) -> Result<String, Ended> {
    if let ["-h" | "--help"] = words {
        return Ok(USAGE.to_owned());
    }
    let here = env::current_dir().map_err(|source| Refused::File {
        path: ".".into(),
        source,
    })?;
    let checkout = Checkout::around(&here)?;
    match words {
        [] => Ok(checkout.part()?),
        ["text", link] => Ok(checkout.told(link)?),
        ["check", rev] => Ok(checkout.check(rev).map(|()| String::new())?),
        ["cut", version] => Ok(checkout.cut(version).map(|()| String::new())?),
        ["number", "due"] => {
            let number = checkout.due()?;
            let commit = short(&number.commit);
            Ok(format!(
                "co {} is due, from main at {commit}\n",
                number.next
            ))
        }
        ["number"] => Ok(checkout.open_number()? + "\n"),
        _ => Err(Ended::Usage),
    }
}
