//! The launcher's check that a vendor CLI's on-machine service refuses a call that carries no token. Every port the
//! running CLI listens on is asked once, without a token, by the path and headers its settings give; only a refusal
//! (`401`) passes. Any other answer, or none, ends the member. The path, body, headers and how many ports to expect
//! all come from the settings, so this code names no service of its own.
//!
//! The ports are found by `/usr/sbin/lsof` of the one pid, behind [`ServiceCheck`] so the finder and the probe can be
//! driven in a test. A port is asked over plain HTTP, or over TLS with the certificate unchecked where the port
//! speaks TLS: the request carries no secret and reads only a status code, so the unchecked certificate vouches for
//! nothing that matters.

use std::{
    io::{
        self,
        Read,
        Write,
    },
    net::{
        SocketAddr,
        TcpStream,
    },
    process::Command,
    sync::Arc,
    thread,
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

/// The status an asked service gives when it wants a token, as it must.
const REFUSES: u16 = 401;

/// The TCP ports a process listens on, found by `lsof` of its one pid. The finder the service check uses, behind this
/// one method so it can change later.
pub trait ListeningPorts {
    /// The ports, by `lsof` of this pid. An `lsof` that cannot be started, or fails other than by finding nothing, is
    /// an error; the caller treats it as the fault, never as a pass. A pid with no such file yields an empty list.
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

/// The port of a `host:port` word of an `lsof` line; none for any other word.
fn listening_port(word: &str) -> Option<u16> {
    word.rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(_, port)| port.parse().ok())
}

/// What a port answered a tokenless request.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// It wants a token, as it must.
    Refused,
    /// Any other status: it answered a request that held no token.
    Open(u16),
    /// It could not be reached or read as HTTP or HTTPS; the check is then blind to it.
    Blind(String),
}

/// The tokenless request a probe sends, every part from the settings: the path, the body, and the extra headers. The
/// code adds only the framing a bare HTTP request needs, so it names nothing of the service.
pub struct Ask<'a> {
    /// The path asked.
    pub path: &'a str,
    /// The request body.
    pub body: &'a str,
    /// The headers the settings add, each a name and a value.
    pub headers: &'a [(String, String)],
}

/// Finds a running CLI's service ports and asks one without a token. Behind this so the launcher's check can be
/// driven in a test; on this machine it is [`Lsof`].
pub trait ServiceCheck: Send + Sync {
    /// The TCP ports `pid` listens on.
    fn ports(&self, pid: Pid) -> io::Result<Vec<u16>>;
    /// Asks one of them for `ask` with no token.
    fn probe(&self, port: u16, ask: &Ask<'_>) -> Answer;
}

/// The check as it runs on this machine: the ports by `lsof`, each asked over the loopback.
#[derive(Debug)]
pub struct Lsof;

impl ServiceCheck for Lsof {
    fn ports(&self, pid: Pid) -> io::Result<Vec<u16>> {
        pid.listening_ports()
    }

    fn probe(&self, port: u16, ask: &Ask<'_>) -> Answer {
        probe(port, ask)
    }
}

/// How the member's service check ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Guard {
    /// Every port the process opened wanted a token, so the turn may go on.
    Sound,
    /// A port answered without a token, too few or too many ports showed, or the finder failed: the reason says which.
    Open(String),
    /// The process ended before its ports showed: no command ran, so there was nothing to check. The launcher's own
    /// exit handling takes it from here.
    Gone,
}

