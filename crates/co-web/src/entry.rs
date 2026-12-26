//! Who gets in at the owner's page: it is asked as its owner, a stranger and the open internet would ask, without a
//! cookie, so the owner gets the door and none of the data.

use std::{
    fmt,
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::net::UnixStream,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Deadline as _,
    Env,
    Way,
    daemon::Route as _,
};
use co_page::merges::MergeTitlesRoute;
use co_shown::{
    ProxyHeaders,
    Site,
};

use crate::{
    served::PageSocket,
    server::ANSWERS,
};

const STRANGER: &str = "a-stranger";
const IN: u16 = 200;
const REFUSED: u16 = 403;
/// How long a whole answer may take.
const DEADLINE: Duration = Duration::from_secs(10);
/// How much longer `curl` has to say that none came.
const SLACK: Duration = Duration::from_secs(2);
/// More than a status line.
const MOST: usize = 64;

/// One request, and the status it has to get.
struct Entry {
    who: &'static str,
    wanted: u16,
    path: String,
    headers: Vec<(String, String)>,
}

impl Entry {
    fn of(who: &'static str, wanted: u16, headers: &[(&str, &str)]) -> Entry {
        let owned =
            |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        Entry {
            who,
            wanted,
            path: "/".to_owned(),
            headers: headers.iter().map(owned).collect(),
        }
    }

    /// Where some of the owner's data lies.
    fn data_path() -> String {
        format!("{ANSWERS}{}", MergeTitlesRoute::NAME)
    }

    /// Itself with what it got.
    fn tried(&self, got: Result<u16, String>) -> Tried {
        Tried {
            who: self.who,
            wanted: self.wanted,
            got,
        }
    }

    /// What the proxy could hand on to the socket of `way`; none where the page has no address there.
    fn by(way: Way, site: &Site, proxy: &ProxyHeaders) -> Vec<Entry> {
        match way {
            Way::Inside => Entry::inside(site, proxy).into(),
            Way::Internet => {
                let hosts = site.hosts();
                let host = hosts
                    .at(way)
                    .map(|host| Entry::over_the_internet(host, site, proxy));
                host.map(Vec::from).unwrap_or_default()
            }
        }
    }

    /// Without a cookie nobody there is signed in, whatever the request says. The way in itself stands open to all.
    fn over_the_internet(host: &str, site: &Site, proxy: &ProxyHeaders) -> [Entry; 3] {
        let (asked, outside) = ((&*proxy.asked, host), (&*proxy.outside, "?1"));
        let data = |who, headers: &[(&str, &str)]| Entry {
            path: Entry::data_path(),
            ..Entry::of(who, REFUSED, headers)
        };
        [
            data("the owner's data, over the internet", &[asked, outside]),
            data(
                "the owner's data, for one who wrote the owner's login, over the internet",
                &[asked, outside, (&proxy.login, &site.owner)],
            ),
            Entry::of(
                "another address that leads here, over the internet",
                REFUSED,
                &[(&proxy.asked, STRANGER), outside],
            ),
        ]
    }

    /// What it could hand on from the owner's own network.
    fn inside(site: &Site, proxy: &ProxyHeaders) -> [Entry; 6] {
        let (asked, login) =
            ((&*proxy.asked, &*site.host), (&*proxy.login, &*site.owner));
        [
            Entry::of("the owner", IN, &[asked, login]),
            Entry {
                path: Entry::data_path(),
                ..Entry::of(
                    "the owner's data, for a browser not let in",
                    REFUSED,
                    &[asked, login],
                )
            },
            Entry::of("a request without a login", REFUSED, &[asked]),
            Entry::of("another login", REFUSED, &[asked, (&proxy.login, STRANGER)]),
            Entry::of(
                "the owner's login from the open internet",
                REFUSED,
                &[asked, login, (&proxy.outside, "?1")],
            ),
            Entry::of(
                "another address that leads here",
                REFUSED,
                &[(&proxy.asked, STRANGER), login],
            ),
        ]
    }

    /// What a sender on this machine, whom the proxy knows as the owner, could write itself: the proxy's own words win.
    fn at_the_address(proxy: &ProxyHeaders) -> [Entry; 4] {
        [
            Entry::of("the owner, through the proxy", IN, &[]),
            Entry::of(
                "the owner, who wrote another login",
                IN,
                &[(&proxy.login, STRANGER)],
            ),
            Entry::of(
                "the owner, who wrote another address",
                IN,
                &[(&proxy.asked, STRANGER)],
            ),
            Entry::of(
                "the owner, who wrote the internet's mark",
                IN,
                &[(&proxy.outside, "?1")],
            ),
        ]
    }

