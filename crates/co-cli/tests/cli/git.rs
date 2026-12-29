//! `co git` and the shim before it, on the binary of a company that is not the sample: which calls go straight to git,
//! which go to `co`, and what is refused.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
};

use co_fixtures::Program as _;
use tempfile::TempDir;

use crate::settings::settings;

type Outcome = Result<(), Box<dyn Error>>;

/// The shim's text, as co lays it at `bin/shims/git`.
const SHIM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../co-command/src/laid/git-shim.sh"
);
/// The hook that checks a push's address, as co lays it at `build/git-hooks/company/pre-push`.
const HOOK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../co-command/src/laid/pre-push.sh"
);
/// The repository that [`settings`] names.
const REPOSITORY: &str = "lin/office";
/// The author that the settings' App writes as.
const APP: &str = "lin-app[bot]";

/// A company's checkout with its `co` and shim, a worktree of it, as the task store is one, a clone of its own, and a
/// repository of somebody else's.
pub(crate) struct Office(TempDir);

impl Office {
    pub(crate) fn open() -> Result<Office, Box<dyn Error>> {
        let office = Office(tempfile::tempdir()?);
        for folder in ["main/bin/shims", "main/build/git-hooks/company"] {
            fs::create_dir_all(office.path(folder))?;
        }
        let co = Path::new(env!("CARGO_BIN_EXE_co"));
        office.path("main/bin/co-test").copy_of(co)?;
        fs::write(office.path("main/bin/co-test.toml"), settings("main"))?;
        office.co("exec \"${0%/*}/co-test\" \"$@\"")?;
        office.path("main/bin/shims/git").copy_of(Path::new(SHIM))?;
        office
            .path("main/build/git-hooks/company/pre-push")
            .copy_of(Path::new(HOOK))?;
        let company = format!("[company]\n# Ours.\nrepository = \"{REPOSITORY}\"\n");
        fs::write(office.path("main/build/company.toml"), company)?;
        for args in [
            &["init", "-q", "main"][..],
            &["-C", "main", "config", "user.name", "Bo"],
            &["-C", "main", "config", "user.email", "bo@example.com"],
            &["-C", "main", "commit", "-q", "--allow-empty", "-m", "one"],
            &["-C", "main", "remote", "add", "origin", "../elsewhere.git"],
            &[
                "-C",
                "main",
                "worktree",
                "add",
                "-q",
                "../a worktree",
                "-b",
                "work",
            ],
            &["clone", "-q", "main", "clone"],
            &["-C", "clone", "config", "user.name", "Bo"],
            &["-C", "clone", "config", "user.email", "bo@example.com"],
            &["init", "-q", "--bare", "elsewhere.git"],
        ] {
            let out = office.command("git", ".", args).output()?;
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8(out.stderr)?
            );
        }
        Ok(office)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Puts the script `text` where the shim looks for `co`.
    fn co(&self, text: &str) -> Outcome {
        Ok(self
            .path("main/bin/co")
            .script(&format!("#!/bin/sh\n{text}\n"))?)
    }