impl Guard {
    /// Asks each of a process's ports for its token. It waits up to `window` for the declared `expected` number of
    /// ports to open, since a service opens them a moment apart; fewer than that while the process runs on is a fault,
    /// and a process that exits first ran no command and is [`Guard::Gone`]. After the last is asked it looks once
    /// more, and is sound only if the ports it sees are exactly those it asked: any other set, or a finder that fails,
    /// is a fault, so a port a later release adds or swaps in goes not unasked. `ports` lists the process's ports,
    /// `alive` says whether it still runs, and `probe` asks one port.
    pub fn of(
        expected: usize,
        window: Duration,
        ports: impl Fn() -> io::Result<Vec<u16>>,
        alive: impl Fn() -> bool,
        probe: impl Fn(u16) -> Answer,
    ) -> Guard {
        let deadline = Instant::now() + window;
        let open = loop {
            let open = match ports() {
                Ok(open) => open,
                Err(error) => {
                    return Guard::Open(format!("the port finder failed: {error}"))
                }
            };
            if open.len() >= expected {
                break open;
            }
            if !alive() {
                return Guard::Gone;
            }
            if Instant::now() >= deadline {
                return Guard::Open(format!(
                    "only {} of {expected} ports opened within {window:?} while the process ran",
                    open.len()
                ));
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing announces a port opening: an outside CLI opens it, and the finder is the only window onto it, so the look is a bounded poll"
            )]
            thread::sleep(Duration::from_millis(50));
        };
        for port in &open {
            match probe(*port) {
                Answer::Refused => {}
                Answer::Open(status) => {
                    return Guard::Open(format!(
                        "a port answered a request with no token: {status}"
                    ));
                }
                Answer::Blind(why) => {
                    return Guard::Open(format!("a port could not be checked: {why}"));
                }
            }
        }
        // Sound only if the ports now are exactly those just asked; a finder that fails is a fault, never a pass, and
        // a process that has ended is its own turn's end.
        match ports() {
            Err(error) => {
                Guard::Open(format!("the port finder failed on the last look: {error}"))
            }
            Ok(after) if same_ports(&after, &open) => Guard::Sound,
            Ok(_) if !alive() => Guard::Gone,
            Ok(after) => Guard::Open(format!(
                "the ports changed after the check: asked {}, now {}",
                open.len(),
                after.len()
            )),
        }
    }
}

/// Whether two lists hold the same ports, each list without repeats.
fn same_ports(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().all(|port| b.contains(port))
}

/// Asks one port on this machine for `ask` with no token. A port that completes a TLS handshake is asked over TLS;
/// one that does not is asked over plain HTTP. Only [`REFUSES`] is [`Answer::Refused`].
pub fn probe(port: u16, ask: &Ask<'_>) -> Answer {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    match tls_status(address, ask) {
        Ok(status) => answer(status),
        // The port does not speak TLS: ask it over plain HTTP.
        Err(_) => match plain_status(address, ask) {
            Ok(status) => answer(status),
            Err(error) => Answer::Blind(error.to_string()),
        },
    }
}

/// The status of a tokenless request: [`REFUSES`] wants a token, anything else answered without one.
fn answer(status: u16) -> Answer {
    match status {
        REFUSES => Answer::Refused,
        other => Answer::Open(other),
    }
}

impl Ask<'_> {
    /// The HTTP request bytes a probe sends: the framing a bare request needs, then the headers the settings add,
    /// then the body.
    fn request(&self) -> Vec<u8> {
        let mut head = format!(
            "POST {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.path,
            self.body.len(),
        );
        for (name, value) in self.headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        head.push_str(self.body);
        head.into_bytes()
    }
}

/// The status code of a plain-HTTP request to `address`.
fn plain_status(address: SocketAddr, ask: &Ask<'_>) -> io::Result<u16> {
    let mut stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT)?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT))?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT))?;
    stream.write_all(&ask.request())?;
    stream.flush()?;
    let mut head = Vec::new();
    read_head(&mut stream, &mut head)?;
    status_line(&head)
}

/// The status code of a request to `address` over TLS, the certificate unchecked. An error where the port does not
/// complete a TLS handshake, so the caller falls back to plain HTTP.
fn tls_status(address: SocketAddr, ask: &Ask<'_>) -> io::Result<u16> {
    let stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT)?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT))?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT))?;
    let name = ServerName::IpAddress(std::net::Ipv4Addr::LOCALHOST.into());
    let connection =
        ClientConnection::new(tls_config(), name).map_err(io::Error::other)?;
    let mut tls = StreamOwned::new(connection, stream);
    tls.write_all(&ask.request())?;
    tls.flush()?;
    let mut head = Vec::new();
    read_head(&mut tls, &mut head)?;
    status_line(&head)
}

/// Reads up to [`HEAD`] bytes, enough for the status line to have arrived.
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

/// The TLS client settings: the certificate is not checked, since the probe sends only a request that carries no
/// secret and reads only a status code, and the service proves itself by asking for a token, not by its certificate.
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
