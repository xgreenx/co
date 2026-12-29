//! What a build compiled again though the build before it at the same place, of the same lock file, manifests, settings,
//! compiler and command, had compiled it: a fault, since cargo finds that.

use std::{
    collections::BTreeSet,
    fs,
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

    /// The packages of others that the build `named` compiled, as `said` has it, where one of that name was there before;
    /// and has it be there for the next.
    pub(crate) fn compiled_anew(
        &self,
        named: &str,
        said: &str,
    ) -> Result<BTreeSet<String>, CopyError> {
        let before = fs::read_to_string(&self.file)
            .if_there()
            .map_err(CopyError::io(&self.file))?
            .unwrap_or_default();
        if before.lines().any(|line| line == named) {
            return Ok(Builds::of_others(said).map(str::to_owned).collect());
        }
        if said
            .lines()
            .any(|line| Builds::says(line, Builds::DONE).is_some())
        {
            let lines: Vec<&str> = before.lines().chain([named]).collect();
            let kept = lines[lines.len().saturating_sub(Builds::KEPT)..].join("\n");
            self.file
                .replace_with(kept.as_bytes())
                .map_err(CopyError::io(&self.file))?;
        }
        Ok(BTreeSet::new())
    }

    /// The packages that it compiled and that come from a registry or another repository. Cargo names the folder of each
    /// other one.
    fn of_others(said: &str) -> impl Iterator<Item = &str> {
        let compiled = said
            .lines()
            .filter_map(|line| Builds::says(line, Builds::COMPILES));
        compiled.filter(|package| !package.contains("(/"))
    }

    fn says<'l>(line: &'l str, word: &str) -> Option<&'l str> {
        line.trim_start().strip_prefix(word)
    }
}