    pub(crate) fn command(
        &self,
        git: impl AsRef<Path>,
        folder: &str,
        args: &[&str],
    ) -> Command {
        let mut command = Command::new(git.as_ref());
        command.args(args).current_dir(self.path(folder));
        command
            .env("HOME", self.0.path())
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    /// git through the shim.
    fn git(&self, folder: &str, args: &[&str]) -> Result<Output, Box<dyn Error>> {
        Ok(self
            .command(self.path("main/bin/shims/git"), folder, args)
            .output()?)
    }

    /// What `co` says where it refuses, and none where git ran and did it.
    fn refused(
        &self,
        folder: &str,
        args: &[&str],
    ) -> Result<Option<String>, Box<dyn Error>> {
        let out = self.git(folder, args)?;
        let said = String::from_utf8(out.stderr)?;
        assert!(
            out.status.success() || said.contains("co: "),
            "{folder}: {args:?}: {said}"
        );
        Ok((!out.status.success()).then_some(said))
    }

    /// The branches that reached the other repository.
    fn arrived(&self) -> Result<String, Box<dyn Error>> {
        let args = ["for-each-ref", "--format=%(refname:short)"];
        let out = self.command("git", "elsewhere.git", &args).output()?;
        Ok(String::from_utf8(out.stdout)?)
    }

    /// A folder whose `git` prints what it gets, for a PATH that begins with it.
    fn echoing(&self) -> Result<String, Box<dyn Error>> {
        fs::create_dir(self.path("echo"))?;
        let git =
            "#!/bin/sh\necho \"git $GIT_ALLOW_PROTOCOL ${GIT_TRACE_REDACT-hidden} $*\"\n";
        self.path("echo/git").script(git)?;
        Ok(format!("{}:/usr/bin:/bin", self.path("echo").display()))
    }
}

/// Each item of the shim's list goes straight to git, and so with no `co` there; each other call goes to `co`, and with
/// none there it doesn't run. Breaks: take an item off the list; add a command that writes, an option that starts a
/// program or writes a file, or letters written together; take `-c` or a last `-C` before a read; or run git where `co`
/// is missing.
#[test]
fn reads_of_the_list_alone_go_past_co() -> Outcome {
    let office = Office::open()?;
    let path = office.echoing()?;
    let ran = |args: &[&str]| -> Result<(bool, String), Box<dyn Error>> {
        let shim = office.path("main/bin/shims/git");
        let out = office
            .command(shim, "clone", args)
            .env("PATH", &path)
            .output()?;
        Ok((out.status.success(), String::from_utf8(out.stdout)?))
    };
    let commands = [
        "blame",
        "cat-file",
        "diff",
        "for-each-ref",
        "grep",
        "log",
        "ls-files",
        "ls-tree",
        "merge-base",
        "rev-list",
        "rev-parse",
        "show",
        "status",
    ];
    let options = "-1 -20 -300 -n5 -n50 -U0 -U10 -A2 -A20 -B2 -C2 -C20 -A -B -E -F -L -b -c -d -e -h -i -l -m -n -o -p \
                   -q -r -s -t -v -w -z -M -iE -lE -ln -nE -niE -sb -uall -uno --all --branch --branches --cached --check --count --decorate \
                   --exclude-standard --first-parent --follow --graph --ignore-case --is-ancestor --left-right --merges \
                   --name-only --name-status --no-color --no-merges --no-patch --not --numstat --oneline --others --patch \
                   --porcelain --quiet --remotes --reverse --short --shortstat --staged --stat --tags --verify \
                   --abbrev-ref --absolute-git-dir --git-common-dir --git-dir --git-path --is-inside-work-tree \
                   --show-toplevel --after=1 --author=a --before=1 --date=iso --diff-filter=A --format=%h --grep=a \
                   --max-count=1 --path-format=absolute --pretty=%h --short=8 --since=1 --sort=a --until=1 \
                   --untracked-files=no";
    let mut plain: Vec<Vec<&str>> =
        commands.iter().map(|command| vec![*command]).collect();
    plain.extend(
        options
            .split_whitespace()
            .map(|option| vec!["log", option, "a b"]),
    );
    plain.push(vec!["diff", "main", "--", "--output=x", "-O"]);
    plain.push(vec!["-C", "x", "status"]);
    plain.push(vec![
        "-C",
        "x",
        "--no-replace-objects",
        "-C",
        "a b",
        "log",
        "-1",
    ]);
    let judged = [
        &[][..],
        &["--version"],
        &["-C"],
        &["-C", "status"],
        &["-C", "x"],
        &["-Cx", "status"],
        &["-C", "x", "push"],
        &["-C", "x", "-c", "a.b=c", "status"],
        &["-C", "x", "diff", "--output=x"],
        &["--no-replace-objects"],
        &["--no-replace-objects", "commit"],
        &["-c", "a.b=c", "status"],
        &["--config-env=a.b=HOME", "log"],
        &["--config-env", "a.b=HOME", "log"],
        &["--git-dir", "x", "log"],
        &["--git-dir=x", "log"],
        &["--exec-path=x", "log"],
        &["--paginate", "log"],
        &["commit", "-m", "x"],
        &["push"],
        &["fetch"],
        &["config", "user.name"],
        &["remote", "-v"],
        &["branch"],
        &["stash", "list"],
        &["an-alias"],
        &["diff", "--output=x"],
        &["diff", "--output", "x"],
        &["diff", "--ext-diff"],
        &["log", "main", "--textconv"],
        &["grep", "--open-files-in-pager", "x"],
        &["grep", "--open-files-in-pager=vi", "x"],
        &["grep", "-O", "x"],
        &["grep", "-Ovi", "x"],
        &["grep", "-nO", "x"],
        &["grep", "-n5Ovi", "x"],
        &["grep", "-GOvi", "x"],
        &["grep", "-LOvi", "x"],
        &["grep", "-f", "x"],
        &["rev-parse", "--parseopt"],
        &["status", "--help"],
    ];
    for there in [true, false] {
        if there {
            office.co("echo \"co $*\"")?;
        } else {
            fs::remove_file(office.path("main/bin/co"))?;
        }
        for args in &plain {
            let line = format!("git https:file hidden {}\n", args.join(" "));
            assert_eq!(ran(args)?, (true, line), "{there}: {args:?}");
        }
        for args in judged {
            let words = [&["co", "git", "--"], args].concat();
            let line = match there {
                true => format!("{}\n", words.join(" ")),
                false => String::new(),
            };
            assert_eq!(ran(args)?, (there, line), "{there}: {args:?}");
        }
    }
    Ok(())
}

/// The real git gets the two transports and traces that hide credentials on both ways, whatever the caller sets and where
/// it sets nothing, and its words as they are. Break: take either out of the shim or of `co git`, or join the words.
#[test]
fn git_runs_with_two_transports_and_traces_that_hide_credentials() -> Outcome {
    let office = Office::open()?;
    let path = office.echoing()?;
    for args in [&["status"][..], &["-c", "a.b=c", "status"], &["--", "x"]] {
        for set in [
            &[("GIT_ALLOW_PROTOCOL", "ext:ssh"), ("GIT_TRACE_REDACT", "0")][..],
            &[],
        ] {
            for program in ["main/bin/shims/git", "main/bin/co"] {
                let words = match program {
                    "main/bin/co" => [&["git", "--"][..], args].concat(),
                    _ => args.to_vec(),
                };
                let out = office
                    .command(office.path(program), "clone", &words)
                    .env("PATH", &path)
                    .env_remove("GIT_ALLOW_PROTOCOL")
                    .env_remove("GIT_TRACE_REDACT")
                    .envs(set.iter().copied())
                    .output()?;
                let line = format!("git https:file hidden {}\n", args.join(" "));
                assert_eq!(String::from_utf8(out.stdout)?, line, "{program}: {set:?}");
            }
        }
    }
    Ok(())
}

/// The shim never runs itself or another copy of it, however PATH spells their folders. The limit on its processor time
/// ends one that would. Breaks, each in turn: keep the slashes at a folder's end, and two copies call each other; leave
/// out the look for its own file.
#[test]
fn a_read_finds_the_real_git_behind_each_spelling_of_the_shims_folder() -> Outcome {
    let office = Office::open()?;
    let real = office.echoing()?;
    fs::create_dir_all(office.path("copy/shims"))?;
    office.path("copy/shims/git").copy_of(Path::new(SHIM))?;
    symlink(office.path("main/bin/shims"), office.path("other"))?;
    let shim = office.path("main/bin/shims/git").display().to_string();
    for folders in [
        &["main/bin/shims"][..],
        &["main/bin/shims/"],
        &["main/bin/shims//"],
        &["copy/shims/", "main/bin/shims/"],
        &["other"],
    ] {
        let shims: String = folders
            .iter()
            .map(|folder| format!("{}:", office.path(folder).display()))
            .collect();
        let limited = ["-c", "ulimit -t 2; exec \"$0\" status", &shim];
        let out = office
            .command("/bin/sh", "clone", &limited)
            .env("PATH", format!("{shims}{real}"))
            .output()?;
        let said = String::from_utf8(out.stdout)?;
        assert_eq!(
            said, "git https:file hidden status\n",
            "{folders:?}: {}",
            out.status
        );
    }
    Ok(())
}

/// On macOS both ways start the git of the developer tools and not the system's stub, which sets variables of the tools for
/// what it starts. Break: take the look for the tools out of the shim, or `real` out of `co git`.
#[cfg(target_os = "macos")]
#[test]
fn git_starts_without_the_system_s_stub() -> Outcome {
    let selected = Path::new("/var/db/xcode_select_link");
    let tools = match selected.is_symlink() {
        true => selected,
        false => Path::new("/Applications/Xcode.app/Contents/Developer"),
    };
    assert!(
        tools.join("usr/bin/git").is_file(),
        "no git in {}",
        tools.display()
    );
    let office = Office::open()?;
    office
        .path("told")
        .script("#!/bin/sh\necho \"by ${SDKROOT:+the stub}\"\n")?;
    fs::write(office.path("clone/a"), "one\n")?;
    assert_eq!(office.refused("clone", &["add", "a"])?, None);
    fs::write(office.path("clone/a"), "two\n")?;
    for args in [&["diff"][..], &["-c", "a.b=c", "diff"]] {
        let out = office
            .command(office.path("main/bin/shims/git"), "clone", args)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", office.path("main/bin/shims").display()),
            )
            .env("GIT_EXTERNAL_DIFF", office.path("told"))
            .env_remove("SDKROOT")
            .output()?;
        assert_eq!(String::from_utf8(out.stdout)?, "by \n", "{args:?}");
    }
    Ok(())
}

