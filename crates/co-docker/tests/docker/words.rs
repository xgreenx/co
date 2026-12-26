//! Docker's own words: which options take a value, what a container may mount, and whose name and labels it gets.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
};

use co_docker::{
    DockerRules,
    DockerWords,
    Ground,
    Labels,
    RunOptions,
    Starter,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// Lines of what docker prints for `docker run --help`, each kind of them.
const HELP: &str = "\
Usage:  docker run [OPTIONS] IMAGE [COMMAND] [ARG...]

Options:
      --add-host list                    Add a custom host-to-IP mapping
                                         (host:ip)
  -d, --detach                           Run container in background and
                                         print container ID
  -e, --env list                         Set environment variables
      --help                             Print usage
  -i, --interactive                      Keep STDIN open even if not attached
      --ip ip                            IPv4 address (e.g., 172.30.100.104)
      --mount mount                      Attach a filesystem mount to the
                                         container
      --name string                      Assign a name to the container
      --rm                               Automatically remove the
                                         container when it exits
      --security-opt list                Security Options
  -t, --tty                              Allocate a pseudo-TTY
      --use-api-socket                   Bind mount Docker API socket and
                                         required auth
  -v, --volume list                      Bind mount a volume
  -w, --workdir string                   Working directory inside the container
";

fn words(line: &str) -> DockerWords {
    DockerWords(line.split_whitespace().map(str::to_owned).collect())
}

/// A home whose containers see `work`, and read `data`.
struct Yard {
    home: TempDir,
    rules: DockerRules,
}

impl Yard {
    fn open() -> Result<Yard, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        for folder in ["work/shop", "data", "private"] {
            fs::create_dir_all(home.path().join(folder))?;
        }
        symlink(home.path().join("private"), home.path().join("work/linked"))?;
        let rules = "cores = 2\nmemory_gib = 2\nlongest = \"30m\"\nremind = \"5m\"\ngrace = \"5m\"\n\
                     [[mounts]]\npath = \"work\"\nwritable = true\n[[mounts]]\npath = \"data\"\n";
        Ok(Yard {
            home,
            rules: toml::from_str(rules)?,
        })
    }

    /// Why no container may start by `line`, typed in `work/shop`, where `@` is the home; none where one may.
    fn refuses(&self, line: &str) -> Option<String> {
        let ground = Ground {
            rules: &self.rules,
            home: self.home.path(),
            folder: &self.home.path().join("work/shop"),
        };
        let line = line.replace('@', &self.home.path().display().to_string());
        let refused = words(&line).mounts(&RunOptions::of(HELP), &ground);
        refused.err().map(|why| why.to_string())
    }
}

/// Breaks: read the image's own words as docker's options; take the value of an option for the image, or the word after
/// one without a value for its value; read one spelling of a mount alone.
#[test]
fn a_mount_is_read_in_each_spelling_and_only_before_the_image() -> Outcome {
    let yard = Yard::open()?;
    for line in [
        "run -v @/private:/x postgres",
        "container create --volume @/private:/x postgres",
        "run --volume=@/private:/x postgres",
        "run -itv @/private:/x postgres",
        "run -v@/private:/x postgres",
        "run --rm -e A=b -w /x -v @/private:/x postgres",
        "run --mount type=bind,source=@/private,target=/x postgres",
        "run --mount=target=/x,src=@/private,type=bind postgres",
        "run -v ../../private:/x postgres",
        "run -v ../linked:/x postgres",
    ] {
        let why = yard.refuses(line).ok_or(line)?;
        assert!(
            why.ends_with("They see ~/work, ~/data (read only)"),
            "{line}: {why}"
        );
    }
    for line in [
        "run -v @/work/shop:/x postgres",
        "run -v .:/x -v @/data:/y:ro postgres",
        "run -v shop:/x -v /anonymous postgres",
        "run --mount type=volume,source=shop,target=/x postgres",
        "run --rm postgres tar -v @/private:/x",
        "run --rm -- postgres -v @/private:/x",
        "run --security-opt -v postgres @/private:/x",
        "ps -v @/private:/x",
    ] {
        assert_eq!(yard.refuses(line), None, "{line}");
    }
    Ok(())
}

