//! `kimi web --json --port <port>` as the usage read runs it, for tests: it listens on loopback `port`, or the next
//! free one as Kimi does, prints its ready line with a bearer token made for this run, and answers one request for
//! `/api/v1/oauth/usage` with `$HOME/usage.json`, or 401 when the request names another token or route. `$HOME/origin`
//! moves it: `next` takes the port given as busy; `all` names every interface.

use std::{
    env,
    fs,
    io::{
        BufRead,
        BufReader,
        Write,
    },
    net::{
        Ipv4Addr,
        TcpListener,
    },
    path::PathBuf,
    process,
};

use serde::Serialize;

const ROUTE: &str = "/api/v1/oauth/usage";

/// The line `kimi web --json` prints once it listens.
#[derive(Serialize)]
struct Ready {
    origin: String,
    token: String,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let port = match args.as_slice() {
        [web, json, flag, port]
            if web == "web" && json == "--json" && flag == "--port" =>
        {
            port.parse::<u16>().expect("a port")
        }
        _ => panic!("the fake kimi serves `web --json --port <port>`, not {args:?}"),
    };
    let home = PathBuf::from(env::var_os("HOME").expect("HOME"));
    let moved = fs::read_to_string(home.join("origin")).unwrap_or_default();
    let (host, port) = match moved.trim() {
        "next" => ("127.0.0.1", port.saturating_add(1)),
        "all" => ("0.0.0.0", port),
        _ => ("127.0.0.1", port),
    };
    let listener = (port..=u16::MAX)
        .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
        .expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    let token = format!("token-{}", process::id());
    let ready = Ready {
        origin: format!("http://{host}:{port}"),
        token: token.clone(),
    };
    println!("{}", serde_json::to_string(&ready).expect("the ready line"));
    let (stream, _) = listener.accept().expect("a request");
    let mut reader = BufReader::new(stream);
    let head: Vec<String> = (&mut reader)
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let asked = head
        .first()
        .is_some_and(|line| line.starts_with(&format!("GET {ROUTE} ")))
        && head
            .iter()
            .any(|line| *line == format!("Authorization: Bearer {token}"));
    let answer = match asked {
        true => {
            let body =
                fs::read_to_string(home.join("usage.json")).expect("the usage answer");
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        }
        false => "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_owned(),
    };
    reader
        .get_mut()
        .write_all(answer.as_bytes())
        .expect("the answer");
}