/// Break: take the variable off neither way, and a `co` that a hook starts from another checkout serves this one.
#[test]
fn git_gets_no_variable_of_this_call_and_ends_with_its_own_code() -> Outcome {
    let office = Office::open()?;
    fs::create_dir(office.path("real"))?;
    office
        .path("real/git")
        .script("#!/bin/sh\necho \"${CO_CHECKOUT-none}\"\nexit 7\n")?;
    let out = office
        .command(office.path("main/bin/co"), "clone", &["git", "--", "fetch"])
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", office.path("real").display()),
        )
        .env("CO_CHECKOUT", office.path("main"))
        .output()?;
    assert_eq!(
        (out.status.code(), String::from_utf8(out.stdout)?),
        (Some(7), "none\n".to_owned())
    );
    let out = office
        .command(office.path("main/bin/co"), "clone", &["git", "--", "fetch"])
        .env("PATH", office.path("main/bin/shims"))
        .output()?;
    assert_eq!(out.status.code(), Some(127));
    Ok(())
}

/// A commit whose author would be the App is named, whichever way the name came, and made all the same; another author's
/// commit and another command get no line. Breaks: leave git's own options out of the question; the name given with `-c`
/// goes unsaid. Ask at every command; `status` gets the line.
#[test]
fn a_commit_under_the_app_s_name_is_said() -> Outcome {
    let office = Office::open()?;
    let git = |args: &[&str]| -> Result<String, Box<dyn Error>> {
        let out = office.git("clone", args)?;
        let said = String::from_utf8(out.stderr)?;
        assert!(out.status.success(), "{args:?}: {said}");
        Ok(said)
    };
    let commit = ["commit", "-q", "--allow-empty", "-m", "two  words *"];
    assert_eq!(git(&commit)?, "");
    let app = format!("user.name={APP}");
    let said = git(&[&["-c", &app][..], &commit].concat())?;
    assert!(
        said.starts_with("co: this commit's author is the App"),
        "{said}"
    );
    git(&["config", "user.name", APP])?;
    let said = git(&commit)?;
    assert!(
        said.starts_with("co: this commit's author is the App"),
        "{said}"
    );
    assert_eq!(git(&["-C", ".", "status", "--short"])?, "");
    let subjects = office.git("clone", &["log", "-n", "3", "--format=%s"])?;
    assert_eq!(
        String::from_utf8(subjects.stdout)?,
        "two  words *\n".repeat(3)
    );
    Ok(())
}

