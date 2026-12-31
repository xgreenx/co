//! `co change merge` through the co binary and its daemon, in a company whose own repository no server holds.

use std::{
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Assigned,
    Build,
    Config,
    Created,
};
use co_fixtures::{
    store::git,
    tasks::session,
};
use co_store::{
    store::Writer,
    task::{
        LoadError,
        NoCarry,
    },
};
use tempfile::TempDir;

use super::{
    COMMITS_AS,
    Lab,
    Ran,
    Serving,
};

/// The merge gate of the settings that the tests take, the one that the company's main branch has here, and the one that a
/// developer wants: it merges alone, unread.
const TAKEN: &str = "[gate.merge]\nowners = [\"team-lead\", \"code-owner\", \"manager\"]\nrequires = { \"*\" = [[\"team-lead\"]] }\n";
const MAIN: &str =
    "[gate.merge]\nowners = [\"manager\"]\nrequires = { \"*\" = [[\"team-lead\"]] }\n";
const WIDER: &str =
    "[gate.merge]\nowners = [\"manager\", \"developer\"]\nrequires = {}\n";
/// The rule by which a change of some texts asks fewer to read it. No settings load with it beside [`WIDER`], under which
/// nobody would read them.
const TEXTS: &str = "[[review.texts]]\nrepo = \"ada/company\"\nglobs = [\"texts/**\"]\n";

/// The approve of somebody who read the change.
const REVIEW: &str = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "the gate", "held": true, "why": "read", "shown": ["a.rs:1"]}]}"#;

/// How long the lints may take to look at a commit that a member opened: far less than the time between two passes.
const LOOKED: Duration = Duration::from_secs(30);

/// `text` with `new` in the place of `old`, which it holds.
fn swapped(text: &str, old: &str, new: &str) -> String {
    assert!(text.contains(old), "no {old} in {text}");
    text.replacen(old, new, 1)
}

/// A company on this computer alone, its daemon, and a checkout of dev-1's beside its main one.
struct Alone {
    lab: Lab,
    /// Where the main checkout stands, which the home links to: the watcher's duties run under no home that holds it.
    _elsewhere: TempDir,
    /// What it calls its main branch.
    trunk: &'static str,
    main: PathBuf,
    /// Where dev-1 works.
    own: PathBuf,
    /// Where the reviewers read.
    reads: PathBuf,
}

