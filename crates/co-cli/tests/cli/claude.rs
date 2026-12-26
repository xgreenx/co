//! `co claude` on the binary, an `sh` script standing in for Claude Code.

use std::{
    error::Error,
    process::Command,
};

use co_fixtures::Program as _;

/// The arguments go on as they are, a flag and a text with spaces too, and claude's own exit code comes back. The
/// settings' variables stand in for the caller's. Break: leave the variables out; let co read claude's flags.
#[test]
fn claude_starts_with_its_arguments_and_the_settings_variables()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    home.path()
        .join("claude")
        .script("#!/bin/sh\nprintf '%s|' \"$@\"\necho \"$HTTPS_PROXY|$NODE_EXTRA_CA_CERTS|$CALLER\"\nexit 7\n")?;
    let co = |path: &str| {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["claude", "-p", "--model", "a-model", "two words"])
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", path)
            .env("HTTPS_PROXY", "http://other:1")
            .env("CALLER", "its own")
            .output()
    };

    let run = co(&format!("{}:/bin", home.path().display()))?;
    let ca = home.path().join(".proxy/ca.pem");
    assert_eq!(
        String::from_utf8(run.stdout)?,
        format!(
            "-p|--model|a-model|two words|http://127.0.0.1:8080|{}|its own\n",
            ca.display()
        )
    );
    assert_eq!(run.status.code(), Some(7));

    let run = co("/nowhere")?;
    assert!(!run.status.success());
    let said = String::from_utf8(run.stderr)?;
    assert!(said.contains("co claude: claude: "), "{said}");
    Ok(())
}
