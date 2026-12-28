//! A push by its words, and by what git says that it would send.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Sha,
    System,
};

use super::{
    call::{
        GitCall,
        Kind,
    },
    shim::{
        GitShim,
        GitShimError,
    },
};

/// The options of `git push` that take the next word as their value.
const VALUED: [&str; 4] = ["-o", "--push-option", "--receive-pack", "--exec"];

/// The options of `git push` that send branches no word names.
const EVERY_BRANCH: [&str; 3] = ["--all", "--branches", "--mirror"];

/// The push option, taken out before git sees it, that sends a commit without its checks: `-o unchecked=<why>`.
const UNCHECKED: &str = "unchecked=";

/// How long git and the hook that searches the commits have to say what a push would send.
const TIMEOUT: Duration = Duration::from_secs(300);

/// What the words of `git push` say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushWords {
    /// Its options with their values, but `--repo` and the one that is not for git.
    pub options: Vec<OsString>,
    /// The remote it names.
    pub remote: Option<OsString>,
    /// Its refspecs, as typed.
    pub refspecs: Vec<OsString>,
    /// Why it goes without its checks.
    pub unchecked: Option<String>,
}

impl PushWords {
    /// Those of `call`; none where it is no push.
    pub fn of(call: &GitCall) -> Option<PushWords> {
        if call.kind() != Some(Kind::Push) {
            return None;
        }
        let mut push = PushWords::default();
        let mut words = call.rest().iter().cloned();
        let (mut named, mut all_named, mut repo) = (Vec::new(), false, None);
        while let Some(word) = words.next() {
            let text = word.to_string_lossy().into_owned();
            if all_named || !text.starts_with('-') {
                named.push(word);
            } else if text == "--" {
                all_named = true;
            } else if text == "--repo" {
                repo = words.next();
            } else if let Some(given) = text.strip_prefix("--repo=") {
                repo = Some(given.into());
            } else {
                for option in PushWords::apart(word) {
                    let valued = VALUED.iter().any(|valued| option == *valued);
                    let value = valued.then(|| words.next()).flatten();
                    push.option(option, value);
                }
            }
        }
        let mut named = named.into_iter();
        push.remote = named.next().or(repo);
        push.refspecs = named.collect();
        Some(push)
    }

    /// The options that `word` holds: git takes `-fu` for `-f -u`, and what stands behind an `o` for that one's value.
    fn apart(word: OsString) -> Vec<OsString> {
        let text = word.to_string_lossy();
        let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-'))
        else {
            return vec![word];
        };
        let plain = letters.find('o').unwrap_or(letters.len());
        let (plain, valued) = letters.split_at(plain);
        let mut options: Vec<OsString> = plain
            .chars()
            .map(|letter| format!("-{letter}").into())
            .collect();
        if !valued.is_empty() {
            options.push(format!("-{valued}").into());
        }
        options
    }

    /// Takes in the option `word`, with the next word where that is its `value`.
    fn option(&mut self, word: OsString, value: Option<OsString>) {
        let text = word.to_string_lossy();
        let given = match &value {
            Some(value) if ["-o", "--push-option"].contains(&&*text) => {
                Some(value.to_string_lossy().into_owned())
            }
            Some(_) => None,
            None => ["--push-option=", "-o"]
                .iter()
                .find_map(|option| text.strip_prefix(option))
                .map(str::to_owned),
        };
        match given
            .as_deref()
            .and_then(|given| given.strip_prefix(UNCHECKED))
        {
            Some(why) => self.unchecked = Some(why.trim().to_owned()),
            None => {
                self.options.push(word);
                self.options.extend(value);
            }
        }
    }

    /// Whether one of `options` stands among its own.
    fn has(&self, options: &[&str]) -> bool {
        let mut own = self.options.iter();
        own.any(|word| options.iter().any(|option| word == *option))
    }

    /// Whether it sends branches that no word names.
    pub fn is_of_every_branch(&self) -> bool {
        self.has(&EVERY_BRANCH)
    }

    /// Whether it deletes what it names.
    pub fn deletes(&self) -> bool {
        self.has(&["-d", "--delete"])
    }

    /// Whether `word` lets a push move a ref to a commit that does not hold the one there.
    fn forces(word: &OsString) -> bool {
        let text = word.to_string_lossy();
        ["-f", "--force", "--no-force-with-lease", "--no-force"].contains(&&*text)
            || text.starts_with("--force-with-lease")
    }

    /// Whether git sends nothing for it.
    pub fn is_dry(&self) -> bool {
        self.has(&["-n", "--dry-run"])
    }

    /// Whether the branch follows the remote's one from then on.
    pub fn sets_upstream(&self) -> bool {
        self.has(&["-u", "--set-upstream"])
    }