/// Breaks, each in turn: refuse it in every clone; let it through in one whose pushes are searched; leave git's own
/// options out of the question, and the clone named with `-C` isn't asked; let an alias through, in either way git writes
/// one, or a command that runs no hook; or compare the folder's name as it is written.
#[test]
fn a_push_that_skips_the_search_is_refused() -> Outcome {
    let office = Office::open()?;
    let program = office.path("build/git-hooks/program");
    fs::create_dir_all(&program)?;
    symlink(&program, office.path("linked"))?;
    for (clone, hooks) in [
        ("ours", "hooks"),
        ("read by strangers", "~/build/git-hooks/program"),
        ("by a link", "~/linked/"),
    ] {
        fs::create_dir(office.path(clone))?;
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Bo"],
            &["config", "user.email", "bo@example.com"],
            &["config", "core.hooksPath", hooks],
            &["commit", "-q", "--allow-empty", "-m", "one"],
            &["init", "-q", "--bare", "to.git"],
        ] {
            assert_eq!(office.refused(clone, args)?, None, "{clone}: {args:?}");
        }
    }
    let refused = |clone: &str, words: &[&str]| -> Result<bool, Box<dyn Error>> {
        let folder = office.path(clone).display().to_string();
        let args = [&["-C", &folder], words, &["to.git", "HEAD:refs/heads/new"]].concat();
        let said = office.refused(".", &args)?;
        if let Some(said) = &said {
            assert!(
                said.contains("co: strangers read this repository"),
                "{said}"
            );
        }
        Ok(said.is_some())
    };
    for words in [
        &["push", "--no-verify"][..],
        &["push", "--force", "--no-verif"],
        &["--shallow-file", "log", "push", "--no-verify"],
        &["-c", "alias.up=push -q", "up"],
        &["-c", "alias.up=push -q", "up", "--no-verify"],
        &["-c", "alias.past=push --no-'verify'", "past"],
        &[
            "-c",
            "alias.past=push --no-verify",
            "-c",
            "alias.other=past",
            "other",
        ],
        &["-c", "alias.past=-c a.b=c push --no-verify", "past"],
        &["-c", "alias.past=!git push -q --no-verify", "past"],
        &["send-pack", "-q"],
    ] {
        assert!(!refused("ours", words)?, "{words:?}");
        assert!(refused("read by strangers", words)?, "{words:?}");
        assert!(refused("by a link", words)?, "{words:?}");
    }
    assert!(!refused("read by strangers", &["push", "--no-verbose"])?);
    let said = office.refused(
        "read by strangers",
        &["-c", "alias.up.command=push -q", "up", "to.git"],
    )?;
    assert!(
        said.is_some_and(|said| said.contains("co: strangers read this repository")),
        "an alias of git's newer form"
    );
    assert_eq!(
        office.refused("read by strangers", &["stash", "list"])?,
        None
    );
    Ok(())
}

