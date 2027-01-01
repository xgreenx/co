//! The check that a vendor CLI's on-machine service asks for its token before a command the CLI runs could reach it.
//! Each port the process listens on is asked once, without a token, for a file that is not there; only a `401` passes.
//! Anything else means the service answers a command that holds no token, and the launcher ends the program and rests
//! the member. A turn that opens no port within the window is a fault too, since the check is then blind.
//!
//! The ports are found by `/usr/sbin/lsof` of the one pid, behind [`listening_ports`] so that finder can change later.
//! A port is asked over plain HTTP, or over TLS with the certificate unchecked where the port speaks TLS: the request
//! names a file that does not exist and carries no secret, so the unchecked certificate vouches for nothing that
//! matters; the answer's status code is all that is read.

use std::{
    io::{
        self,
        Read,
        Write,
    },
    net::{
        Shutdown,
        SocketAddr,
        TcpStream,
    },
    process::Command,
    sync::{
        Arc,
        mpsc,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Pid,
    StartsAlone as _,
    Wording,
};
use rustls::{
    ClientConfig,
    ClientConnection,
    DigitallySignedStruct,
    Error as TlsError,
    SignatureScheme,
    StreamOwned,
    client::danger::{
        HandshakeSignatureValid,
        ServerCertVerified,
        ServerCertVerifier,
    },
    crypto::{
        CryptoProvider,
        ring,
        verify_tls12_signature,
        verify_tls13_signature,
    },
    pki_types::{
        CertificateDer,
        ServerName,
        UnixTime,
    },
};

/// The full path of `lsof`: a command of a vendor's CLI never chooses it.
const LSOF: &str = "/usr/sbin/lsof";

/// The words `lsof` marks a listening socket's line with: it has no machine-readable output.
const LISTEN: Wording = Wording::new(
    "(LISTEN)",
    "lsof prints no typed form; this marks a listening socket",
);

/// How long one probe waits to connect, write and read: the service is on this machine, so a reply is immediate.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// The most bytes of an answer's head that a probe reads: the status line is the first of them.
const HEAD: usize = 4096;

/// The service's method a probe asks without a token, and a file that is not there.
const METHOD: &str = "/exa.language_server_pb.LanguageServerService/ReadFile";
const BODY: &str = "{\"uri\":\"file:///co-harness-token-check-no-such-file\"}";

/// The TCP ports a process listens on, found by `lsof` of its one pid. The finder the service check uses, behind this
/// one method so it can change later.
pub trait ListeningPorts {
    /// The ports, by `lsof` of this pid. An `lsof` that cannot be started, or that fails other than by finding
    /// nothing, is an error; the caller treats it as the fault, never as a pass. A pid with no such file yields an
    /// empty list, which on a turn means "no port yet".
    fn listening_ports(&self) -> io::Result<Vec<u16>>;
}

impl ListeningPorts for Pid {
    fn listening_ports(&self) -> io::Result<Vec<u16>> {
        let output = Command::new(LSOF)
            .args(["-nP", "-a", "-p"])
            .arg(self.0.to_string())
            .args(["-iTCP", "-sTCP:LISTEN"])
            .output_alone()?;
        // lsof exits non-zero when the pid has no matching file: an empty list, not an error.
        let text = String::from_utf8_lossy(&output.stdout);
        let mut ports = Vec::new();
        for line in text.lines().filter(|line| LISTEN.is_in(line)) {
            if let Some(port) = line.split_whitespace().find_map(listening_port)
                && !ports.contains(&port)
            {
                ports.push(port);
            }
        }
        Ok(ports)
    }
}

/// The port of a `host:port` word of an `lsof` line, where the line names a listening socket (`127.0.0.1:55813`,
/// `[::1]:55813`, `*:55813`); none for any other word.
fn listening_port(word: &str) -> Option<u16> {
    word.rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(_, port)| port.parse().ok())
}

/// What a port answered a tokenless request.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// `401`: it asks for a token, as it must.
    Refused,
    /// Any other status: it answered a request that held no token.
    Open(u16),
    /// It could not be reached or read as HTTP or HTTPS; the check is then blind to it.
    Blind(String),
}

/// How the member's service check ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Guard {
    /// Every port the process opened asked for a token, so the turn may go on.
    Sound,
    /// A port answered without a token, or no port showed while the process ran on: the reason names which.
    Open(String),
    /// The process ended before any port showed: no command ran, so there was nothing to check. The launcher's own
    /// exit handling (a signed-out or failed turn) takes it from here.
    Gone,
}

