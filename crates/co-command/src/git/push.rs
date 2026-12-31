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
    Repo,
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
const VALUED: [&str; 5] = [
    "-o",
    "--push-option",
    "--receive-pack",
    "--exec",
    "--recurse-submodules",
];

/// The long options of `git push`: git takes any beginning that fits one alone for it.
const LONG: [&str; 27] = [
    "all",
    "atomic",
    "branches",
    "delete",
    "dry-run",
    "exec",
    "follow-tags",
    "force",
    "force-if-includes",
    "force-with-lease",
    "ipv4",
    "ipv6",
    "mirror",
    "porcelain",
    "progress",
    "prune",
    "push-option",
    "quiet",
    "receive-pack",
    "recurse-submodules",
    "repo",
    "set-upstream",
    "signed",
    "tags",
    "thin",
    "verbose",
    "verify",
];

/// The push option, taken out before git sees it, that sends a commit without its checks: `-o unchecked=<why>`.
const UNCHECKED: &str = "unchecked=";

/// How long git and the hook that searches the commits have to say what a push would send.
const TIMEOUT: Duration = Duration::from_secs(300);

/// An option as git reads it, with the next word where that is its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    word: OsString,
    value: Option<OsString>,
}

impl Given {
    fn words(&self) -> impl Iterator<Item = OsString> {
        [&self.word].into_iter().chain(&self.value).cloned()
    }

    /// What it hands the remote, where it is a push option.
    fn for_remote(&self) -> Option<String> {
        let text = self.word.to_string_lossy();
        match &self.value {
            Some(value) if ["-o", "--push-option"].contains(&&*text) => {
                Some(value.to_string_lossy().into_owned())
            }
            Some(_) => None,
            None => ["--push-option=", "-o"]
                .iter()
                .find_map(|option| text.strip_prefix(option))
                .map(str::to_owned),
        }
    }

    /// Whether it lets a push move a ref to a commit that does not hold the one there.
    fn forces(&self) -> bool {
        let text = self.word.to_string_lossy();
        ["-f", "--force", "--no-force-with-lease", "--no-force"].contains(&&*text)
            || text.starts_with("--force-with-lease")
    }
}

