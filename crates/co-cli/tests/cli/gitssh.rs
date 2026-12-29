//! git by ssh through `co git`: the hosts of the company's own projects, by a stand-in for ssh that runs the remote command
//! on this computer.

use std::{
    error::Error,
    fs,
    process::Command,
};

use co_fixtures::Program as _;

use crate::{
    git::Office,
    settings::settings,
};

type Outcome = Result<(), Box<dyn Error>>;

/// The host of the project.
const HOST: &str = "git@h.example";

/// An [`Office`] whose own checkout has an ssh address as its origin, and the stand-in for ssh first on PATH.
struct Far {
    office: Office,
    /// The variables of each call.
    vars: Vec<(&'static str, String)>,
}

impl Far {
    /// The project's origin is `before` and then the path of its repository.
    fn open(before: &str) -> Result<Far, Box<dyn Error>> {
        let office = Office::open()?;
        fs::create_dir(office.path("ssh"))?;
        let path = format!(
            "{}:{}:/usr/bin:/bin",
            office.path("ssh").display(),
            office.path("main/bin/shims").display()
        );
        let far = Far {
            office,
            vars: vec![("PATH", path)],
        };
        far.stands_in("ssh")?;
        for repo in ["elsewhere.git", "fork.git"] {
            far.plain(".", &["init", "-q", "--bare", repo])?;
            let to = far.at(repo);
            far.plain("clone", &["push", "-q", &to, "HEAD:refs/heads/one"])?;
        }
        let origin = format!("{before}{}", far.at("elsewhere.git"));
        far.plain("main", &["remote", "set-url", "origin", &origin])?;
        far.plain("clone", &["remote", "add", "far", &origin])?;
        Ok(far)
    }

    /// Lays the stand-in under `name`. It writes its words down, and tells the host that the file `named` holds.
    fn stands_in(&self, name: &str) -> Outcome {
        let text = format!(
            "#!/bin/sh\ncd '{}'\nfor word do\n  if [ \"$word\" = -G ]; then echo \"hostname $(cat named)\"; exec test -f \
             named; fi\n  last=$word\ndone\necho \"{name} $*\" >> dialed\neval \"exec $last\"\n",
            self.at("ssh")
        );
        Ok(self.office.path(&format!("ssh/{name}")).script(&text)?)
    }

    /// The path of `name`.
    fn at(&self, name: &str) -> String {
        self.office.path(name).display().to_string()
    }

    /// A call without what the session of this suite gives git.
    fn command(&self, program: &str, folder: &str, args: &[&str]) -> Command {
        let mut command = self.office.command(program, folder, args);
        command
            .env_remove("GIT_SSH_COMMAND")
            .env_remove("CO_SSH_COMMAND")
            .env("GIT_CONFIG_COUNT", "0");
        command
    }

    /// The real git, which has to succeed.
    fn plain(&self, folder: &str, args: &[&str]) -> Outcome {
        let out = self.command("/usr/bin/git", folder, args).output()?;
        let said = String::from_utf8(out.stderr)?;
        assert!(out.status.success(), "{args:?}: {said}");
        Ok(())
    }

    /// What `program` says where it fails, none where it does not, and the calls of ssh that came of it.
    fn ran(
        &self,
        program: &str,
        folder: &str,
        args: &[&str],
    ) -> Result<(Option<String>, Vec<String>), Box<dyn Error>> {
        let mut command = self.command(&self.at(program), folder, args);
        command.envs(self.vars.iter().map(|(name, value)| (name, value)));
        let out = command.output()?;
        let said = String::from_utf8(out.stderr)?;
        let calls = self.office.path("ssh/dialed");
        let dialed = fs::read_to_string(&calls).unwrap_or_default();
        if !dialed.is_empty() {
            fs::remove_file(calls)?;
        }
        Ok((
            (!out.status.success()).then_some(said),
            dialed.lines().map(str::to_owned).collect(),
        ))
    }

