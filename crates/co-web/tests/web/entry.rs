//! Who gets in at the page, asked of the server itself and of an address that a double of `curl` answers.

use std::{
    io::{
        BufRead as _,
        BufReader,
        Write as _,
    },
    os::unix::net::UnixListener,
    sync::Mutex,
    thread,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    Way,
};
use co_shown::{
    ProxyHeaders,
    Site,
};
use co_web::{
    PageAddress,
    PageSocket,
    Tried,
};

use super::{
    Company,
    Page,
    web_page::Laid,
};

/// The proxy's headers, spelt as [`Page::site`] reads them.
fn proxy() -> ProxyHeaders {
    let Site {
        asked,
        login,
        outside,
        ..
    } = Page::site();
    ProxyHeaders {
        asked,
        login,
        outside,
    }
}

/// What each gets by `way` of a server whose settings are `served`.
fn entries(way: Way, served: Site) -> Vec<Tried> {
    let page = Page::at(
        served,
        way,
        Some(Laid::small().read().expect("a page")),
        Company::default(),
        None,
    );
    PageSocket(page.socket).entries(way, &Page::site(), &proxy())
}

fn wrong(tried: &[Tried]) -> Vec<String> {
    let wrong = tried.iter().filter(|one| !one.is_right());
    wrong.map(ToString::to_string).collect()
}

/// Break: ask by the names of the settings, and no wrong name shows.
#[test]
fn only_the_owner_gets_in_and_a_header_spelt_wrongly_shows() {
    let tried = entries(Way::Inside, Page::site());
    assert_eq!((tried.len(), wrong(&tried)), (6, Vec::new()));
    assert_eq!(tried[0].to_string(), "ok     the owner: 200");
    let owner = Page::site().owner.to_string();
    assert!(tried.iter().all(|one| !one.to_string().contains(&owner)));

    let misspelt = Site {
        outside: "Proxy-Outsider".parse().expect("a header"),
        ..Page::site()
    };
    assert_eq!(
        wrong(&entries(Way::Inside, misspelt)),
        ["WRONG  the owner's login from the open internet: 200"]
    );
    let of_the_socket = Site {
        asked: "Host".parse().expect("a header"),
        ..Page::site()
    };
    assert_eq!(
        wrong(&entries(Way::Inside, of_the_socket)),
        ["WRONG  the owner: 403"]
    );
}

/// Over the internet nobody gets the data without signing in. A page without an address there is not asked. Break: ask
/// the page itself, which opens to all, in place of its data.
#[test]
fn nobody_gets_the_data_over_the_internet() {
    let tried = entries(Way::Internet, Page::site());
    assert_eq!((tried.len(), wrong(&tried)), (3, Vec::new()));

    let site = Site {
        sign_in: None,
        ..Page::site()
    };
    let nowhere = PageSocket("page-internet.sock".into());
    assert!(nowhere.entries(Way::Internet, &site, &proxy()).is_empty());
}

/// Break: leave the path of the data, or a stranger, out of what is asked.
#[test]
fn a_page_that_lets_everybody_in_is_wrong_for_all_but_the_owner() {
    let (all, paths) = Way::Inside.on_an_open_page(6);
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(
        all[0],
        "WRONG  the owner's data, for a browser not let in: 200"
    );
    assert_eq!(paths[1], "GET /answers/page.merge_titles HTTP/1.1");

    let (all, paths) = Way::Internet.on_an_open_page(3);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all[0], "WRONG  the owner's data, over the internet: 200");
    assert_eq!(paths[0], "GET /answers/page.merge_titles HTTP/1.1");
}

/// A way to a page.
trait OnAnOpenPage {
    /// What is wrong by it of a page that lets everybody in, and the first line of each of the `requests` it got.
    fn on_an_open_page(self, requests: usize) -> (Vec<String>, Vec<String>);
}

impl OnAnOpenPage for Way {
    fn on_an_open_page(self, requests: usize) -> (Vec<String>, Vec<String>) {
        let folder = tempfile::tempdir().expect("a folder");
        let socket = folder.path().join("page.sock");
        let listener = UnixListener::bind(&socket).expect("a socket");
        let server = thread::spawn(move || {
            let mut paths = Vec::new();
            for stream in listener.incoming().take(requests) {
                let mut stream = stream.expect("a caller");
                let lines = BufReader::new(&stream)
                    .lines()
                    .map(|line| line.expect("a line"));
                let head: Vec<String> =
                    lines.take_while(|line| !line.is_empty()).collect();
                paths.push(head[0].clone());
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .expect("an answer");
            }
            paths
        });
        let wrong = wrong(&PageSocket(socket).entries(self, &Page::site(), &proxy()));
        (wrong, server.join().expect("the server"))
    }
}

/// Break: take a page that does not answer for one that refuses.
#[test]
fn a_page_that_does_not_answer_is_wrong_for_all() {
    let folder = tempfile::tempdir().expect("a folder");
    let tried = PageSocket(folder.path().join("page.sock")).entries(
        Way::Inside,
        &Page::site(),
        &proxy(),
    );
    let wrong = wrong(&tried);
    assert_eq!(wrong.len(), 6);
    assert!(
        wrong[0].starts_with("WRONG  the owner: no answer ("),
        "{wrong:?}"
    );
}

/// `curl` as the proxy answers it: `status` for each call, or an exit of 7 without one.
struct Curl {
    status: Option<&'static str>,
    ran: Mutex<Vec<Vec<String>>>,
}

impl CommandRunner for Curl {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.ran
            .lock()
            .expect("the calls")
            .push(command.argv().to_vec());
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(if self.status.is_some() { 0 } else { 7 }),
            signal: None,
            stdout: self.status.unwrap_or("000").into(),
            stderr: b"no connection".to_vec(),
        })
    }
}

/// Breaks, each in turn: write no header of the proxy's; take a `curl` that failed for an answer.
#[test]
fn the_address_lets_the_owner_in_whatever_a_program_writes() {
    let curl = |status| Curl {
        status,
        ran: Mutex::default(),
    };
    let (site, proxy) = (Page::site(), proxy());
    let ask = |runner: &Curl| {
        let (site, proxy) = (&site, &proxy);
        PageAddress {
            site,
            proxy,
            runner,
        }
        .entries()
    };
    let through = curl(Some("200"));
    let tried = ask(&through);
    assert_eq!((tried.len(), wrong(&tried)), (4, Vec::new()));
    let ran = through.ran.lock().expect("the calls");
    let wrote: Vec<Option<&str>> = ran
        .iter()
        .map(|argv| {
            argv.iter()
                .map(String::as_str)
                .skip_while(|word| *word != "--header")
                .nth(1)
        })
        .collect();
    assert_eq!(
        wrote,
        [
            None,
            Some("Proxy-Login: a-stranger"),
            Some("Proxy-Host: a-stranger"),
            Some("Proxy-Outside: ?1")
        ]
    );
    let url = "https://page.test/";
    assert!(
        ran.iter()
            .all(|argv| argv.last().is_some_and(|last| last == url))
    );

    assert_eq!(wrong(&ask(&curl(Some("403")))).len(), 4);
    let gone = wrong(&ask(&curl(None)));
    assert!(
        gone[0].contains("no answer (") && gone[0].contains("no connection"),
        "{gone:?}"
    );
}
