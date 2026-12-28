//! Files that the lints can't read, let pass by a team lead.

use co_core::{
    ChangeName,
    LintsPassed,
    NamesChange,
    Refusal,
    Sha,
    UnreadFiles,
};

use co_store::{
    store::ReadStore,
    task::Tasks as _,
};

use crate::company::{
    Company,
    CompanyError,
};

/// Files that a team lead lets pass on a request or a change.
#[derive(Clone, Debug)]
pub struct LintsPass {
    /// Which.
    pub change: ChangeName,
    /// The commit that they pass at alone; none where they pass at each.
    pub sha: Option<Sha>,
    /// The files.
    pub files: Vec<String>,
    /// Why they can't wait for the mend.
    pub because: String,
}

impl LintsPass {
    /// Its files with the lints that can't read them, from all that the tool keeps from a lint there, `unread`. Refused where
    /// one of them is read, waits, or has a fault of its own.
    fn of(&self, unread: &UnreadFiles) -> Result<UnreadFiles, Refusal> {
        let mut passed = UnreadFiles::default();
        for file in &self.files {
            let Some(lints) = unread.0.get(file) else {
                let known: Vec<&str> = unread.0.keys().map(String::as_str).collect();
                let known = match known.is_empty() {
                    true => "it keeps none there".to_owned(),
                    false => format!("it keeps {}", known.join(", ")),
                };
                return Err(Refusal::new(format!(
                    "no fault of the tool keeps {file} of {} from a lint: {known}.",
                    self.change
                )));
            };
            passed.0.insert(file.clone(), lints.clone());
        }
        Ok(passed)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The files of `change` that its merge at `head` waits for no lint at, with these lints.
    pub fn lints_passed(
        &self,
        change: &impl NamesChange,
        head: &Sha,
    ) -> Result<UnreadFiles, CompanyError> {
        Ok(self.store.as_ref().tasks()?.lints_passed(change, head))
    }
}

impl Company<'_> {
    /// Lets `pass` through for the team lead of its open task, where `unread` is what the tool keeps from a lint at its head;
    /// gives what was let pass.
    pub fn pass_lints(
        &mut self,
        pass: &LintsPass,
        unread: &UnreadFiles,
    ) -> Result<UnreadFiles, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = self.taggable(write, &pass.change)?;
            let files = pass.of(unread)?;
            let words: Vec<&str> = pass.because.split_whitespace().collect();
            if words.is_empty() {
                return Err(Refusal::new(
                    "say with `--because` why the files can't wait for the mend.",
                )
                .into());
            }
            let passed = LintsPassed {
                url: pass.change.clone().into(),
                sha: pass.sha.clone(),
                files: files.clone(),
                because: words.join(" "),
            };
            self.append(write, &task.id, passed.into(), None)?;
            Ok(files)
        })
    }
}
