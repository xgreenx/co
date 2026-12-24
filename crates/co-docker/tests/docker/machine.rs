//! The calls of `colima` and `docker`.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Mutex;

use co_core::{Command, CommandRunner, Done, Home, RunError};
use co_docker::{Docker, DockerRules, Machine, MachineError, MountPath};
use tempfile::TempDir;

/// A computer that writes down each call and answers all with one text.
#[derive(Default)]
struct Calls {
    said: String,
    argv: Mutex<Vec<String>>,
}

impl CommandRunner for Calls {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.argv.lock().expect("the calls").push(command.argv().join(" "));
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: self.said.clone().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// A home whose machine's own file is `text`.
fn home(text: &str) -> (TempDir, Home) {
    let folder = tempfile::tempdir().expect("a folder");
    let own = folder.path().join(".colima/default");
    fs::create_dir_all(&own).expect("the machine's folder");
    fs::write(own.join("colima.yaml"), text).expect("its file");
    let home = Home::at(folder.path());
    (folder, home)
}

fn rules(mounts: &str) -> DockerRules {
    let text = format!("cores = 4\nmemory_gib = 8\nlongest = \"30m\"\nremind = \"5m\"\ngrace = \"5m\"\n{mounts}");
    toml::from_str(&text).expect("the rules")
}

/// Breaks: leave the cores, the memory or the folders to the machine's own file; or name no folder where the settings
/// name none, and it sees the whole home.
#[test]
fn a_start_names_the_cores_the_memory_and_each_folder() {
    let (folder, home) = home("cpu: 6\nmemory: 16\nmounts: []\nprovision: []\n");
    let calls = Calls::default();
    let machine = Machine {
        runner: &calls,
        home: &home,
    };
    machine.start(&rules("")).expect("a start");
    let mounts = "[[mounts]]\npath = \"work/ada\"\nwritable = true\n[[mounts]]\npath = \"data\"\n";
    machine.start(&rules(mounts)).expect("a start");
    let root = folder.path().display();
    let start = "colima start --profile default --template=false --cpus 4 --memory 8";
    assert_eq!(
        *calls.argv.lock().expect("the calls"),
        [
            format!("{start} --mount none"),
            format!("{start} --mount {root}/work/ada:w --mount {root}/data"),
        ]
    );
}

/// Breaks: start from the machine's own file without a look at what it runs; or miss what the file takes from another
/// place in it.
#[test]
fn a_machine_whose_own_file_names_commands_is_not_started() {
    for text in [
        "provision:\n  - mode: system\n    script: touch /tmp/x\n",
        "{\"provision\": [{mode: user, script: id}]}",
        "provision: yes\n",
        "x: &a {provision: [{mode: system, script: id}]}\n<<: *a\n",
    ] {
        let (_folder, home) = home(text);
        let calls = Calls::default();
        let machine = Machine {
            runner: &calls,
            home: &home,
        };
        let refused = machine.start(&rules(""));
        assert!(
            matches!(refused, Err(MachineError::Provision(_) | MachineError::Merged(_))),
            "{text}: {refused:?}"
        );
        assert!(calls.argv.lock().expect("the calls").is_empty());
    }
}

/// Break: look for a file alone, and one behind a link that leads nowhere yet is missed.
#[test]
fn a_file_that_lima_adds_to_every_start_stops_it() {
    for name in ["override.yaml", "default.yaml"] {
        let (folder, home) = home("");
        let calls = Calls::default();
        let machine = Machine {
            runner: &calls,
            home: &home,
        };
        let added = folder.path().join(".colima/_lima/_config");
        fs::create_dir_all(&added).expect("lima's settings");
        symlink("nowhere", added.join(name)).expect("a link");
        let refused = machine.start(&rules(""));
        assert!(matches!(refused, Err(MachineError::Added(_))), "{name}: {refused:?}");
        assert!(calls.argv.lock().expect("the calls").is_empty());
    }
}

/// Break: take the home itself, or a folder outside it, for one the containers may see.
#[test]
fn a_mount_is_a_folder_below_the_home() {
    for path in ["", ".", "/", "/etc", "..", "work/../..", "work:/etc", "work,/etc"] {
        assert!(MountPath::try_from(PathBuf::from(path)).is_err(), "{path:?}");
    }
}

/// Break: ask after the one machine co starts alone, or take a machine that is half off for off.
#[test]
fn every_machine_that_is_not_off_runs() {
    let (_folder, home) = home("");
    let calls = Calls {
        said: "{\"name\":\"default\",\"status\":\"Stopped\"}\n{\"name\":\"other\",\"status\":\"Running\",\"cpus\":2}\n\
               {\"name\":\"third\",\"status\":\"Broken\"}\n"
            .to_owned(),
        ..Calls::default()
    };
    let machine = Machine {
        runner: &calls,
        home: &home,
    };
    assert_eq!(machine.running().expect("the machines"), ["other", "third"]);
}

/// Break: ask the Docker that the account's context names.
#[test]
fn docker_is_asked_at_the_machine_s_own_socket() {
    let (folder, home) = home("");
    let calls = Calls::default();
    let machine = Machine {
        runner: &calls,
        home: &home,
    };
    assert_eq!(Docker::of_machine(&machine).running().expect("the containers").len(), 0);
    let socket = folder.path().join(".colima/default/docker.sock");
    assert_eq!(
        *calls.argv.lock().expect("the calls"),
        [format!(
            "docker --config /var/empty --host unix://{} ps --quiet --no-trunc",
            socket.display()
        )]
    );
}
