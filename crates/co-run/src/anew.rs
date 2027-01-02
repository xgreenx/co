//! What a build compiled again though the build before it at the same place, of the same folder, lock file, manifests,
//! settings, compiler and command, had compiled it: a fault, since cargo finds that.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{
        self,
        File,
    },
    io::Read as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Replace as _,
};

use crate::copies::CopyError;

/// The most of a run's output that is read here, from its beginning, in bytes: cargo compiles before anything it built runs.
const OUTPUT: u64 = 4 << 20;
/// The options of cargo whose value decides what is compiled, where that is a word of its own.
const VALUED: [&str; 14] = [
    "-p",
    "--package",
    "--exclude",
    "--test",
    "--bin",
    "--example",
    "--bench",
    "-F",
    "--features",
    "--profile",
    "--target",
    "--manifest-path",
    "--config",
    "-Z",
];

/// The builds that went to their end over one build output, each by all that decides which packages it compiles. They lie in
/// that output, and so go with it.
#[derive(Debug)]
pub(crate) struct Builds {
    file: PathBuf,
}

impl Builds {
    /// How many lines are kept, the newest: a kept folder sees a few commands, each at some lock files.
    const KEPT: usize = 100;
    /// What cargo says once it built all.
    const DONE: &str = "Finished `";
    /// What it says of each package that it compiles.
    const COMPILES: &str = "Compiling ";

    /// Those over the output `target`.
    pub(crate) fn over(target: &Path) -> Builds {
        Builds {
            file: target.join("co-builds"),
        }
    }

    /// The words of a command that decide what it compiles: of one of cargo's not the names of the tests that it runs, nor
    /// what it hands on to them.
    pub(crate) fn deciding(words: &[String]) -> Vec<&str> {
        let mut words = words.iter().map(String::as_str);
        let Some(program) = words.next() else {
            return Vec::new();
        };
        if Path::new(program).file_name() != Some(OsStr::new("cargo")) {
            return [program].into_iter().chain(words).collect();
        }
        let mut deciding = vec![program];
        let mut words = words.take_while(|word| *word != "--");
        for word in words.by_ref() {
            deciding.push(word);
            // One before it names the toolchain.
            if !word.starts_with('+') {
                break;
            }
        }
        let mut is_value = false;
        for word in words {
            if is_value || word.starts_with('-') {
                deciding.push(word);
            }
            is_value = !is_value && VALUED.contains(&word);
        }
        deciding
    }

    /// Whether a command of these `deciding` words names the folder that it builds into. No list tells what lies there: other
    /// commands build into it too, and it can be emptied.
    pub(crate) fn names_output(deciding: &[&str]) -> bool {
        let names = ["target-dir", "CARGO_TARGET_DIR"];
        deciding
            .iter()
            .any(|word| names.iter().any(|name| word.contains(name)))
    }

    /// The packages of others that the build `named` compiled, as its log at `log` has it, where one of that name was there
    /// before; and has it be there for the next.
    pub(crate) fn compiled_anew(
        &self,
        named: &str,
        log: &Path,
    ) -> Result<BTreeSet<String>, CopyError> {
        let mut said = Vec::new();
        File::open(log)
            .and_then(|log| log.take(OUTPUT).read_to_end(&mut said))
            .map_err(CopyError::io(log))?;
        let said = String::from_utf8_lossy(&said);
        let said = said.lines();
        let is_done = |line: &&str| Builds::says(line, Builds::DONE).is_some();
        let before = fs::read_to_string(&self.file)
            .if_there()
            .map_err(CopyError::io(&self.file))?
            .unwrap_or_default();
        if before.lines().any(|line| line == named) {
            // What follows is said by the programs that it built.
            let of_cargo = said.take_while(|line| !is_done(line));
            return Ok(of_cargo.filter_map(Builds::of_others).collect());
        }
        if said.into_iter().any(|line| is_done(&line)) {
            let lines: Vec<&str> = before.lines().chain([named]).collect();
            let kept = lines[lines.len().saturating_sub(Builds::KEPT)..].join("\n");
            self.file
                .replace_with(kept.as_bytes())
                .map_err(CopyError::io(&self.file))?;
        }
        Ok(BTreeSet::new())
    }

    /// The package that `line` says it compiles, as `<name> v<version>`, where it comes from a registry or another repository:
    /// cargo names the folder of each other one.
    fn of_others(line: &str) -> Option<String> {
        const LONGEST: usize = 64;
        let mut said = Builds::says(line, Builds::COMPILES)?.split(' ');
        let (name, version) = (said.next()?, said.next()?.strip_prefix('v')?);
        let is_of = |word: &str, others: &str| {
            let fits = |c: char| c.is_ascii_alphanumeric() || others.contains(c);
            (1..=LONGEST).contains(&word.len()) && word.chars().all(fits)
        };
        let is_ours = said.next().is_some_and(|from| from.starts_with("(/"));
        (!is_ours && is_of(name, "-_") && is_of(version, ".+-"))
            .then(|| format!("{name} v{version}"))
    }

    fn says<'l>(line: &'l str, word: &str) -> Option<&'l str> {
        line.trim_start().strip_prefix(word)
    }
}