    /// The push that sends `refs` alone to `remote`, each with the name of what it sends and, where it is forced, the
    /// commit that the ref there must still hold. It has the other options of this one, and those that `call` gives git
    /// itself but for its folder.
    pub fn of_refs(&self, call: &GitCall, remote: &str, refs: &[Pinned<'_>]) -> GitCall {
        let options = self.options.iter().filter(|word| !PushWords::forces(word));
        let leases = refs.iter().filter_map(|pinned| {
            let there = pinned.replaces.as_ref()?;
            Some(format!("--force-with-lease={}:{there}", pinned.sent.to).into())
        });
        let refspecs = refs
            .iter()
            .map(|pinned| pinned.sent.refspec(&pinned.from).into());
        let named = [OsString::from("--"), remote.into()];
        let words = options.cloned().chain(leases).chain(named).chain(refspecs);
        call.elsewhere("push", words.collect())
    }

    /// The words that ask git what it would send, which `--no-quiet` has it print whatever the push says.
    fn asked(&self) -> impl Iterator<Item = OsString> {
        let asks = ["--dry-run", "--porcelain", "--no-quiet", "--"];
        let options = self.options.iter().cloned();
        let named = self.remote.iter().chain(&self.refspecs).cloned();
        options.chain(asks.map(OsString::from)).chain(named)
    }

    /// The same push without what is not for git.
    pub fn for_git(&self, call: GitCall) -> GitCall {
        if self.unchecked.is_none() {
            return call;
        }
        let remote = self.remote.iter().cloned();
        let named = [OsString::from("--")].into_iter().chain(remote);
        let words = self.options.iter().cloned().chain(named);
        call.with_rest(words.chain(self.refspecs.iter().cloned()).collect())
    }
}

/// A ref that a push would set, as `git push --porcelain` tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Whether it moves the ref to a commit that does not hold the one there.
    pub forced: bool,
    /// What it sends: a ref, or a commit's id. Empty where it deletes.
    pub from: String,
    /// The ref there, whole.
    pub to: String,
    /// The commit that a branch gets; none for a tag, for another ref and where it deletes.
    pub commit: Option<Sha>,
}

/// A ref that a push sets, with what it sends told by its commit, whatever its branch holds by then.
#[derive(Clone, Debug)]
pub struct Pinned<'a> {
    /// The ref, as git told it.
    pub sent: &'a Sent,
    /// What goes there: a branch's commit, or a tag's name.
    pub from: String,
    /// What a forced push replaces there; it goes only while the ref holds that.
    pub replaces: Option<Sha>,
}

impl Sent {
    /// The one that `line` tells of; none of a line that tells of nothing to send.
    fn of(line: &str) -> Option<Sent> {
        let (flag, rest) = line.split_once('\t')?;
        let (refs, _) = rest.split_once('\t')?;
        let (from, to) = refs.rsplit_once(':')?;
        matches!(flag, " " | "+" | "*" | "-").then(|| Sent {
            forced: flag == "+",
            from: from.to_owned(),
            to: to.to_owned(),
            commit: None,
        })
    }

    /// The branch that it sets there; none for a tag, for another ref and where it deletes.
    pub fn branch(&self) -> Option<&str> {
        self.to
            .strip_prefix("refs/heads/")
            .filter(|_| !self.from.is_empty())
    }

    /// The refspec that sends `from` there.
    pub fn refspec(&self, from: &str) -> String {
        format!("{from}:{}", self.to)
    }
}

/// What git says that a push would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Would {
    /// It sends these to the remote of this address.
    Send(String, Vec<Sent>),
    /// It ends with this: the remote takes it as it is not, or the search of its commits refuses it.
    Fail(Done),
}