/// Break: look at the folder alone, not at whether containers may write there.
#[test]
fn a_folder_that_containers_only_read_is_mounted_to_be_read() -> Outcome {
    let yard = Yard::open()?;
    for line in [
        "run -v @/data:/x postgres",
        "run -v @/data:/x:z postgres",
        "run --mount type=bind,src=@/data,dst=/x,readonly=false postgres",
    ] {
        let why = yard.refuses(line).ok_or(line)?;
        assert!(why.contains("mount it with `ro`"), "{line}: {why}");
    }
    for line in [
        "run -v @/data:/x:z,ro postgres",
        "run --mount type=bind,src=@/data,dst=/x,readonly postgres",
    ] {
        assert_eq!(yard.refuses(line), None, "{line}");
    }
    Ok(())
}

/// Break: let a container have the socket by either way.
#[test]
fn no_container_gets_docker_s_own_socket() -> Outcome {
    let yard = Yard::open()?;
    for line in [
        "run -v /var/run/docker.sock:/var/run/docker.sock postgres",
        "run --use-api-socket postgres",
    ] {
        let why = yard.refuses(line).ok_or(line)?;
        assert!(why.contains("Docker's own socket"), "{line}: {why}");
    }
    assert_eq!(yard.refuses("run --use-api-socket=false postgres"), None);
    Ok(())
}

/// Breaks: look at the first option alone, or take a command's own option for docker's.
#[test]
fn an_option_that_leads_to_another_docker_is_refused() {
    for line in [
        "--context yard ps",
        "-H tcp://yard ps",
        "-Htcp://yard ps",
        "--host=tcp://yard run postgres",
        "--log-level debug --config /x ps",
    ] {
        assert!(words(line).here().is_err(), "{line}");
    }
    for line in [
        "--version",
        "-D ps",
        "build -c 4 .",
        "compose --context x up",
        "-l debug ps",
    ] {
        assert!(words(line).here().is_ok(), "{line}");
    }
}

/// Breaks: put them behind the image, or before the command; or add them to a command that starts nothing.
#[test]
fn a_container_gets_the_name_and_the_labels_of_its_starter_first() {
    let labels = Labels {
        test_of: "shop.test-of".to_owned(),
        keep: "shop.keep".to_owned(),
        member: Some("shop.member".to_owned()),
    };
    let ada = |task: Option<&str>| Starter {
        member: "ada".to_owned(),
        task: task.map(str::to_owned),
        start: "101500-7".to_owned(),
    };
    let whose =
        "--name ada-T-0001-101500-7 --label shop.test-of=T-0001 --label shop.member=ada";
    for (typed, given) in [
        (
            "run --name db postgres",
            format!("run {whose} --name db postgres"),
        ),
        (
            "container create postgres",
            format!("container create {whose} postgres"),
        ),
        (
            "-l debug run postgres",
            format!("-l debug run {whose} postgres"),
        ),
        ("ps -a", "ps -a".to_owned()),
        ("exec db run", "exec db run".to_owned()),
        ("compose run web", "compose run web".to_owned()),
    ] {
        assert_eq!(
            words(typed).of_member(&ada(Some("T-0001")), Some(&labels)),
            words(&given),
            "{typed}"
        );
    }
    let without_task = words("run postgres").of_member(&ada(None), Some(&labels));
    assert_eq!(
        without_task,
        words("run --name ada-101500-7 --label shop.member=ada postgres")
    );
    let without_labels = words("run postgres").of_member(&ada(Some("T-0001")), None);
    assert_eq!(
        without_labels,
        words("run --name ada-T-0001-101500-7 postgres")
    );
}