/// What the words of `git push` say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushWords {
    /// Its options but `--repo` and the one that is not for git.
    pub options: Vec<Given>,
    /// The remote it names.
    pub remote: Option<OsString>,
    /// Its refspecs, as typed.
    pub refspecs: Vec<OsString>,
    /// Why it goes without its checks.
    pub unchecked: Option<String>,
    /// Whether its last option lacks the value that git asks for: git refuses it as typed, and would take a word put behind
    /// it for the value.
    pub lacks_value: bool,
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
            if all_named || !word.to_string_lossy().starts_with('-') {
                named.push(word);
                continue;
            }
            let word = PushWords::whole(word);
            let text = word.to_string_lossy().into_owned();
            if text == "--" {
                all_named = true;
            } else if text == "--repo" {
                repo = words.next();
                push.lacks_value |= repo.is_none();
            } else if text == "--no-repo" {
                repo = None;
            } else if let Some(given) = text.strip_prefix("--repo=") {
                repo = Some(given.into());
            } else {
                for option in PushWords::apart(word) {
                    let valued = VALUED.iter().any(|valued| option == *valued);
                    let value = valued.then(|| words.next()).flatten();
                    push.lacks_value |= valued && value.is_none();
                    push.option(option, value);
                }
            }
        }
        let mut named = named.into_iter();
        push.remote = named.next().or(repo);
        push.refspecs = named.collect();
        Some(push)
    }

    /// `word` with the whole name of the long option that it begins.
    fn whole(word: OsString) -> OsString {
        let text = word.to_string_lossy();
        let Some(given) = text.strip_prefix("--") else {
            return word;
        };
        let (name, value) = given.split_at(given.find('=').unwrap_or(given.len()));
        let (no, name) = match name.strip_prefix("no-") {
            Some(name) => ("no-", name),
            None => ("", name),
        };
        if LONG.contains(&name) {
            return word;
        }
        let mut fits = LONG.iter().filter(|long| long.starts_with(name));
        match (fits.next(), fits.next()) {
            (Some(long), None) => format!("--{no}{long}{value}").into(),
            _ => word,
        }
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
        let given = Given { word, value };
        match given
            .for_remote()
            .as_deref()
            .and_then(|given| given.strip_prefix(UNCHECKED))
        {
            Some(why) => self.unchecked = Some(why.trim().to_owned()),
            None => {
                // git forgets those that stand before it.
                if given.word == "--no-push-option" {
                    self.unchecked = None;
                }
                self.options.push(given);
            }
        }
    }

    /// Whether the option of these names is on: of `--x` and `--no-x` the last one counts, as git reads them.
    fn has(&self, names: &[&str]) -> bool {
        let last = self.options.iter().rev().find_map(|given| {
            let text = given.word.to_string_lossy();
            let is_off = || {
                let name = text.strip_prefix("--no-")?;
                names
                    .iter()
                    .any(|own| own.strip_prefix("--") == Some(name))
                    .then_some(false)
            };
            match names.contains(&&*text) {
                true => Some(true),
                false => is_off(),
            }
        });
        last.unwrap_or_default()
    }

    /// Whether it sends branches that no word names.
    pub fn is_of_every_branch(&self) -> bool {
        self.has(&["--all", "--branches"]) || self.has(&["--mirror"])
    }

    /// Whether it deletes what it names.
    pub fn deletes(&self) -> bool {
        self.has(&["-d", "--delete"])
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
        let options = self.options.iter().filter(|given| !given.forces());
        let leases = refs.iter().filter_map(|pinned| {
            let there = pinned.replaces.as_ref()?;
            Some(format!("--force-with-lease={}:{there}", pinned.sent.to).into())
        });
        let refspecs = refs
            .iter()
            .map(|pinned| pinned.sent.refspec(&pinned.from).into());
        let named = [OsString::from("--"), remote.into()];
        let words = options
            .flat_map(Given::words)
            .chain(leases)
            .chain(named)
            .chain(refspecs);
        call.elsewhere("push", words.collect())
    }

    /// The words that ask git what it would send, which `--no-quiet` has it print whatever the push says. Push options stay out:
    /// the remote's end may be gone before a dry run writes them, and SIGPIPE then ends git without a word.
    fn asked(&self) -> impl Iterator<Item = OsString> {
        let asks = ["--dry-run", "--porcelain", "--no-quiet", "--"];
        let options = self
            .options
            .iter()
            .filter(|given| given.for_remote().is_none());
        let options = options.flat_map(Given::words);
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
        let words = self.options.iter().flat_map(Given::words).chain(named);
        call.with_rest(words.chain(self.refspecs.iter().cloned()).collect())
    }
}

