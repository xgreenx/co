//! The tokens of a text, as the API counts them for whoever signed in.

use std::{
    error::Error,
    fs,
    path::Path,
    time::Duration,
};

use co_command::count::{
    CountCall,
    TextRequest,
    Uncounted,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    System,
};

/// A curl that holds its settings to those of a signed-in claude, and answers with `code` and a count.
struct Api {
    code: i32,
}

impl CommandRunner for Api {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        assert_eq!(command.argv(), ["the-curl", "-q", "--config", "-"]);
        // `cat` in curl's place gives back what that would read.
        let cat = command.clone().with_argv(["/bin/cat".to_owned()]);
        let config =
            String::from_utf8(System::default().run(&cat)?.stdout).expect("a text");
        for line in [
            "header = \"authorization: Bearer placeholder\"",
            "proxy = \"http://127.0.0.1:8080\"",
            "cacert = \"/home/ada/ca.pem\"",
        ] {
            assert!(config.lines().any(|set| set == line), "{line}: {config}");
        }
        let body = config
            .lines()
            .find_map(|line| line.strip_prefix("data-binary = \"@")?.strip_suffix('"'))
            .expect("a body");
        assert_eq!(
            fs::read_to_string(body).expect("the body's file"),
            r#"{"model":"a-model","messages":[{"role":"user","content":"fn main() {}"}]}"#
        );
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(self.code),
            signal: None,
            stdout: br#"{"input_tokens":9}"#.to_vec(),
            stderr: b"no way there".to_vec(),
        })
    }
}

/// Breaks: go past the proxy that puts the token in; take a refusal for a count; or ask without a sign-in.
#[test]
fn a_text_is_counted_by_the_sign_in_of_a_claude() -> Result<(), Box<dyn Error>> {
    let env = Env([
        ("CLAUDE_CODE_OAUTH_TOKEN", "placeholder"),
        ("HTTPS_PROXY", "http://127.0.0.1:8080"),
        ("NODE_EXTRA_CA_CERTS", "/home/ada/ca.pem"),
    ]
    .map(|(name, value)| (name.into(), value.into()))
    .into_iter()
    .collect());
    let folder = tempfile::tempdir()?;
    let count = |env: &Env, code: i32| {
        CountCall::as_claude(env, Path::new("the-curl"), Duration::from_secs(1))?.count(
            &TextRequest::of("a-model", "fn main() {}"),
            folder.path(),
            &Api { code },
        )
    };
    assert_eq!(count(&env, 0)?, 9);
    let refused = count(&env, 22).err().map(|why| why.to_string());
    assert_eq!(refused.as_deref(), Some("no way there"));
    let nobody = count(&Env::default(), 0);
    assert!(matches!(nobody, Err(Uncounted::NoSignIn)), "{nobody:?}");
    Ok(())
}
