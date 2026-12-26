//! The one way in which curl is called with its settings on standard input.

use std::{
    path::Path,
    time::Duration,
};

use co_command::curl::CurlCall;
use co_core::Command;

/// Breaks: name a setting among the arguments, which every program of the user reads; put `-q` behind another word, and
/// `~/.curlrc` is read; end the process before curl's own limit; or leave a quote, a backslash or a line's end of a
/// value as it is.
#[test]
fn curl_reads_every_setting_on_standard_input() {
    let call = CurlCall::to("https://a.example/b", Duration::from_secs(20))
        .flag("fail")
        .text("header", r#"Key: "a\b""#)
        .text("data", "one\r\noutput = /tmp/x")
        .number("max-filesize", 7);
    let asked = concat!(
        "url = \"https://a.example/b\"\n",
        "silent\nshow-error\nfail\nmax-time = 20\n",
        r#"header = "Key: \"a\\b\"""#,
        "\n",
        r#"data = "one\r\noutput = /tmp/x""#,
        "\nmax-filesize = 7\n",
    );
    let expected = |program: &str| {
        let argv = [program, "-q", "--config", "-"].map(str::to_owned);
        Command::new(argv, Duration::from_secs(25)).input(asked)
    };
    let ends = Duration::from_secs(5);
    assert_eq!(call.command(ends), expected("curl"));
    let own = call.by(Path::new("/usr/bin/curl"));
    assert_eq!(own.command(ends), expected("/usr/bin/curl"));
}
