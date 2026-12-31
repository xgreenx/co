//! A made-up project with a setting of its own, tried as its versions would. A stand-in for `gh` plays GitHub.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    os::unix::fs::PermissionsExt as _,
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

use co_trial::{
    GitHub,
    Project,
    Refused,
    Tried,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// 3.0 and v2/b are pre-releases, 2.0 went live, and 1.0 did before it. 3.0 has a setting of its own.
const GH: &str = r#"#!/bin/sh
echo "$*" >> "$0.asked"
case "$*" in
"release list --repo a/b "*)
  [ ! -e "$0.hangs" ] || exec sleep 20
  [ ! -e "$0.silent" ] || { echo "HTTP 502" >&2; exit 1; }
  printf '%s' '[{"tagName":"3.0","isPrerelease":true},{"tagName":"v2/b","isPrerelease":true},'
  printf '%s' '{"tagName":"2.0","isPrerelease":false},{"tagName":"1.0","isPrerelease":false}]' ;;
"api repos/a/b/contents/trial.toml?ref=3.0 "*) echo 'brings = "MOVED"'; echo 'later = 1' ;;
"api repos/a/b/contents/MOVED?ref=3.0 "*) echo three ;;
"api repos/a/b/contents/BRINGS?ref=v2%2Fb "*) echo two-b ;;
"api repos/a/b/contents/BRINGS?ref=2.0 "*) echo two ;;
*) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
esac
"#;
/// A stand-in for `cargo` that lays a program where cargo does. The program says its words.
const CARGO: &str = r#"#!/bin/sh
folder="target/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}debug"
mkdir -p "$folder"
printf '#!/bin/sh\necho "$@"\n' > "$folder/co-trial"
chmod +x "$folder/co-trial"
"#;
/// The action that builds and starts this program in a project's job.
const ACTION: &str = include_str!("../../../../trial/action.yml");
const SETTING: &str = r#"
brings = "tools/next.txt"
command = ["/bin/sh", "tools/try.sh", "one"]
refused = "Bring a version live first."
"#;

struct World {
    folder: TempDir,
}

impl World {
    /// The project with `setting`, whose versions v2/b and 2.0 hold the file `brings`, and 3.0 holds it at `moved`, as its own
    /// setting says.
    fn new(setting: &str, brings: &str, moved: &str) -> Outcome<World> {
        let world = World {
            folder: tempfile::tempdir()?,
        };
        fs::create_dir(world.at("tools"))?;
        fs::write(world.at("trial.toml"), setting)?;
        fs::write(
            world.at("gh"),
            GH.replace("BRINGS", brings).replace("MOVED", moved),
        )?;
        fs::set_permissions(world.at("gh"), fs::Permissions::from_mode(0o755))?;
        world.does("exit 0")?;
        Ok(world)
    }

    fn usual() -> Outcome<World> {
        World::new(SETTING, "tools/next.txt", "tools/moved.txt")
    }