    /// git through the shim, in the clone.
    fn git(
        &self,
        args: &[&str],
    ) -> Result<(Option<String>, Vec<String>), Box<dyn Error>> {
        self.ran("main/bin/shims/git", "clone", args)
    }

    /// Checks that git does `args` in the clone, by one call or more of the stand-in `name`.
    fn goes(&self, name: &str, args: &[&str]) -> Outcome {
        let (failed, dialed) = self.git(args)?;
        assert_eq!(failed, None, "{args:?}");
        assert!(!dialed.is_empty(), "{args:?}");
        for call in dialed {
            assert!(
                call.starts_with(&format!("{name} -o BatchMode=yes ")),
                "{args:?}: {call}"
            );
        }
        Ok(())
    }

    /// Checks that git fails with `says` at `args` in the clone, and ssh did not start.
    fn stops(&self, args: &[&str], says: &str) -> Outcome {
        let (failed, dialed) = self.git(args)?;
        assert!(
            failed.as_ref().is_some_and(|said| said.contains(says)),
            "{args:?}: {failed:?}"
        );
        assert_eq!(dialed, Vec::<String>::new(), "{args:?}");
        Ok(())
    }
}

/// In both forms of an address, with a port too, and whatever the clone's settings say of ssh. Breaks: leave ssh out of the
/// transports, `GIT_SSH_VARIANT` out of the variables, or `BatchMode` out of the call.
#[test]
fn a_project_is_cloned_fetched_and_pushed_by_its_ssh_address() -> Outcome {
    for before in [
        format!("{HOST}:"),
        format!("ssh://{HOST}"),
        format!("ssh://{HOST}:2222"),
    ] {
        let far = Far::open(&before)?;
        let origin = format!("{before}{}", far.at("elsewhere.git"));
        far.goes("ssh", &["clone", "-q", &origin, "new"])?;
        far.goes("ssh", &["fetch", "-q", "far"])?;
        far.goes("ssh", &["push", "-q", "far", "HEAD:refs/heads/two"])?;
        far.goes("ssh", &["-c", "ssh.variant=simple", "fetch", "-q", "far"])?;
        let own = format!("core.sshCommand=touch {}", far.at("started"));
        far.goes("ssh", &["-c", &own, "fetch", "-q", "far"])?;
        assert!(!far.office.path("started").exists());
        far.plain("elsewhere.git", &["rev-parse", "refs/heads/two"])?;
    }
    Ok(())
}

/// Breaks: compare the host alone, without its user or its port; or read the projects' addresses with the call's own
/// settings.
#[test]
fn no_other_host_user_or_port_is_reached() -> Outcome {
    let mut far = Far::open(&format!("ssh://{HOST}"))?;
    let path = far.at("elsewhere.git");
    let refused = "git reaches by ssh only the host that a project";
    for before in [
        "ssh://git@other.example",
        "git@other.example:",
        "ssh://eve@h.example",
        "ssh://h.example",
        "ssh://git@h.example:2222",
        "git+ssh://git@other.example",
    ] {
        far.stops(&["ls-remote", &format!("{before}{path}")], refused)?;
    }
    let instead = "url.ssh://git@other.example/.insteadOf";
    let setting = format!("{instead}=ssh://{HOST}/");
    far.stops(&["-c", &setting, "fetch", "far"], refused)?;
    far.vars.extend([
        ("GIT_CONFIG_COUNT", "1".to_owned()),
        ("GIT_CONFIG_KEY_0", instead.to_owned()),
        ("GIT_CONFIG_VALUE_0", format!("ssh://{HOST}/")),
    ]);
    far.stops(&["fetch", "far"], refused)?;
    far.vars.truncate(1);
    let named =
        format!("[url \"ssh://git@other.example/\"]\n\tinsteadOf = ssh://{HOST}/\n");
    fs::write(far.office.path("named"), named)?;
    far.vars.push(("GIT_CONFIG_GLOBAL", far.at("named")));
    far.stops(&["fetch", "far"], refused)
}

/// Breaks: hold a push to the host alone, or a fetch to the path.
#[test]
fn a_push_goes_only_where_the_project_pushes() -> Outcome {
    let far = Far::open(&format!("{HOST}:"))?;
    let fork = format!("{HOST}:{}", far.at("fork.git"));
    far.goes("ssh", &["fetch", "-q", &fork, "one"])?;
    let push = ["push", "-q", &fork, "HEAD:refs/heads/two"];
    let allowed = format!("own checkout pushes: {HOST}:{}.", far.at("elsewhere"));
    far.stops(&push, &allowed)?;
    far.plain("main", &["remote", "set-url", "--push", "origin", &fork])?;
    far.goes("ssh", &push)?;
    far.stops(
        &["push", "-q", "far", "HEAD:refs/heads/two"],
        "git pushes by ssh only where",
    )
}

/// Breaks: look only at how the remote command begins or at its end, or let an option through that git does not give.
#[test]
fn the_host_runs_git_s_two_services_alone() -> Outcome {
    let far = Far::open(&format!("{HOST}:"))?;
    let started = far.at("started");
    let refused = "these are no words of a git";
    let upload = format!("--upload-pack=touch {started}; git-upload-pack");
    far.stops(&["ls-remote", &upload, "far"], refused)?;
    let receive = format!("remote.far.receivepack=touch {started}; git-receive-pack");
    far.stops(&["-c", &receive, "push", "far", "HEAD:two"], refused)?;
    let path = far.at("elsewhere.git");
    let fetch = format!("git-upload-pack '{path}'");
    let behind = format!("{fetch}; touch '{started}'");
    let archive = format!("git-upload-archive '{path}'");
    for words in [
        &[HOST, &behind][..],
        &[HOST, &archive],
        &[HOST, &fetch, "more"],
        &[HOST],
        &["-oProxyCommand=true", HOST, &fetch],
        &["-o", "ProxyCommand=true", HOST, &fetch],
        &["-p", "x", HOST, &fetch],
        &[],
    ] {
        let args = [&["git-ssh", "--"], words].concat();
        let (failed, dialed) = far.ran("main/bin/co", "clone", &args)?;
        assert!(
            failed.as_ref().is_some_and(|said| said.contains(refused)),
            "{words:?}: {failed:?}"
        );
        assert_eq!(dialed, Vec::<String>::new(), "{words:?}");
    }
    let words = ["git-ssh", "--", HOST, &fetch];
    let (_, dialed) = far.ran("main/bin/co", "clone", &words)?;
    assert_eq!(dialed.len(), 1);
    assert!(!far.office.path("started").exists());
    Ok(())
}

/// Breaks: take an address of GitHub into the list, ask ssh nothing, compare the case, or go on where ssh gives no answer.
#[test]
fn with_the_app_no_ssh_reaches_github() -> Outcome {
    let far = Far::open("git@github.com:")?;
    far.goes("ssh", &["fetch", "-q", "far"])?;
    let app = |far: &Far| fs::write(far.office.path("main/build/app.toml"), "");
    app(&far)?;
    far.stops(&["fetch", "far"], "transport 'ssh' not allowed")?;

    let far = Far::open("git@work:")?;
    app(&far)?;
    far.stops(&["fetch", "far"], "ssh does not say which host")?;
    for name in ["github.com", "GitHub.com.", "ssh.github.com"] {
        fs::write(far.office.path("ssh/named"), name)?;
        far.stops(&["fetch", "far"], "is GitHub, which git reaches over https")?;
    }
    for name in ["h.example", "notgithub.com"] {
        fs::write(far.office.path("ssh/named"), name)?;
        far.goes("ssh", &["fetch", "-q", "far"])?;
    }
    Ok(())
}

/// Also in a submodule and in a git that git starts. Breaks: drop the person's command, take the check for it in the second
/// git, or start it before the checks.
#[test]
fn the_person_s_own_ssh_command_starts_in_place_of_ssh() -> Outcome {
    let mut far = Far::open(&format!("{HOST}:"))?;
    far.stands_in("own")?;
    let own = format!("'{}' -4", far.at("ssh/own"));
    far.vars.push(("GIT_SSH_COMMAND", own));
    let starts = |args: &[&str]| -> Outcome {
        let (failed, dialed) = far.git(args)?;
        assert_eq!(failed, None, "{args:?}");
        assert!(!dialed.is_empty(), "{args:?}");
        for call in dialed {
            assert!(call.starts_with("own -4 -o BatchMode=yes "), "{call}");
        }
        Ok(())
    };
    starts(&["fetch", "-q", "far"])?;
    // git puts its own folder first on the PATH of an alias.
    let again = format!(
        "alias.again=!'{}' fetch -q far",
        far.at("main/bin/shims/git")
    );
    starts(&["-c", &again, "again"])?;
    far.stops(
        &["ls-remote", "git@other.example:a"],
        "git reaches by ssh only",
    )?;
    let part = format!("{HOST}:{}", far.at("fork.git"));
    far.plain("clone", &["init", "-q", "../whole"])?;
    let module = format!("[submodule \"part\"]\n\tpath = part\n\turl = {part}\n");
    fs::write(far.office.path("whole/.gitmodules"), module)?;
    far.plain(
        "clone",
        &["clone", "-q", "../fork.git", "../whole/part", "-b", "one"],
    )?;
    far.plain("whole", &["add", "."])?;
    let name = ["-c", "user.name=Bo", "-c", "user.email=bo@example.com"];
    far.plain("whole", &[&name[..], &["commit", "-qm", "one"]].concat())?;
    let whole = far.at("whole");
    starts(&["clone", "-q", "--recurse-submodules", &whole, "copy"])?;

    far.vars = vec![
        far.vars.remove(0),
        ("CO_SSH_COMMAND", "'co' git-ssh --".to_owned()),
    ];
    let fetch = format!("git-upload-pack '{}'", far.at("elsewhere.git"));
    let words = ["git-ssh", "--", HOST, &fetch];
    let (failed, dialed) = far.ran("main/bin/co", "clone", &words)?;
    let said = failed.unwrap_or_default();
    assert!(said.contains("names co itself"), "{said}");
    assert_eq!(dialed, Vec::<String>::new());
    Ok(())
}

/// Breaks: ask the company's own checkout alone, end at a project whose folder is gone or that git does not read, or say
/// nothing of the second.
#[test]
fn the_host_of_each_project_in_the_settings_is_reached() -> Outcome {
    let mut far = Far::open("https://h.example")?;
    let origin = format!("{HOST}:{}", far.at("elsewhere.git"));
    far.plain(".", &["init", "-q", "shop"])?;
    far.plain("shop", &["remote", "add", "origin", &origin])?;
    far.stops(&["ls-remote", &origin], "transport 'ssh' not allowed")?;
    let row = |name: &str| {
        format!(
            "[[repository]]\nname = \"this.computer/{name}\"\ncheckout = \"{name}\"\nmain = \"main\"\n\n"
        )
    };
    let rows = format!("{}{}[owner]", row("gone") + &row("broken"), row("shop"));
    let text = settings("main").replacen("[owner]", &rows, 1);
    fs::write(far.office.path("main/bin/co-test.toml"), text)?;
    far.plain(".", &["init", "-q", "broken"])?;
    fs::write(far.office.path("broken/.git/config"), "[")?;
    far.vars.push(("CO_STORE", far.at("store")));
    far.goes("ssh", &["ls-remote", &origin])?;
    far.stops(&["ls-remote", "git@other.example:a"], "bad config line 1")
}