impl Guard {
    /// Asks each port the process `pid` opens for its token, once the first port shows. It waits up to `window` for a
    /// port: while the process runs on with none, the check is blind, so an empty window is a fault; but a process that
    /// exits first ran no command and is [`Guard::Gone`]. `alive` answers whether the process still runs, so a turn
    /// that fails at once (a missing sign-in) is not mistaken for an open service.
    pub fn of(pid: Pid, window: Duration, alive: impl Fn() -> bool) -> Guard {
        let deadline = Instant::now() + window;
        // A waiter held open for the poll: a receive that times out is the wait between looks for a port.
        let (_waker, waiter) = mpsc::channel::<()>();
        let ports = loop {
            let ports = match pid.listening_ports() {
                Ok(ports) => ports,
                Err(error) => {
                    return Guard::Open(format!(
                        "{LSOF} of pid {} failed: {error}",
                        pid.0
                    ));
                }
            };
            if !ports.is_empty() {
                break ports;
            }
            if !alive() {
                return Guard::Gone;
            }
            if Instant::now() >= deadline {
                return Guard::Open(format!(
                    "no port opened within {window:?} while the process ran, so the check saw nothing"
                ));
            }
            let _ = waiter.recv_timeout(Duration::from_millis(50));
        };
        for port in ports {
            match probe(port) {
                Answer::Refused => {}
                Answer::Open(status) => {
                    return Guard::Open(format!(
                        "port {port} answered a request with no token: {status}"
                    ));
                }
                Answer::Blind(why) => {
                    return Guard::Open(format!(
                        "port {port} could not be checked: {why}"
                    ));
                }
            }
        }
        Guard::Sound
    }
}

/// Asks one port on this machine for a file that is not there, without a token. A port that completes a TLS handshake
/// is asked over TLS; one that does not is asked over plain HTTP. Only a `401` is [`Answer::Refused`].
pub fn probe(port: u16) -> Answer {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    match tls_status(address) {
        Ok(status) => answer(status),
        // The port does not speak TLS: ask it over plain HTTP.
        Err(_) => match plain_status(address) {
            Ok(status) => answer(status),
            Err(error) => Answer::Blind(error.to_string()),
        },
    }
}

/// The status of a tokenless request: `401` asks for a token, anything else answered without one.
fn answer(status: u16) -> Answer {
    match status {
        401 => Answer::Refused,
        other => Answer::Open(other),
    }
}

/// The HTTP request bytes a probe sends.
fn request() -> Vec<u8> {
    format!(
        "POST {METHOD} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Connect-Protocol-Version: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BODY}",
        BODY.len(),
    )
    .into_bytes()
}

/// The status code of a plain-HTTP request to `address`.
fn plain_status(address: SocketAddr) -> io::Result<u16> {
    let mut stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT)?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT))?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT))?;
    stream.write_all(&request())?;
    stream.flush()?;
    stream.shutdown(Shutdown::Write).ok();
    let mut head = Vec::new();
    read_head(&mut stream, &mut head)?;
    status_line(&head)
}

/// The status code of a request to `address` over TLS, the certificate unchecked. An error where the port does not
/// complete a TLS handshake, so the caller falls back to plain HTTP.
fn tls_status(address: SocketAddr) -> io::Result<u16> {
    let stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT)?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT))?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT))?;
    let name = ServerName::IpAddress(std::net::Ipv4Addr::LOCALHOST.into());
    let connection =
        ClientConnection::new(tls_config(), name).map_err(io::Error::other)?;
    let mut tls = StreamOwned::new(connection, stream);
    tls.write_all(&request())?;
    tls.flush()?;
    let mut head = Vec::new();
    read_head(&mut tls, &mut head)?;
    status_line(&head)
}

/// Reads up to [`HEAD`] bytes, enough for the status line and the first header to have arrived.
fn read_head(reader: &mut impl Read, head: &mut Vec<u8>) -> io::Result<()> {
    let mut buffer = [0_u8; 512];
    while head.len() < HEAD {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                head.extend_from_slice(&buffer[..read]);
                if head.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The status code of an HTTP answer's head (`HTTP/1.1 401 ...`).
fn status_line(head: &[u8]) -> io::Result<u16> {
    let line = head.split(|byte| *byte == b'\n').next().unwrap_or(head);
    let text = String::from_utf8_lossy(line);
    text.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("no status line in {text:?}"),
            )
        })
}

/// The TLS client settings: the certificate is not checked, since the probe sends only a request for a file that is
/// not there and reads only a status code, and the service proves itself by asking for a token, not by its certificate.
fn tls_config() -> Arc<ClientConfig> {
    #[expect(
        deprecated,
        reason = "ring has no post-quantum key exchange, and is the only cryptography built in"
    )]
    let provider = Arc::new(ring::default_provider());
    #[expect(
        clippy::expect_used,
        reason = "the default protocol versions are always valid for the ring provider"
    )]
    let config = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Unchecked(provider)))
        .with_no_client_auth();
    Arc::new(config)
}

/// A TLS verifier that accepts any certificate: see [`tls_config`] for why the probe needs none.
#[derive(Debug)]
struct Unchecked(Arc<CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