/// A clone that strangers read keeps the hook that searches its pushes, whatever the call or its variables say of hooks.
/// The clone's own file names the hook, or the file that the settings of a session include. Breaks, each in turn: ask with
/// the call's own options; ask with its variables; ask without a session's settings; keep
/// `GIT_CONFIG` for the question; or leave the hook's folder out.
#[test]
fn no_call_takes_the_search_from_a_push() -> Outcome {
    let office = Office::open()?;
    let program = office.path("build/git-hooks/program");
    fs::create_dir_all(&program)?;
    program
        .join("pre-push")
        .script("#!/bin/sh\necho 'the search ran' >&2\nexit 1\n")?;
    fs::create_dir(office.path("none"))?;
    let none = office.path("none").display().to_string();
    let hooks = format!("core.hooksPath={none}");
    fs::write(
        office.path("include"),
        format!("[core]\n\thooksPath = {none}\n"),
    )?;
    let include = format!("include.path={}", office.path("include").display());
    let to = ["push", "-q", "../elsewhere.git", "HEAD:refs/heads/new"];
    for file in ["clone/.git/config", "main/build/git-hooks/public.config"] {
        let file = office.path(file);
        let before = fs::read_to_string(&file).unwrap_or_default();
        fs::write(
            &file,
            format!("{before}[core]\n\thooksPath = ~/build/git-hooks/program\n"),
        )?;
        for own in [
            &[][..],
            &["-c", &hooks],
            &["--config-env=core.hooksPath=NONE"],
            &["--config-env", "core.hooksPath=NONE"],
            &["-c", &include],
            &["-C", ".", "-c", &hooks, "--git-dir=.git"],
        ] {
            for given in [false, true] {
                let mut git = office.command(
                    office.path("main/bin/shims/git"),
                    "clone",
                    &[own, &to].concat(),
                );
                git.env("NONE", &none);
                if given {
                    git.envs([
                        ("GIT_CONFIG_COUNT", "1"),
                        ("GIT_CONFIG_KEY_0", "core.hooksPath"),
                        ("GIT_CONFIG_VALUE_0", &none),
                        ("GIT_CONFIG", "/dev/null"),
                    ]);
                }
                let out = git.output()?;
                let said = String::from_utf8(out.stderr)?;
                assert!(
                    !out.status.success() && said.contains("the search ran"),
                    "{own:?}, by variables too: {given}: {said}"
                );
            }
        }
        for skipping in [
            [&["-c", &hooks], &to[..], &["--no-verify"]].concat(),
            [&["-c", "alias.up=push -q", "up"], &to[2..]].concat(),
        ] {
            let mut git =
                office.command(office.path("main/bin/shims/git"), "clone", &skipping);
            let out = git.env("GIT_CONFIG", "/dev/null").output()?;
            let said = String::from_utf8(out.stderr)?;
            assert!(
                said.contains("co: strangers read this repository"),
                "{skipping:?}: {said}"
            );
        }
        fs::write(&file, before)?;
    }
    assert_eq!(office.arrived()?, "");
    Ok(())
}