    /// The project's command keeps its words, then does `does`.
    fn does(&self, does: &str) -> Outcome {
        Ok(fs::write(
            self.at("tools/try.sh"),
            format!("echo \"$@\" > ran\n{does}\n"),
        )?)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn project(&self) -> Result<Project, Refused> {
        let project = Project::at(self.folder.path())?;
        Ok(project.expect("it has a setting"))
    }

    /// GitHub, which is asked again at once.
    fn github(&self) -> GitHub {
        GitHub {
            program: self.at("gh"),
            pauses: vec![Duration::ZERO; 2],
            ..GitHub::of("a/b".to_owned())
        }
    }

    /// The versions that have no file.
    fn versions(&self) -> Result<Vec<String>, Refused> {
        self.project()?
            .versions(&self.github(), &self.at("versions"), &mut Vec::new())
    }

    fn tries(&self) -> Result<Tried, Refused> {
        self.project()?.tries(&self.at("versions"))
    }

    fn brought(&self) -> Outcome<BTreeMap<String, String>> {
        let mut brought = BTreeMap::new();
        for name in ["00/3.0", "01/v2/b", "02/2.0", "03/1.0"] {
            if let Ok(text) = fs::read_to_string(self.at("versions").join(name)) {
                brought.insert(name.to_owned(), text.trim().to_owned());
            }
        }
        Ok(brought)
    }

    /// How the program itself ends in this project, and what it prints.
    fn co_trial(&self, words: &[&str]) -> Outcome<(Option<i32>, String)> {
        let mut program = Command::new(env!("CARGO_BIN_EXE_co-trial"));
        program.args(words).current_dir(&self.folder);
        let done = program
            .env("PATH", self.folder.path())
            .env("GITHUB_REPOSITORY", "a/b")
            .output()?;
        Ok((done.status.code(), String::from_utf8(done.stdout)?))
    }
}

fn files(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect()
}

/// Breaks: stop at the first version; go on past the one that went live; ask 3.0 at this change's path alone; name a
/// pre-release as the one that went live.
#[test]
fn each_version_back_to_the_last_that_went_live_brings_its_file() -> Outcome {
    let world = World::usual()?;
    assert_eq!(world.versions()?, Vec::<String>::new());
    let all = files(&[("00/3.0", "three"), ("01/v2/b", "two-b"), ("02/2.0", "two")]);
    assert_eq!(world.brought()?, all);
    assert_eq!(fs::read_to_string(world.at("versions.live"))?, "2.0");
    Ok(())
}

/// Breaks: run it without them, or in the order of their names.
#[test]
fn the_projects_command_gets_the_files_after_its_own_words() -> Outcome {
    let world = World::usual()?;
    world.versions()?;
    assert_eq!(world.tries()?, Tried::Taken);
    let folder = fs::canonicalize(world.at("versions"))?;
    let named = ["00/3.0", "01/v2/b", "02/2.0"]
        .map(|name| folder.join(name).display().to_string());
    assert_eq!(
        fs::read_to_string(world.at("ran"))?,
        format!("one {}\n", named.join(" "))
    );
    Ok(())
}

/// Break: take any end of the command for a pass.
#[test]
fn a_command_that_fails_fails_the_change_and_says_what_to_do() -> Outcome {
    let world = World::usual()?;
    world.does("exit 3")?;
    world.versions()?;
    let said = "::error::A version that may serve would refuse this change. Bring a version live first.\n";
    assert_eq!(
        world.co_trial(&["try", "versions"])?,
        (Some(1), said.to_owned())
    );
    Ok(())
}

/// Breaks: name one project's file in the program; end at a version without the file, or pass over it without a word.
#[test]
fn a_version_without_the_file_is_named_and_the_others_are_fetched() -> Outcome {
    let setting = SETTING.replace("tools/next.txt", "other/answers.sh");
    let world = World::new(&setting, "other/answers.sh", "tools/moved.txt")?;
    world.versions()?;
    assert_eq!(
        world.brought()?.get("02/2.0").map(String::as_str),
        Some("two")
    );

    let world = World::new(&setting, "tools/next.txt", "tools/moved.txt")?;
    assert_eq!(world.versions()?, ["v2/b", "2.0"]);
    assert_eq!(world.brought()?, files(&[("00/3.0", "three")]));
    Ok(())
}

/// Break: run it on nothing.
#[test]
fn where_no_version_has_the_file_the_command_does_not_run() -> Outcome {
    let setting = SETTING.replace("tools/next.txt", "tools/new.txt");
    let world = World::new(&setting, "tools/next.txt", "tools/moved.txt")?;
    let gh = fs::read_to_string(world.at("gh"))?;
    fs::write(
        world.at("gh"),
        gh.replace("moved.txt?ref=3.0", "moved.txt?ref=0.9"),
    )?;
    assert_eq!(world.versions()?, ["3.0", "v2/b", "2.0"]);
    assert_eq!(world.tries()?, Tried::Nothing);
    assert!(!world.at("ran").exists());
    Ok(())
}

/// Break: ask GitHub before the setting is read.
#[test]
fn without_a_setting_nothing_is_asked_or_run() -> Outcome {
    let world = World::usual()?;
    fs::remove_file(world.at("trial.toml"))?;
    let said = "No trial.toml stands here: nothing is tried.\n".to_owned();
    for verb in ["versions", "try"] {
        assert_eq!(
            world.co_trial(&[verb, "versions"])?,
            (Some(0), said.clone())
        );
    }
    assert!(!world.at("gh.asked").exists() && !world.at("ran").exists());
    Ok(())
}

/// Break: take a folder that is not there for one without a version.
#[test]
fn a_try_without_the_step_before_it_fails() -> Outcome {
    let world = World::usual()?;
    let (code, said) = world.co_trial(&["try", "versions"])?;
    assert_eq!(code, Some(1));
    assert!(said.contains("the step `versions` comes first"), "{said}");
    assert!(!world.at("ran").exists());
    Ok(())
}

/// Break: build with the job's own `CARGO_BUILD_TARGET`.
#[test]
fn the_action_starts_what_it_built_in_a_job_that_builds_for_another_machine() -> Outcome {
    let world = World::usual()?;
    fs::create_dir(world.at("trial"))?;
    fs::write(world.at("cargo"), CARGO)?;
    fs::set_permissions(world.at("cargo"), fs::Permissions::from_mode(0o755))?;
    let steps: Vec<&str> = ACTION
        .lines()
        .map(|line| line.trim_start().trim_start_matches("run: "))
        .filter(|line| line.contains("cargo build") || line.contains("/debug/co-trial"))
        .collect();
    assert_eq!(steps.len(), 2, "{steps:?}");
    let mut said = String::new();
    for step in steps {
        let done = Command::new("/bin/sh")
            .args(["-ec", step])
            .current_dir(&world.folder)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", world.folder.path().display()),
            )
            .env("CARGO_BUILD_TARGET", "aarch64-unknown-linux-musl")
            .env("GITHUB_ACTION_PATH", world.at("trial"))
            .env("RUNNER_TEMP", "/runner")
            .env("DO", "try")
            .output()?;
        let wrong = String::from_utf8(done.stderr)?;
        assert!(done.status.success(), "{step}: {wrong}");
        said = String::from_utf8(done.stdout)?;
    }
    assert_eq!(said, "try /runner/versions\n");
    Ok(())
}

