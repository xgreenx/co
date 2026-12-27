//! The connection Slack pushes its events through: a WebSocket that this machine opens, so no port opens here.

use std::{
    io::{
        self,
        ErrorKind,
    },
    net::{
        TcpStream,
        ToSocketAddrs as _,
    },
    time::Duration,
};

use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;
use tungstenite::{
    Bytes,
    Error,
    HandshakeError,
    Message,
    WebSocket,
    client::IntoClientRequest as _,
    client_tls_with_config,
    http::Uri,
    protocol::WebSocketConfig,
    stream::MaybeTlsStream,
};

use crate::{
    book::Noted,
    call::{
        Slack,
        SlackCallError,
        SlackHost,
        SlackSelf,
    },
    event::{
        Heard,
        Ignored,
    },
};

/// How long Slack has to take a connection.
const CONNECT: Duration = Duration::from_secs(15);
/// The most bytes of one event.
const LONGEST: usize = 1024 * 1024;

/// An open connection.
pub struct Connection {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    /// Whether the other end was asked if it is there and has not answered yet.
    asked: bool,
}

/// What came through it.
#[derive(Debug)]
pub enum Pushed {
    /// Something that happened. Slack sends it again until it is acknowledged.
    Event(Delivery),
    /// Slack ends this connection shortly and expects a new one.
    Refresh,
}

/// An event with the name Slack wants back.
#[derive(Debug)]
pub struct Delivery {
    envelope: String,
    payload: Option<Box<RawValue>>,
}

impl Delivery {
    /// The message in it, to the application that is `own`.
    pub fn heard(&self, own: &SlackSelf) -> Result<Heard, Ignored> {
        let payload = self.payload.as_deref().ok_or(Ignored::Other)?;
        Heard::of(payload.get(), own)
    }
}

/// Why a connection does not open, or ended.
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    /// Slack gave no address.
    #[error(transparent)]
    Call(#[from] SlackCallError),
    /// The address leads elsewhere, or has no TLS.
    #[error("Slack named an address for the connection that is not its own")]
    Address,
    /// The machine at the address was not reached.
    #[error("the connection to Slack does not open: {0}")]
    Closed(#[source] io::Error),
    /// It broke, or was refused.
    #[error("the connection to Slack broke: {0}")]
    Broke(#[source] Box<Error>),
    /// Nothing came for a while, not even an answer to a ping.
    #[error("the connection to Slack is dead")]
    Dead,
    /// Slack ended it.
    #[error("Slack ended the connection")]
    Ended,
    /// The application may open none: its settings in Slack say so.
    #[error("Socket Mode is switched off in the application's settings in Slack")]
    Off,
}

impl From<Error> for ConnectionError {
    fn from(error: Error) -> ConnectionError {
        match error {
            Error::ConnectionClosed | Error::AlreadyClosed => ConnectionError::Ended,
            error => ConnectionError::Broke(Box::new(error)),
        }
    }
}

/// A frame of Slack's. One with an envelope is acknowledged, of whatever type it is.
#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    kind: String,
    reason: Option<String>,
    envelope_id: Option<String>,
    payload: Option<Box<RawValue>>,
}

#[derive(Serialize)]
struct Acknowledged<'a> {
    envelope_id: &'a str,
}

impl SlackHost {
    /// The machine and port of a connection's address, where it is this host's own.
    fn of_connection(self, address: &str) -> Option<(String, u16)> {
        let uri: Uri = address.parse().ok()?;
        let host = uri.host()?;
        // A name before an `@` would be sent along.
        if uri.authority()?.as_str().contains('@') {
            return None;
        }
        let own = match self {
            SlackHost::Slack => {
                uri.scheme_str() == Some("wss")
                    && host.ends_with(".slack.com")
                    && uri.port_u16().is_none()
            }
            #[cfg(feature = "test-helpers")]
            SlackHost::Loopback(port) => {
                uri.scheme_str() == Some("ws")
                    && host == "127.0.0.1"
                    && uri.port_u16() == Some(port)
            }
        };
        own.then(|| (host.to_owned(), uri.port_u16().unwrap_or(443)))
    }
}