/// From the checkout and a worktree a push to another address sends nothing, whichever way the address came; a clone of
/// its own pushes where it likes, though the owner's stop cannot be asked. Breaks, each in turn: leave the hook's folder
/// out; put it before git's own options; let `--no-verify` through; let an alias through; judge the clone as the
/// checkout; or refuse where the store does not answer.
#[test]
fn a_push_from_the_company_s_checkout_goes_to_its_repository_alone() -> Outcome {
    let office = Office::open()?;
    let elsewhere = office.path("elsewhere.git").display().to_string();
    let ours = format!("https://github.com/{REPOSITORY}.git");
    let address = format!("remote.origin.url={ours}");
    let rule = format!("url.{elsewhere}.insteadOf={ours}");
    let push_rule = format!("url.{elsewhere}.pushInsteadOf={ours}");
    let pushed = format!("remote.origin.pushurl={elsewhere}");
    let push = ["push", "-q", "origin", "HEAD:refs/heads/new"];
    for folder in ["main", "a worktree"] {
        for args in [
            push.to_vec(),
            vec!["push", "-q", &elsewhere, "HEAD:refs/heads/new"],
            [&["-c", &address, "-c", &rule][..], &push].concat(),
            vec!["-c", &push_rule, "push", "-q", &ours, "HEAD:refs/heads/new"],
            [&["-c", &address, "-c", &pushed][..], &push].concat(),
            [&["-c", "core.hooksPath=/dev/null"][..], &push].concat(),
            [&["--config-env", "a.b=HOME"][..], &push].concat(),
            vec!["push", "-q", "--no-verify", "origin", "HEAD:refs/heads/new"],
            vec![
                "-c",
                "alias.up=push -q",
                "up",
                "origin",
                "HEAD:refs/heads/new",
            ],
            vec![
                "-c",
                "alias.up=!git push -q origin HEAD:refs/heads/new",
                "up",
            ],
            vec!["send-pack", &elsewhere, "HEAD:refs/heads/new"],
        ] {
            assert!(
                office.refused(folder, &args)?.is_some(),
                "{folder}: {args:?}"
            );
        }
    }
    assert_eq!(office.arrived()?, "");
    let push = ["push", "-q", &elsewhere, "HEAD:refs/heads/new"];
    assert_eq!(office.refused("clone", &push)?, None);
    assert_eq!(office.arrived()?, "new\n");

    fs::remove_file(office.path("main/build/git-hooks/company/pre-push"))?;
    let said = office.refused("main", &push)?.unwrap_or_default();
    assert!(said.contains("cannot be found"), "{said}");
    Ok(())
}

/// A task store with a repository of its own, in the checkout's `.tasks`, is held as the checkout is; a repository beside
/// it is not. Break: compare with the checkout's git folder alone.
#[test]
fn a_store_with_its_own_repository_is_held_as_the_checkout() -> Outcome {
    let office = Office::open()?;
    let elsewhere = office.path("elsewhere.git").display().to_string();
    for folder in ["main/.tasks", "main/other"] {
        let made = office
            .command("git", ".", &["clone", "-q", "clone", folder])
            .output()?;
        assert!(made.status.success(), "{folder}");
    }
    let push = ["push", "-q", &elsewhere, "HEAD:refs/heads/new"];
    let set = ["config", "user.name", "Al"];
    assert!(office.refused("main/.tasks", &push)?.is_some());
    assert!(office.refused("main/.tasks", &set)?.is_some());
    assert_eq!(office.arrived()?, "");
    assert_eq!(office.refused("main/other", &set)?, None);
    assert_eq!(office.refused("main/other", &push)?, None);
    Ok(())
}