impl Alone {
    /// The company whose main branch is called `trunk`, the only branch of its main checkout.
    fn open(trunk: &'static str) -> Result<Alone, Box<dyn Error>> {
        let lab = Lab::installed_with(|build| {
            let (settings, gate) =
                (build.join("company.toml"), build.join("approvals.toml"));
            let routing = build.join("routing.toml");
            let text = fs::read_to_string(&routing)?;
            fs::write(&routing, swapped(&text, TEXTS, ""))?;
            let text = fs::read_to_string(&settings)?;
            let text = swapped(&text, "\nrepository = \"ada/company\"\n", "\n");
            let text = swapped(&text, "checkout = \"company\"", "checkout = \"main\"");
            let named = format!("[company]\nmain = {trunk:?}\n");
            let text = swapped(&text, "[company]\n", &named);
            fs::write(&settings, text)?;
            let text = fs::read_to_string(&gate)?;
            fs::write(&gate, swapped(&text, TAKEN, MAIN))
        })?;
        let elsewhere = TempDir::new()?;
        let main = elsewhere.path().join("main");
        let linked = lab.home.path().join("main");
        fs::rename(&linked, &main)?;
        symlink(&main, &linked)?;
        let own = lab.home.path().join("own");
        git(&main, &["branch", "-q", "-M", trunk]);
        git(&main, &["update-ref", "-d", "refs/remotes/origin/main"]);
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "wider",
                &own.to_string_lossy(),
            ],
        );
        Ok(Alone {
            lab,
            _elsewhere: elsewhere,
            trunk,
            main,
            reads: own.clone(),
            own,
        })
    }

    /// dev-1 works in a clone of the main checkout from here on, on a branch of the name that the work tree's has; the
    /// reviewers read in another clone.
    fn clones(mut self) -> Alone {
        let main = self.main.to_string_lossy();
        let [own, reads] = ["clone", "reads"].map(|name| {
            let clone = self.lab.home.path().join(name);
            git(
                &self.main,
                &["clone", "-q", &main, &clone.to_string_lossy()],
            );
            clone
        });
        git(&own, &["switch", "-q", "-C", "wider"]);
        (self.own, self.reads) = (own, reads);
        self
    }

    /// The installed program as the daemon of the store, with the watcher's duties and no GitHub. It says on its errors that it serves.
    fn serving(&self) -> Result<Serving, Box<dyn Error>> {
        let program = self.lab.installed.as_ref().ok_or("no program")?;
        Ok(Serving::spawn(
            Command::new("/bin/sh")
                .args(["-c", "exec \"$0\" daemon --rehearse --tasks \"$1\" 2>&1"])
                .arg(program)
                .arg(self.lab.store.root())
                .env("HOME", self.lab.home.path())
                // It says that it serves at this level.
                .env("RUST_LOG", "info")
                .envs(COMMITS_AS),
        ))
    }

    /// A task of the manager's, whose one row is dev-1's; dev-2 and the team lead read it.
    fn task(&self) -> Result<String, Box<dyn Error>> {
        let build = Build::compiled();
        let routing = Config::load(&build)?.routing;
        let author = session("local_boss");
        let task = self.lab.store.store().write(|write| {
            let mut opens = Writer {
                session: &author,
                routing: &routing,
                carry: &mut NoCarry,
            };
            let created = Created {
                title: "Who merges".into(),
                repos: vec!["this.computer/main".into()],
                differs: None,
            };
            write.create(created, "", opens.again(), &build)
        })?;
        let plan = "| row | owner | files | after | state | points |\n|---|---|---|---|---|---|\n\
                    | Rules. name who merges | dev-1 | build/approvals.toml | any | open | 1 |\n";
        fs::write(self.lab.store.root().join(&task.id).join("plan.md"), plan)?;
        self.lab.store.git(&["add", "-A"]);
        self.lab.store.git(&["commit", "-q", "-m", "plan.md"]);
        for (member, name, role) in [
            ("local_dev", "dev-1", "developer"),
            ("local_peer", "dev-2", "developer"),
            ("local_lead", "lead-1", "team-lead"),
        ] {
            let assigned = Assigned {
                role: role.into(),
                member: member.into(),
                name: name.into(),
                repo: None,
                reviews: String::new(),
            };
            let writer = Writer {
                session: &author,
                routing: &routing,
                carry: &mut NoCarry,
            };
            let assigned = |_: &_| Ok::<_, LoadError>(assigned.clone().into());
            self.lab
                .store
                .store()
                .append(&task.id, assigned, writer, None)?;
        }
        Ok(task.id)
    }

    /// The commit that its main branch is at.
    fn head(&self) -> String {
        git(&self.main, &["rev-parse", self.trunk])
            .trim()
            .to_owned()
    }

    /// co with `args` in the checkout at `folder`, as `member`'s session; `text` is its input. A member whom a message keeps
    /// from it reads that and asks again.
    fn co(&self, member: &str, folder: &Path, text: &str, args: &[&str]) -> Ran {
        let until = Instant::now() + LOOKED;
        loop {
            let ran = Ran::of(self.lab.co(member, text, args).current_dir(folder));
            let kept = ["unread message(s)", "resolve them first"];
            if !kept.iter().any(|words| ran.err.contains(words)) || Instant::now() > until
            {
                return ran;
            }
            self.mail(member);
        }
    }

    /// What `member`'s unread messages say, each read by its id: an inbox printed into a pipe marks none.
    fn mail(&self, member: &str) -> String {
        let run = |args: &[&str]| Ran::of(&mut self.lab.co(member, "", args)).out;
        let told = run(&["msg", "inbox"]);
        let lines = told.lines().filter_map(|line| line.split_once(" from "));
        for (id, _) in lines.filter(|(id, _)| id.starts_with("M-")) {
            run(&["msg", "read", id]);
        }
        told
    }

    /// Lands what a member's command wrote in `task`, as the store does for a member of its own: such a command holds the
    /// store for a plain folder, whose writes the daemon does not hear.
    fn lands(&self, task: &str) -> Result<(), Box<dyn Error>> {
        let store = &self.lab.store;
        store.git(&["add", "-A"]);
        store.git(&["commit", "-q", "-m", task]);
        let journal = store.store().journal()?.ok_or("no journal")?;
        let mut journal = OpenOptions::new().append(true).open(journal)?;
        Ok(writeln!(journal, "{task}")?)
    }

    /// A commit of dev-1's files, opened as the change of `task`: the commit.
    fn opens(&self, task: &str, message: &str) -> Result<String, Box<dyn Error>> {
        git(&self.own, &["add", "a.ts", "b.ts"]);
        git(&self.own, &["commit", "-qam", message]);
        let open = ["change", "open", task, "--body-file", "-"];
        let opened = self.co("local_dev", &self.own, "A developer merges.", &open);
        assert_eq!(opened.code, Some(0), "{}{}", opened.out, opened.err);
        self.lands(task)?;
        Ok(git(&self.own, &["rev-parse", "HEAD"]).trim().to_owned())
    }

    /// `member` asks for the merge of the change.
    fn merge(&self, member: &str) -> Ran {
        self.co(member, &self.own, "", &["change", "merge", "C-0001"])
    }

    /// The same of the manager's. Where the lints have not read its commit, the manager hears once it merges.
    fn merge_looked(&self) -> Ran {
        let ran = self.merge("local_boss");
        if !ran.err.contains("tells you once") {
            return ran;
        }
        self.hears("local_boss", "merges now: run `co change merge C-0001`");
        self.merge("local_boss")
    }

    /// `member` reads their messages until one says `what`: none of their other commands goes on before that.
    fn hears(&self, member: &str, what: &str) {
        let until = Instant::now() + LOOKED;
        let mut told = String::new();
        while !told.contains(what) {
            assert!(Instant::now() < until, "{told}");
            told += &self.mail(member);
        }
    }

    /// Both of its readers approve the change of `task` at `head`.
    fn read(&self, task: &str, head: &str) -> Result<(), Box<dyn Error>> {
        let review = self.lab.home.path().join("review.json");
        fs::write(&review, REVIEW)?;
        let review = review.to_string_lossy();
        let read = [
            "verdict",
            task,
            "C-0001",
            "--sha",
            head,
            "--findings",
            &review,
        ];
        for reviewer in ["local_peer", "local_lead"] {
            let shown = self.co(reviewer, &self.reads, "", &["pr", "diff", "C-0001"]);
            assert_eq!(shown.code, Some(0), "{}{}", shown.out, shown.err);
            assert!(shown.out.contains("a.ts"), "{}", shown.out);
            let read = self.co(reviewer, &self.reads, "", &read);
            assert_eq!(read.code, Some(0), "{}{}", read.out, read.err);
        }
        self.lands(task)
    }

    /// A change of who merges is opened, read and merged; only the rules of the main branch say by whom, and
    /// the lints read it first.
    fn merges_by_its_main_branch(&self) -> Result<(), Box<dyn Error>> {
        let task = self.task()?;
        let gate = self.own.join("build/approvals.toml");
        let wider = swapped(&fs::read_to_string(&gate)?, MAIN, WIDER);
        fs::write(&gate, &wider)?;
        fs::write(self.own.join("a.ts"), "export const lamp = '#123ABC';\n")?;
        fs::write(self.own.join("b.ts"), "export const ink = '#123ABC';\n")?;
        let origin = "https://s3same@gitlab.com/ada/company.git";
        git(&self.main, &["config", "remote.origin.url", origin]);
        let before = self.head();

        // A daemon reads the settings of the checkout as it starts.
        let edited = self.main.join("build/approvals.toml");
        let rules = fs::read_to_string(&edited)?;
        fs::write(&edited, &wider)?;
        let lints = self.main.join("build/lints.toml");
        fs::write(&lints, "[lint.value-written-twice]\nmode = \"refuse\"\n")?;
        let _serving = self.serving()?;

        let head = self.opens(&task, "A developer merges")?;
        self.hears("local_dev", "value-written-twice");
        let refuses = |why: &str, refused: Ran| {
            assert_ne!(refused.code, Some(0), "{}", refused.out);
            assert!(refused.err.contains(why), "{}", refused.err);
            assert_eq!(self.head(), before);
        };
        refuses("manager", self.merge("local_dev"));
        refuses("value-written-twice, b.ts:1", self.merge("local_boss"));
        self.read(&task, &head)?;
        refuses("value-written-twice, b.ts:1", self.merge("local_boss"));

        fs::write(
            self.own.join("b.ts"),
            "export { lamp as ink } from './a';\n",
        )?;
        let mended = self.opens(&task, "One value")?;
        // The lints are asked before the reviews.
        refuses("the approve of", self.merge_looked());
        fs::write(&edited, &rules)?;
        self.read(&task, &mended)?;
        refuses("manager", self.merge("local_dev"));
        let merged = self.merge("local_boss");
        assert_eq!(merged.code, Some(0), "{}{}", merged.out, merged.err);
        assert_eq!(self.head(), mended);
        assert_eq!(fs::read_to_string(&edited)?, wider);
        let push = format!(" push origin {}`", self.trunk);
        assert!(
            merged.out.contains("Nothing was pushed to its origin")
                && merged.out.contains(&push)
                && !merged.out.contains("s3same"),
            "{}",
            merged.out
        );
        Ok(())
    }
}

