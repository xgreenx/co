//! `co change merge` through the co binary and its daemon, in a company whose own repository no server holds.

use std::{
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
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

/// The approve of somebody who read the change.
const REVIEW: &str = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "the gate", "held": true, "why": "read"}]}"#;

/// `text` with `new` in the place of `old`, which it holds.
fn swapped(text: &str, old: &str, new: &str) -> String {
    assert!(text.contains(old), "no {old} in {text}");
    text.replacen(old, new, 1)
}

/// A company on this computer alone, its daemon, and a checkout of dev-1's beside its main one.
struct Alone {
    lab: Lab,
    /// What it calls its main branch.
    trunk: &'static str,
    main: PathBuf,
    own: PathBuf,
}

impl Alone {
    /// The company whose main branch is called `trunk`, the only branch of its main checkout.
    fn open(trunk: &'static str) -> Result<Alone, Box<dyn Error>> {
        let lab = Lab::installed_with(|build| {
            let (settings, gate) =
                (build.join("company.toml"), build.join("approvals.toml"));
            let text = fs::read_to_string(&settings)?;
            let text = swapped(&text, "\nrepository = \"ada/company\"\n", "\n");
            let text = swapped(&text, "checkout = \"company\"", "checkout = \"main\"");
            let named = format!("[company]\nmain = {trunk:?}\n");
            let text = swapped(&text, "[company]\n", &named);
            fs::write(&settings, text)?;
            let text = fs::read_to_string(&gate)?;
            fs::write(&gate, swapped(&text, TAKEN, MAIN))
        })?;
        let main = lab.home.path().join("main");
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
            trunk,
            main,
            own,
        })
    }

    /// The installed program as the daemon of the store. It says on its errors that it serves.
    fn serving(&self) -> Result<Serving, Box<dyn Error>> {
        let program = self.lab.installed.as_ref().ok_or("no program")?;
        Ok(Serving::spawn(
            Command::new("/bin/sh")
                .args(["-c", "exec \"$0\" daemon --tasks \"$1\" 2>&1"])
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

    /// co with `args` in the checkout at `folder`, as `member`'s session; `text` is its input.
    fn co(&self, member: &str, folder: &Path, text: &str, args: &[&str]) -> Ran {
        Ran::of(self.lab.co(member, text, args).current_dir(folder))
    }

    /// A change of who merges is opened, read and merged; only the rules of the main branch say by whom.
    fn merges_by_its_main_branch(&self) -> Result<(), Box<dyn Error>> {
        let task = self.task()?;
        let gate = self.own.join("build/approvals.toml");
        let wider = swapped(&fs::read_to_string(&gate)?, MAIN, WIDER);
        fs::write(&gate, &wider)?;
        fs::write(self.own.join("a.ts"), "export const lamp = '#123ABC';\n")?;
        fs::write(self.own.join("b.ts"), "export const ink = '#123ABC';\n")?;
        git(&self.own, &["add", "a.ts", "b.ts"]);
        git(&self.own, &["commit", "-qam", "A developer merges"]);
        let head = git(&self.own, &["rev-parse", "HEAD"]).trim().to_owned();
        let before = self.head();

        // A daemon reads the settings of the checkout as it starts.
        let edited = self.main.join("build/approvals.toml");
        let rules = fs::read_to_string(&edited)?;
        fs::write(&edited, &wider)?;
        let _serving = self.serving()?;

        let opened = self.co(
            "local_dev",
            &self.own,
            "A developer merges.",
            &["change", "open", &task, "--body-file", "-"],
        );
        assert_eq!(opened.code, Some(0), "{}{}", opened.out, opened.err);
        let merge =
            |member: &str| self.co(member, &self.own, "", &["change", "merge", "C-0001"]);
        let refuses = |why: &str, member: &str| {
            let refused = merge(member);
            assert_ne!(refused.code, Some(0), "{}", refused.out);
            assert!(refused.err.contains(why), "{}", refused.err);
            assert_eq!(self.head(), before);
        };
        refuses("manager", "local_dev");
        refuses("the approve of", "local_boss");
        fs::write(&edited, &rules)?;

        let review = self.lab.home.path().join("review.json");
        fs::write(&review, REVIEW)?;
        let review = review.to_string_lossy();
        let read = [
            "verdict",
            &task,
            "C-0001",
            "--sha",
            &head,
            "--findings",
            &review,
        ];
        for reviewer in ["local_peer", "local_lead"] {
            let read = self.co(reviewer, &self.own, "", &read);
            assert_eq!(read.code, Some(0), "{}{}", read.out, read.err);
        }
        refuses("manager", "local_dev");
        let lints = self.main.join("build/lints.toml");
        let stood = fs::read_to_string(&lints)?;
        fs::write(&lints, "[lint.value-written-twice]\nmode = \"refuse\"\n")?;
        refuses("value-written-twice, b.ts:1", "local_boss");
        fs::write(&lints, "[lint.loop-in-loop]\nmode = \"refuse\"\n")?;
        let merged = merge("local_boss");
        assert_eq!(merged.code, Some(0), "{}{}", merged.out, merged.err);
        let unread = "the compiler's lints look at the commits of pull requests alone";
        assert!(merged.out.contains(unread), "{}", merged.out);
        fs::write(&lints, stood)?;
        assert_eq!(self.head(), head);
        assert_eq!(fs::read_to_string(&edited)?, wider);
        Ok(())
    }
}

/// Breaks: read who merges from the checkout's files, or from the change that is to be merged; merge a place that a lint
/// refuses; or keep to itself which files no lint read.
#[test]
fn neither_an_edit_nor_the_change_itself_says_who_merges() -> Result<(), Box<dyn Error>> {
    Alone::open("main")?.merges_by_its_main_branch()
}

/// Break: take `main` for the main branch of the company's own repository.
#[test]
fn a_change_goes_into_a_main_branch_of_another_name() -> Result<(), Box<dyn Error>> {
    Alone::open("trunk")?.merges_by_its_main_branch()
}