impl Slack {
    /// A new connection. After `quiet` without a word from Slack it is asked whether it is there, and after `quiet`
    /// without an answer the connection is dead.
    pub fn connect(&self, quiet: Duration) -> Result<Connection, ConnectionError> {
        let address = self.connection()?;
        let machine = self
            .host()
            .of_connection(&address)
            .ok_or(ConnectionError::Address)?;
        let mut last = io::Error::from(ErrorKind::NotFound);
        for at in machine.to_socket_addrs().map_err(ConnectionError::Closed)? {
            match TcpStream::connect_timeout(&at, CONNECT) {
                Ok(stream) => return Connection::over(stream, &address, quiet),
                Err(error) => last = error,
            }
        }
        Err(ConnectionError::Closed(last))
    }
}

impl Connection {
    fn over(
        stream: TcpStream,
        address: &str,
        quiet: Duration,
    ) -> Result<Connection, ConnectionError> {
        stream
            .set_read_timeout(Some(quiet))
            .and_then(|()| stream.set_write_timeout(Some(CONNECT)))
            .map_err(ConnectionError::Closed)?;
        let request = address.into_client_request()?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(LONGEST))
            .max_frame_size(Some(LONGEST));
        match client_tls_with_config(request, stream, Some(config), None) {
            Ok((socket, _)) => Ok(Connection {
                socket,
                asked: false,
            }),
            Err(HandshakeError::Failure(error)) => Err(error.into()),
            Err(HandshakeError::Interrupted(_)) => Err(ConnectionError::Dead),
        }
    }

    /// The next thing Slack pushes. It waits as long as Slack is there.
    pub fn pushed(&mut self) -> Result<Pushed, ConnectionError> {
        loop {
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(Error::Io(error)) if error.kind() == ErrorKind::Interrupted => {
                    continue
                }
                Err(Error::Io(error))
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut
                    ) =>
                {
                    if self.asked {
                        return Err(ConnectionError::Dead);
                    }
                    self.asked = true;
                    self.socket.send(Message::Ping(Bytes::new()))?;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            self.asked = false;
            match message {
                Message::Text(text) => {
                    if let Some(pushed) = Pushed::of(&text)? {
                        return Ok(pushed);
                    }
                }
                Message::Close(_) => return Err(ConnectionError::Ended),
                Message::Ping(_)
                | Message::Pong(_)
                | Message::Binary(_)
                | Message::Frame(_) => {}
            }
        }
    }

    /// Tells Slack that `delivery` arrived, once what it holds is written down: Slack sends it no more.
    pub fn acknowledge(
        &mut self,
        delivery: &Delivery,
        _noted: Noted,
    ) -> Result<(), ConnectionError> {
        let acknowledged = Acknowledged {
            envelope_id: &delivery.envelope,
        };
        let text = serde_json::to_string(&acknowledged)
            .map_err(|error| Error::Io(error.into()))?;
        Ok(self.socket.send(Message::text(text))?)
    }
}

impl Pushed {
    /// What the frame `text` pushes; none for a greeting, or for a frame that does not read.
    fn of(text: &str) -> Result<Option<Pushed>, ConnectionError> {
        let frame: Frame = match serde_json::from_str(text) {
            Ok(frame) => frame,
            Err(error) => {
                tracing::warn!(%error, "slack: a frame does not read");
                return Ok(None);
            }
        };
        if let Some(envelope) = frame.envelope_id {
            let payload = frame.payload.filter(|_| frame.kind == "events_api");
            return Ok(Some(Pushed::Event(Delivery { envelope, payload })));
        }
        match (frame.kind.as_str(), frame.reason.as_deref()) {
            ("disconnect", Some("link_disabled")) => Err(ConnectionError::Off),
            ("disconnect", _) => Ok(Some(Pushed::Refresh)),
            _ => Ok(None),
        }
    }
}
