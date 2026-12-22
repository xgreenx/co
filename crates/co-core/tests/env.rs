//! A child's environment as this process holds it, a value that is not UTF-8 included.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::process::Command as Spawn;
use std::time::Duration;
use std::{env, fs};

use co_core::{Command, CommandRunner, Env, System};
use co_fixtures::Program as _;

const NAME: &str = "CO_ENV_NOT_UTF8";
const VALUE: &[u8] = b"caf\xe9";

/// A variable that is not UTF-8 reaches a child byte for byte: this binary runs [`inherited_by_the_child`] with the variable set. Break: build
/// `Env::current` from `std::env::vars()`, and it panics.
#[test]
fn a_variable_that_is_not_utf8_reaches_the_child_unchanged() {
    let status = Spawn::new(std::env::current_exe().expect("this test binary"))
        .args(["inherited_by_the_child", "--exact", "--ignored"])
        .env(NAME, OsStr::from_bytes(VALUE))
        .status()
        .expect("the test binary runs");
    assert!(status.success(), "{status}");
}

/// The half [`a_variable_that_is_not_utf8_reaches_the_child_unchanged`] runs with the variable set.
#[test]
#[ignore = "its parent test runs it with the variable set"]
fn inherited_by_the_child() {
    let env = Env::current();
    assert_eq!(env.0.get(OsStr::new(NAME)).map(|v| v.as_bytes()), Some(VALUE));
    let argv = ["/usr/bin/printenv", NAME].map(String::from);
    let done = System::default()
        .run(&Command::new(argv, Duration::from_secs(10)).env(env))
        .expect("printenv runs");
    assert_eq!(done.stdout, [VALUE, b"\n"].concat());
}

/// The PATH for co's own gh and git keeps an empty entry wherever it stands. Break: write a separator only after a non-empty kept entry, and `:/usr/bin` loses its
/// leading one.
#[test]
fn an_empty_path_entry_survives_in_every_place() {
    for path in [":/usr/bin", "/usr/bin:", "/bin::/usr/bin"] {
        let env = Env(BTreeMap::from([(OsString::from("PATH"), OsString::from(path))])).real();
        assert_eq!(env.0.get(OsStr::new("PATH")), Some(&OsString::from(path)));
    }
}

/// A company shim is no gh: its folder leaves the PATH of the gh co runs itself, and the search goes on to the program
/// behind it. Break: taking any program of that name.
#[test]
fn a_company_shim_is_never_the_real_tool() {
    let dir = tempfile::tempdir().expect("a folder");
    let [shims, bin] = ["shims", "bin"].map(|name| dir.path().join(name));
    for (folder, text) in [(&shims, "#!/bin/sh\n# co shim\nexit 1\n"), (&bin, "#!/bin/sh\n")] {
        fs::create_dir(folder).expect("a folder");
        folder.join("gh").script(text).expect("a program");
    }
    let path = env::join_paths([&shims, &bin]).expect("a PATH");
    let env = Env(BTreeMap::from([(OsString::from("PATH"), path)]));

    assert_eq!(env.which_real("gh", dir.path()), Some(bin.join("gh")));
    assert_eq!(env.real().0.get(OsStr::new("PATH")), Some(&bin.into_os_string()));
}

#[test]
fn a_gh_on_its_own_login_gets_no_token_of_the_callers() {
    let named = |names: &[&str]| Env(names.iter().map(|name| (name.into(), "x".into())).collect());
    let env = named(&["GH_TOKEN", "GITHUB_TOKEN", "GH_HOST", "PATH"]);
    assert_eq!(env.without_tokens(), named(&["GH_HOST", "PATH"]));
}