/// The hook lets a push go to the company's repository, as GitHub's address may be written, and to no other. Break:
/// compare the beginning alone.
#[test]
fn the_hook_knows_the_company_s_address() -> Outcome {
    let office = Office::open()?;
    let hook = office.path("main/build/git-hooks/company/pre-push");
    for (address, goes) in [
        ("https://github.com/lin/office", true),
        ("https://github.com/lin/office.git", true),
        ("https://github.com/Lin/Office/", true),
        ("https://github.com/lin/office-two", false),
        ("https://github.com/lin/office/../other", false),
        ("https://example.com/lin/office", false),
        ("", false),
    ] {
        let out = office.command(&hook, ".", &["origin", address]).output()?;
        assert_eq!(
            out.status.success(),
            goes,
            "{address}: {}",
            String::from_utf8(out.stderr)?
        );
    }
    fs::write(office.path("main/build/company.toml"), "[company]\n")?;
    let out = office
        .command(&hook, ".", &["origin", "https://github.com/"])
        .output()?;
    assert!(!out.status.success());
    Ok(())
}

/// The checkout and a worktree of it keep their remotes and settings, and read them; a clone of its own changes its own.
/// Breaks, each in turn: pass an empty value over; take a word `config` does not know for a read; leave out `git remote`;
/// judge the clone as the checkout.
#[test]
fn no_command_changes_the_settings_all_worktrees_share() -> Outcome {
    let office = Office::open()?;
    let settings = office.path("main/.git/config");
    let before = fs::read_to_string(&settings)?;
    let writes = [
        &["config", "user.name", "Al"][..],
        &["config", "user.name", ""],
        &["config", "set", "user.name", "Al"],
        &["config", "--unset", "user.name"],
        &["config", "edit"],
        &["config", "--add", "remote.origin.pushurl", "../other.git"],
        &["config", "--file", "../main/.git/config", "user.name", "Al"],
        &["-c", "a.b=c", "config", "--local", "user.name", "Al"],
        &["remote", "set-url", "origin", "../other.git"],
        &[
            "remote",
            "-v",
            "set-url",
            "--push",
            "origin",
            "../other.git",
        ],
        &["remote", "add", "second", "../other.git"],
        &["remote", "rename", "origin", "first"],
        &["remote", "remove", "first"],
    ];
    for folder in ["main", "a worktree"] {
        for args in writes {
            let said = office.refused(folder, args)?.unwrap_or_default();
            assert!(
                said.contains("in a clone of your own"),
                "{folder}: {args:?}: {said}"
            );
        }
        for args in [
            &["config", "user.name"][..],
            &["config", "get", "user.name"],
            &["config", "--type=path", "--get", "user.name"],
            &[
                "config",
                "--show-origin",
                "--get-regexp",
                "^remote",
                "elsewhere",
            ],
            &["config", "--file", "../main/.git/config", "--list"],
            &["remote", "-v"],
            &["remote", "get-url", "--push", "origin"],
        ] {
            assert_eq!(office.refused(folder, args)?, None, "{folder}: {args:?}");
        }
    }
    assert_eq!(fs::read_to_string(&settings)?, before);
    for args in writes
        .into_iter()
        .filter(|args| !args.contains(&"--file") && !args.contains(&"edit"))
    {
        assert_eq!(office.refused("clone", args)?, None, "{args:?}");
    }
    Ok(())
}

/// A command on the company's own store takes the session of the Claude Code process above it, and never the one its
/// environment names. Break: read the variable there too.
#[test]
fn the_company_store_never_takes_the_session_its_environment_names() -> Outcome {
    let office = Office::open()?;
    let out = office
        .command(office.path("main/bin/co"), "main", &["msg", "unread"])
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_posed")
        .env_remove("CO_STORE")
        .output()?;
    let said = String::from_utf8([out.stdout, out.stderr].concat())?;
    assert!(!out.status.success(), "{said}");
    assert!(!said.contains("posed"), "{said}");
    Ok(())
}