/// Break: take no answer for no version.
#[test]
fn github_is_asked_three_times_and_then_blamed() -> Outcome {
    let world = World::usual()?;
    fs::write(world.at("gh.silent"), "")?;
    let why = world.versions().expect_err("no answer").to_string();
    assert!(why.contains("no fault of this change"), "{why}");
    assert_eq!(fs::read_to_string(world.at("gh.asked"))?.lines().count(), 3);
    Ok(())
}

/// Break: ask without a deadline.
#[test]
fn a_call_that_github_never_answers_ends() -> Outcome {
    let world = World::usual()?;
    fs::write(world.at("gh.hangs"), "")?;
    let github = GitHub {
        deadline: Duration::from_millis(200),
        ..world.github()
    };
    let began = Instant::now();
    let ended =
        world
            .project()?
            .versions(&github, &world.at("versions"), &mut Vec::new());
    let why = ended.expect_err("no answer").to_string();
    assert!(why.contains("no fault of this change"), "{why}");
    assert!(began.elapsed() < Duration::from_secs(10));
    Ok(())
}

/// Break: pass over a key that nobody knows, a path out of the project, or a command without a word.
#[test]
fn a_setting_that_does_not_read_is_refused() -> Outcome {
    for setting in [
        format!("{SETTING}then = \"more\"\n"),
        SETTING.replace("tools/next.txt", "../next.txt"),
        SETTING.replace("tools/next.txt", "next.txt?ref=main"),
        SETTING.replace(r#"["/bin/sh", "tools/try.sh", "one"]"#, "[]"),
        SETTING.replace("brings = \"tools/next.txt\"", ""),
        "brings =".to_owned(),
    ] {
        let world = World::new(&setting, "tools/next.txt", "tools/moved.txt")?;
        let (code, said) = world.co_trial(&["versions", "versions"])?;
        assert_eq!(code, Some(1), "{setting}");
        assert!(said.starts_with("::error::trial.toml"), "{said}");
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(!Path::new(&world.at("versions")).exists());
    }
    Ok(())
}

/// GitHub takes one line for an annotation, and reads `%25`, `%0D` and `%0A` in it as the signs they stand for.
#[test]
fn an_annotation_holds_every_line_of_its_reason() -> Outcome {
    let world = World::new("brings =", "tools/next.txt", "tools/moved.txt")?;
    let why = world.project().expect_err("no value").to_string();
    assert!(why.trim_end().contains('\n'), "{why}");
    let (_, said) = world.co_trial(&["try", "versions"])?;
    assert_eq!(
        said,
        format!("::error::{}\n", why.trim_end().replace('\n', "%0A"))
    );

    let then = r#""Of 100%:\r\nbring a version live.""#;
    let setting = SETTING.replace("\"Bring a version live first.\"", then);
    let world = World::new(&setting, "tools/next.txt", "tools/moved.txt")?;
    world.does("exit 3")?;
    world.versions()?;
    let (_, said) = world.co_trial(&["try", "versions"])?;
    assert!(
        said.ends_with("Of 100%25:%0D%0Abring a version live.\n"),
        "{said}"
    );
    Ok(())
}
