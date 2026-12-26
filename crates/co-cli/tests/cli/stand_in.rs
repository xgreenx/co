//! A stand-in for the daemon: it listens at the socket of a store under a home and answers each request as its test says.

use std::{
    fs,
    io::{
        BufRead,
        BufReader,
        Write,
    },
    os::unix::net::UnixListener,
    path::Path,
    thread,
};

use co_core::{
    Home,
    daemon::{
        Reply,
        Request,
        StoreId,
    },
};
use serde::{
    Serialize,
    de::DeserializeOwned,
};

/// What the stand-in answers one request: a reply line.
#[derive(Clone)]
pub(crate) struct Answer(String);

impl Answer {
    /// The route's answer.
    pub(crate) fn of(answer: &impl Serialize) -> Answer {
        Answer::line(&Reply::Answer(answer))
    }

    /// The daemon's refusal, for the reason `why`.
    pub(crate) fn refused(why: &str) -> Answer {
        Answer::line(&Reply::<()>::Refused(why.to_owned()))
    }

    fn line(reply: &Reply<impl Serialize>) -> Answer {
        Answer(serde_json::to_string(reply).expect("a reply") + "\n")
    }
}

/// Where the stand-in listens.
pub(crate) struct StandIn<'a> {
    /// The home it runs under, short enough for a socket's path.
    pub(crate) home: &'a Path,
    /// The store's root.
    pub(crate) tasks: &'a Path,
}

impl StandIn<'_> {
    /// Listens before it returns, and answers each request with what `reply` says of it for as long as the test runs.
    pub(crate) fn serve<A: DeserializeOwned>(
        &self,
        mut reply: impl FnMut(Request<A>) -> Answer + Send + 'static,
    ) {
        let id = StoreId::of(self.tasks).expect("the store's id");
        let path = Home::at(self.home).daemon_socket(&id);
        fs::create_dir_all(path.parent().expect("a folder"))
            .expect("the socket's folder");
        let listener = UnixListener::bind(&path).expect("the socket binds");
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut line = String::new();
                // A command that ends before it asks leaves an empty line.
                if BufReader::new(&stream).read_line(&mut line).is_err()
                    || line.is_empty()
                {
                    continue;
                }
                // A route its test has no word for is refused, as an older daemon refuses it.
                let Answer(answer) = match serde_json::from_str(&line) {
                    Ok(request) => reply(request),
                    Err(why) => Answer::refused(&why.to_string()),
                };
                (&stream).write_all(answer.as_bytes()).ok();
            }
        });
    }
}
