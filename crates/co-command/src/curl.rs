//! A call of curl that hands it its settings on standard input: `ps` shows the arguments and the environment of a program to
//! every other one of its user.

use std::{
    fmt,
    iter,
    path::Path,
    time::Duration,
};

use co_core::Command;

/// One call. It reads no `~/.curlrc`, whose `verbose` or `trace` would write a key out, and which could send the call
/// elsewhere; it prints no progress, and an error in words. It can't be printed, as a setting may hold a key.
pub struct CurlCall {
    program: String,
    url: String,
    /// The settings that stand for themselves.
    flags: Vec<&'static str>,
    /// How long the call may take.
    most: Duration,
    /// The lines of all others, in the order they were given.
    settings: Vec<String>,
}

impl CurlCall {
    /// A call of `url` by the `curl` on PATH, given up on after `most`.
    pub fn to(url: &str, most: Duration) -> CurlCall {
        CurlCall {
            program: "curl".to_owned(),
            url: url.to_owned(),
            flags: vec!["silent", "show-error"],
            most,
            settings: Vec::new(),
        }
    }

    /// The same by the curl at `program`.
    pub fn by(self, program: &Path) -> CurlCall {
        CurlCall {
            program: program.to_string_lossy().into_owned(),
            ..self
        }
    }

    /// The same with the setting `name`, which takes no value.
    pub fn flag(mut self, name: &'static str) -> CurlCall {
        self.flags.push(name);
        self
    }

    /// The same with `name` set to the text `value`.
    pub fn text(mut self, name: &str, value: &str) -> CurlCall {
        self.settings
            .push(format!("{name} = {}", CurlQuoted(value)));
        self
    }

    /// The same with `name` set to the number `value`.
    pub fn number(mut self, name: &str, value: u64) -> CurlCall {
        self.settings.push(format!("{name} = {value}"));
        self
    }

    /// Its command, in which curl has `ends` past the call's own limit to end by itself.
    pub fn command(&self, ends: Duration) -> Command<'static> {
        // -q counts only where it stands first.
        let argv = [&self.program, "-q", "--config", "-"].map(str::to_owned);
        Command::new(argv, self.most.saturating_add(ends))
            .input(self.lines().join("\n") + "\n")
    }

    /// What curl reads.
    fn lines(&self) -> Vec<String> {
        let url = format!("url = {}", CurlQuoted(&self.url));
        let flags = self.flags.iter().map(|&flag| flag.to_owned());
        let most = format!("max-time = {}", self.most.as_secs());
        let settings = self.settings.iter().cloned();
        iter::once(url)
            .chain(flags)
            .chain([most])
            .chain(settings)
            .collect()
    }
}

/// A value in curl's config syntax: in double quotes, its backslashes, quotes and line ends escaped. A bare line end would
/// begin a setting of its own.
struct CurlQuoted<'a>(&'a str);

impl fmt::Display for CurlQuoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let quoted = [('"', "\\\""), ('\n', "\\n"), ('\r', "\\r")]
            .into_iter()
            .fold(self.0.replace('\\', "\\\\"), |text, (of, by)| {
                text.replace(of, by)
            });
        write!(f, "\"{quoted}\"")
    }
}