/// A ref that a push would set, as `git push --porcelain` tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The commit there, by the beginning of its id, where the ref moves to one that does not hold it.
    pub over: Option<String>,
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
        let (refs, summary) = rest.split_once('\t')?;
        let (from, to) = refs.rsplit_once(':')?;
        matches!(flag, " " | "+" | "*" | "-").then(|| Sent {
            over: (flag == "+")
                .then(|| summary.split_once("...").map(|(over, _)| over.to_owned()))
                .flatten(),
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

/// What `git remote -v` printed.
struct Remotes(Done);

impl Remotes {
    /// Each address that a push to the remote `name` goes to; none where no such remote has one.
    fn push_addresses(&self, name: &str) -> Vec<String> {
        String::from_utf8_lossy(&self.0.stdout)
            .lines()
            .filter_map(|line| line.strip_suffix(" (push)")?.split_once('\t'))
            .filter(|(named, _)| *named == name)
            .map(|(_, address)| address.to_owned())
            .collect()
    }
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

    /// Each address that the push `call` goes to for `remote`, as git rewrites it.
    fn push_addresses(
        &self,
        call: &GitCall,
        remote: &str,
    ) -> Result<Vec<String>, GitShimError> {
        let asks = ["remote", "get-url", "--push", "--all", "--", remote];
        let told = self.ask(call, &asks)?;
        if told.succeeded() {
            let told = String::from_utf8_lossy(&told.stdout);
            return Ok(told.lines().map(str::to_owned).collect());
        }
        self.unsaved_addresses(call, remote)
    }

    /// Each address that the push `call` goes to for `remote`, which the clone's own settings do not name: a remote of the
    /// call or of the user's settings, or else an address. `git remote get-url` knows neither.
    fn unsaved_addresses(
        &self,
        call: &GitCall,
        remote: &str,
    ) -> Result<Vec<String>, GitShimError> {
        let known = Remotes(self.ask(call, &["remote", "-v"])?);
        let addresses = known.push_addresses(remote);
        if !addresses.is_empty() {
            return Ok(addresses);
        }
        // git tells the address that it makes of a text only for a remote, so the text is given to one that has no other.
        let mut free = "co-asks".to_owned();
        while !known.push_addresses(&free).is_empty() {
            free.push('-');
        }
        let asked = format!("remote.{free}.url={remote}");
        let told = Remotes(self.ask(call, &["-c", &asked, "remote", "-v"])?);
        let addresses = told.push_addresses(&free);
        Ok(match addresses.is_empty() {
            true => vec![remote.to_owned()],
            false => addresses,
        })
    }

    /// The addresses of `remote` for a push as the settings of `call` and of the clone hold them, before git rewrites them;
    /// `remote` itself where they give it none. An empty address takes back those before it.
    fn written_addresses(
        &self,
        call: &GitCall,
        remote: &str,
    ) -> Result<Vec<String>, GitShimError> {
        for key in ["pushurl", "url"] {
            let key = format!("remote.{remote}.{key}");
            let told = self.ask(call, &["config", "--get-all", &key])?;
            if !told.succeeded() {
                continue;
            }
            let mut addresses = Vec::new();
            for address in String::from_utf8_lossy(&told.stdout).lines() {
                match address {
                    "" => addresses.clear(),
                    address => addresses.push(address.to_owned()),
                }
            }
            if !addresses.is_empty() {
                return Ok(addresses);
            }
        }
        Ok(vec![remote.to_owned()])
    }

    /// The repositories of GitHub that the push `call` goes to where it names `remote`, or git's own choice for none, and
    /// whether each of its addresses is one. An address that git rewrites to none, such as a host of the user's ssh settings,
    /// is not, and then each repository that the settings name before the rewrite stands among them too: git may push to a part
    /// of the settings' addresses alone, so none of them tells which one it was.
    pub fn push_repos(
        &self,
        call: &GitCall,
        remote: Option<&str>,
    ) -> Result<(Vec<Repo>, bool), GitShimError> {
        let remote = match remote {
            Some(remote) => remote.to_owned(),
            None => self.default_remote(call)?,
        };
        let of = |address: &String| Repo::of_remote(address);
        let goes = self.push_addresses(call, &remote)?;
        let mut repos: Vec<Repo> = goes.iter().filter_map(of).collect();
        if repos.len() == goes.len() {
            return Ok((repos, true));
        }
        let written = self.written_addresses(call, &remote)?;
        for repo in written.iter().filter_map(of) {
            if !repos.contains(&repo) {
                repos.push(repo);
            }
        }
        Ok((repos, false))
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
        let addresses = self.push_addresses(call, remote)?;
        let address = addresses.first().map_or(remote, String::as_str);
        let mut question = vec!["ls-remote", "--", address];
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
        let remotes = self.ask(call, &["remote"])?;
        let remotes = String::from_utf8_lossy(&remotes.stdout);
        let mut remotes = remotes.lines();
        Ok(match (remotes.next(), remotes.next()) {
            (Some(only), None) => only.to_owned(),
            _ => "origin".to_owned(),
        })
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