    /// Its headers, a line each, with a `Host` where it names none.
    fn lines(&self) -> String {
        let own = self
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("host"));
        let host = if own { "" } else { "Host: localhost\r\n" };
        let lines = self
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"));
        lines.fold(host.to_owned(), |all, line| all + &line)
    }
}

/// What one who asked for the page got.
#[derive(Debug, PartialEq, Eq)]
pub struct Tried {
    who: &'static str,
    wanted: u16,
    got: Result<u16, String>,
}

impl Tried {
    /// Whether they got what they have to.
    pub fn is_right(&self) -> bool {
        self.got == Ok(self.wanted)
    }
}

impl fmt::Display for Tried {
    /// `ok     the owner: 200`; without a login in it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let begins = if self.is_right() { "ok   " } else { "WRONG" };
        write!(f, "{begins}  {}: ", self.who)?;
        match &self.got {
            Ok(status) => write!(f, "{status}"),
            Err(why) => write!(f, "no answer ({why})"),
        }
    }
}

impl PageSocket {
    /// What each who could come by `proxy` to `site` gets here, at the socket of `way`.
    pub fn entries(&self, way: Way, site: &Site, proxy: &ProxyHeaders) -> Vec<Tried> {
        let entries = Entry::by(way, site, proxy);
        let tried = |entry: &Entry| {
            entry.tried(self.status(entry).map_err(|error| error.to_string()))
        };
        entries.iter().map(tried).collect()
    }

    /// The status that `entry` gets.
    fn status(&self, entry: &Entry) -> io::Result<u16> {
        let mut stream = UnixStream::connect(&self.0)?;
        let until = Instant::now() + DEADLINE;
        stream.set_write_timeout(Some(DEADLINE))?;
        let (path, headers) = (&entry.path, entry.lines());
        write!(
            stream,
            "GET {path} HTTP/1.1\r\n{headers}Connection: close\r\n\r\n"
        )?;
        // The first line has the status, and all of it has to come before the deadline.
        let (mut answer, mut part) = (Vec::new(), [0; MOST]);
        while answer.len() < MOST && !answer.contains(&b'\n') {
            stream
                .set_read_timeout(Some(until.left().ok_or(io::ErrorKind::TimedOut)?))?;
            match stream.read(&mut part)? {
                0 => break,
                read => answer.extend(part.iter().take(read)),
            }
        }
        let answer = String::from_utf8_lossy(&answer);
        let status = answer
            .split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok());
        status.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "it is no answer of a page")
        })
    }
}

/// The address of the page in the owner's own network, which its proxy serves.
pub struct PageAddress<'a> {
    /// Where it stands.
    pub site: &'a Site,
    /// The proxy's headers.
    pub proxy: &'a ProxyHeaders,
    /// What runs `curl`.
    pub runner: &'a dyn CommandRunner,
}

impl PageAddress<'_> {
    /// What the owner gets there, whatever a program of theirs writes into the proxy's headers.
    pub fn entries(&self) -> Vec<Tried> {
        let entries = Entry::at_the_address(self.proxy);
        entries
            .iter()
            .map(|entry| entry.tried(self.status(entry)))
            .collect()
    }

    /// The status that `entry` gets.
    fn status(&self, entry: &Entry) -> Result<u16, String> {
        let url = self.site.host.origin() + &entry.path;
        let seconds = DEADLINE.as_secs().to_string();
        // `-q` first, or curl reads the account's own settings.
        let curl = [
            "/usr/bin/curl",
            "-q",
            "--silent",
            "--show-error",
            "--proto",
            "=http,https",
            "--noproxy",
            "*",
            "--max-time",
            &seconds,
            "--output",
            "/dev/null",
            "--write-out",
            "%{http_code}",
        ];
        let headers = entry.headers.iter().flat_map(|(name, value)| {
            ["--header".to_owned(), format!("{name}: {value}")]
        });
        let argv = curl
            .into_iter()
            .map(str::to_owned)
            .chain(headers)
            .chain([url]);
        let command = Command::new(argv, DEADLINE + SLACK).env(Env::default());
        let done = self.runner.run(&command).and_then(|done| done.checked());
        let done = done.map_err(|error| error.to_string())?;
        let status = String::from_utf8_lossy(&done.stdout);
        status
            .trim()
            .parse()
            .map_err(|_| format!("curl said {status:?}"))
    }
}
