//! The server of the owner's page, asked over its socket as a proxy asks it.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread;

use co_web::Server;
use regex::Regex;
use tempfile::TempDir;

/// A server on a socket of its own, until the test ends.
struct Page {
    socket: PathBuf,
    _folder: TempDir,
}

/// What the server answered.
struct Answered {
    status: String,
    headers: BTreeMap<String, String>,
    body: String,
}

impl Page {
    fn open() -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let socket = folder.path().join("page.sock");
        let listener = UnixListener::bind(&socket).expect("the socket binds");
        thread::spawn(move || Server::default().serve(&listener));
        Page {
            socket,
            _folder: folder,
        }
    }

    /// The answer to `request`, sent as it stands.
    fn send(&self, request: &str) -> Answered {
        let mut stream = UnixStream::connect(&self.socket).expect("a connection");
        stream.write_all(request.as_bytes()).expect("the request is sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("the answer is text");
        let (head, body) = answer.split_once("\r\n\r\n").expect("a whole head");
        let mut lines = head.lines();
        let status = lines.next().expect("a status line").to_owned();
        let headers = lines.filter_map(|line| line.split_once(": "));
        Answered {
            status,
            headers: headers
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            body: body.to_owned(),
        }
    }

    fn get(&self, path: &str) -> Answered {
        self.send(&format!("GET {path} HTTP/1.1\r\nHost: page\r\n\r\n"))
    }
}

/// The path `named` stands for in the file at `from`: a browser resolves both kinds, `/look.css` and `../dom.js`.
fn resolved(from: &str, named: &str) -> String {
    let mut folders: Vec<&str> = match named.starts_with('/') {
        true => Vec::new(),
        false => from.split('/').collect(),
    };
    folders.pop();
    for part in named.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                folders.pop();
            }
            part => folders.push(part),
        }
    }
    let path = folders.into_iter().filter(|part| !part.is_empty());
    path.fold(String::new(), |path, part| path + "/" + part)
}

/// Break: name the folder `map` in `APART` of `build.rs`, and a browser gets 404 for its files.
#[test]
fn every_file_the_page_loads_is_served_as_what_it_is() {
    let page = Page::open();
    let names = Regex::new(
        r#"(?m)<(?:link|script)[^>]*\s(?:href|src)="([^"]+)"|^(?:import|export|\})[^'"\n]*'(\.[^']+)'|import\('([^']+)'\)"#,
    )
    .expect("a pattern");
    let mut left = vec!["/".to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(path) = left.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let file = page.get(&path);
        assert_eq!(file.status, "HTTP/1.1 200 OK", "{path}");
        let kind = match path.rsplit_once('.') {
            None => "text/html; charset=utf-8",
            Some((_, "css")) => "text/css; charset=utf-8",
            Some((_, "js")) => "text/javascript; charset=utf-8",
            Some(_) => panic!("{path} is of a kind this test does not know"),
        };
        assert_eq!(file.headers["Content-Type"], kind, "{path}");
        assert_eq!(file.headers["Content-Length"], file.body.len().to_string(), "{path}");
        for name in names.captures_iter(&file.body) {
            let name = name.iter().skip(1).flatten().next().expect("one of the names");
            left.push(resolved(&path, name.as_str()));
        }
    }
    // The page names its scripts and its styles, and a script names one in a folder.
    for path in ["/look.css", "/main.js", "/dom.js", "/map/map.js"] {
        assert!(seen.contains(path), "{path} was not reached: {seen:?}");
    }
}

/// Break: look a path up on the disk, or decode it, and the repository's other files are read through the page.
#[test]
fn nothing_else_is_served() {
    let page = Page::open();
    for path in [
        "/index.html",
        "/package.json",
        "/answers.d.ts",
        "/tests/open.ts",
        "/../Cargo.toml",
        "/shapes/../look.css",
        "/%6cook.css",
        "//look.css",
        "/look.css/",
        "/answers/page.tasks",
        "*",
    ] {
        let answer = page.get(path);
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            ("HTTP/1.1 404 Not Found", ""),
            "{path}"
        );
    }
    for method in ["POST", "HEAD", "get"] {
        let answer = page.send(&format!("{method} / HTTP/1.1\r\n\r\n"));
        assert_eq!(answer.status, "HTTP/1.1 404 Not Found", "{method}");
    }
    assert_eq!(page.get("/look.css?v=2").status, "HTTP/1.1 200 OK");
}

/// Break: leave the bytes past a head unread, and what a proxy takes for one request holds two.
#[test]
fn a_request_with_a_body_is_refused() {
    let page = Page::open();
    for request in [
        "GET / HTTP/1.1\r\nContent-Length: 2\r\n\r\nhi",
        "GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET / HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n",
        "no request\r\n\r\n",
    ] {
        assert_eq!(page.send(request).status, "HTTP/1.1 400 Bad Request", "{request:?}");
    }
}

/// Break: send the headers with the files alone, and a refusal can be framed or cached.
#[test]
fn every_answer_says_that_it_stands_in_no_frame_and_stays_in_no_cache() {
    let page = Page::open();
    let start = page.get("/");
    let meta = Regex::new(r#"http-equiv="Content-Security-Policy" content="([^"]+)""#).expect("a pattern");
    let own = meta.captures(&start.body).and_then(|found| found.get(1));
    let policy = format!(
        "{}; frame-ancestors 'none'",
        own.expect("the page's own policy").as_str()
    );
    for answer in [start, page.get("/none"), page.send("no request\r\n\r\n")] {
        assert_eq!(answer.headers["Content-Security-Policy"], policy);
        assert_eq!(answer.headers["Cache-Control"], "no-store");
        assert_eq!(answer.headers["X-Content-Type-Options"], "nosniff");
        assert_eq!(answer.headers["Cross-Origin-Resource-Policy"], "same-origin");
        assert_eq!(answer.headers["Referrer-Policy"], "no-referrer");
    }
}