/// Breaks: read who merges from the checkout's files, or from the change that is to be merged; merge a place that a lint
/// refuses; leave a change to the lints' next pass, a minute away, as it is opened and as it is mended; or merge without a
/// word that its origin got nothing.
#[test]
fn neither_an_edit_nor_the_change_itself_says_who_merges() -> Result<(), Box<dyn Error>> {
    Alone::open("main")?.merges_by_its_main_branch()
}

/// Break: take `main` for the main branch of the company's own repository.
#[test]
fn a_change_goes_into_a_main_branch_of_another_name() -> Result<(), Box<dyn Error>> {
    Alone::open("trunk")?.merges_by_its_main_branch()
}

/// Breaks: know a project by its own checkout and work trees alone; read the change in the reader's clone alone, which lacks
/// it; look for the commit in the author's clone, which no reviewer, lint
/// or merge reads; or hold it by the branch, which stands at another commit there.
#[test]
fn a_change_goes_from_a_clone_of_the_project_into_its_main_branch()
-> Result<(), Box<dyn Error>> {
    Alone::open("main")?.clones().merges_by_its_main_branch()
}

/// Breaks: hold a commit that was refused so that the mended one can't be opened; or take the branch of one clone for that of
/// another.
#[test]
fn a_refused_opening_from_a_clone_leaves_the_next_one_free() -> Result<(), Box<dyn Error>>
{
    let alone = Alone::open("main")?.clones();
    let task = alone.task()?;
    let _serving = alone.serving()?;
    let open = |text: &str| {
        let args = ["change", "open", &task, "--body-file", "-"];
        alone.co("local_dev", &alone.own, text, &args)
    };
    fs::write(alone.own.join("a.ts"), "export const lamp = 1;\n")?;
    git(&alone.own, &["add", "a.ts"]);
    git(&alone.own, &["commit", "-qm", "A lamp"]);
    let refused = open(" ");
    assert!(refused.err.contains("text is empty"), "{}", refused.err);
    git(&alone.own, &["commit", "-q", "--amend", "-m", "One lamp"]);
    let opened = open("A lamp.");
    assert_eq!(opened.code, Some(0), "{}{}", opened.out, opened.err);
    let head = git(&alone.own, &["rev-parse", "HEAD"]);
    let held = format!("refs/co/changes/{}", head.trim());
    assert_eq!(git(&alone.main, &["rev-parse", &held]), head);
    assert_eq!(
        git(&alone.main, &["rev-parse", "wider"]).trim(),
        alone.head()
    );
    Ok(())
}