impl GitShim<'_> {
    /// What the push `call`, whose words are `push`, would do, asked of git, the remote and the clone's hook. Nothing is
    /// sent.
    pub fn would(
        &self,
        call: &GitCall,
        push: &PushWords,
        cwd: &Path,
    ) -> Result<Would, GitShimError> {
        let mut words = vec!["push"];
        let rest: Vec<String> = push
            .asked()
            .map(|word| {
                let text = word.to_str().map(str::to_owned);
                text.ok_or_else(|| {
                    GitShimError::NoText(word.to_string_lossy().into_owned())
                })
            })
            .collect::<Result<_, _>>()?;
        words.extend(rest.iter().map(String::as_str));
        let asks: Command<'_> = self.within(TIMEOUT, call, &words)?.cwd(cwd);
        let done = System::default().run(&asks)?;
        if !done.succeeded() {
            return Ok(Would::Fail(done));
        }
        let said = String::from_utf8_lossy(&done.stdout);
        let to = said.lines().find_map(|line| line.strip_prefix("To "));
        let mut sent: Vec<Sent> = said.lines().filter_map(Sent::of).collect();
        self.finds_commits(call, &mut sent)?;
        Ok(Would::Send(to.unwrap_or_default().to_owned(), sent))
    }

    /// Fills in the commit of each branch of `sent`, all by one question where `call` runs.
    fn finds_commits(
        &self,
        call: &GitCall,
        sent: &mut [Sent],
    ) -> Result<(), GitShimError> {
        let is_branch = |sent: &&mut Sent| sent.branch().is_some();
        let branches: Vec<&mut Sent> = sent.iter_mut().filter(is_branch).collect();
        if branches.is_empty() {
            return Ok(());
        }
        let names: Vec<String> = branches
            .iter()
            .map(|sent| format!("{}^{{commit}}", sent.from))
            .collect();
        let mut question = vec!["rev-parse"];
        question.extend(names.iter().map(String::as_str));
        let done = self.ask(call, &question)?;
        let said = String::from_utf8_lossy(&done.stdout);
        // git answers a line for each name in turn, and ends at the first that is no commit.
        let mut lines = said.lines();
        for sent in branches {
            let commit = lines.next().and_then(|line| line.parse().ok());
            let commit =
                commit.ok_or_else(|| GitShimError::NoCommit(sent.from.clone()))?;
            sent.commit = Some(commit);
        }
        Ok(())
    }

    /// What each ref of `names` holds now where a push to `remote` goes, a commit or a tag, all by one question.
    pub fn there<'n>(
        &self,
        call: &GitCall,
        remote: &str,
        names: &[&'n str],
    ) -> Result<BTreeMap<&'n str, Sha>, GitShimError> {
        if names.is_empty() {
            return Ok(BTreeMap::new());
        }
        let told = self.ask(call, &["remote", "get-url", "--push", "--", remote])?;
        let address = match told.succeeded() {
            true => String::from_utf8_lossy(&told.stdout).trim().to_owned(),
            // git takes the text as the address itself.
            false => remote.to_owned(),
        };
        let mut question = vec!["ls-remote", "--", &address];
        question.extend(names);
        let asks = self.within(TIMEOUT, call, &question)?;
        let done = System::default().run(&asks)?;
        let said = String::from_utf8_lossy(&done.stdout);
        let lines = said.lines().filter_map(|line| line.split_once('\t'));
        let held: BTreeMap<&str, &str> = lines.map(|(id, name)| (name, id)).collect();
        let holds = names.iter().map(|&name| {
            let id = held.get(name).and_then(|id| id.parse().ok());
            let id = id.ok_or_else(|| GitShimError::NoAnswer {
                remote: remote.to_owned(),
                name: name.to_owned(),
                said: done.said(),
            })?;
            Ok((name, id))
        });
        holds.collect()
    }

    /// The remote that git pushes to where the words of `call` name none.
    pub fn default_remote(&self, call: &GitCall) -> Result<String, GitShimError> {
        let line = |question: &[&str]| -> Result<Option<String>, GitShimError> {
            let done = self.ask(call, question)?;
            let said = String::from_utf8_lossy(&done.stdout).trim().to_owned();
            Ok(Some(said).filter(|said| done.succeeded() && !said.is_empty()))
        };
        let branch = line(&["symbolic-ref", "--short", "--quiet", "HEAD"])?;
        let of = |key: &str| {
            branch
                .as_ref()
                .map(|branch| format!("branch.{branch}.{key}"))
        };
        let keys = [
            of("pushRemote"),
            Some("remote.pushDefault".to_owned()),
            of("remote"),
        ];
        for key in keys.into_iter().flatten() {
            if let Some(remote) = line(&["config", "--get", &key])? {
                return Ok(remote);
            }
        }
        Ok("origin".to_owned())
    }

    /// Has each branch of the clone that `sent` sends follow the one it sets at `remote`; nothing where no branch is sent
    /// by its name.
    pub fn follow(
        &self,
        call: &GitCall,
        remote: &str,
        sent: &[Sent],
    ) -> Result<(), GitShimError> {
        for sent in sent.iter().filter(|sent| sent.branch().is_some()) {
            let whole = match sent.from.as_str() {
                "HEAD" => {
                    let stands = self.ask(call, &["symbolic-ref", "--quiet", "HEAD"])?;
                    String::from_utf8_lossy(&stands.stdout).trim().to_owned()
                }
                from => from.to_owned(),
            };
            let Some(branch) = whole.strip_prefix("refs/heads/") else {
                continue;
            };
            for (key, value) in [("remote", remote), ("merge", &sent.to)] {
                self.ask(call, &["config", &format!("branch.{branch}.{key}"), value])?;
            }
        }
        Ok(())
    }
}