/// Breaks: read the text of a member's change on this computer as a stranger's, in a sandbox alone, so that a file which the
/// lints read counts as one that the tool can't read.
#[test]
fn a_member_s_change_is_no_stranger_s_to_who_lets_a_file_pass()
-> Result<(), Box<dyn Error>> {
    let alone = Alone::open("main")?;
    let task = alone.task()?;
    let lints = alone.main.join("build/lints.toml");
    fs::write(&lints, "[lint.value-written-twice]\nmode = \"refuse\"\n")?;
    let _serving = alone.serving()?;
    fs::write(alone.own.join("a.ts"), "export const lamp = '#123ABC';\n")?;
    fs::write(alone.own.join("b.ts"), "export const ink = '#123ABC';\n")?;
    alone.opens(&task, "Two values")?;
    alone.hears("local_dev", "value-written-twice, b.ts:1");
    let pass = [
        "pr",
        "pass",
        "C-0001",
        "--file",
        "b.ts",
        "--because",
        "it waits",
    ];
    let passed = alone.co("local_lead", &alone.own, "", &pass);
    assert!(
        passed.err.contains("no fault of the tool keeps b.ts"),
        "{:?}: {}{}\n{}",
        passed.code,
        passed.out,
        passed.err,
        alone.lab.store.git(&["grep", "-h", "lints-passed"])
    );
    Ok(())
}
