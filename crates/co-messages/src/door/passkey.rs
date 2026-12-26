//! The owner's passkey: the challenge a browser signs with it, and what a signature has to say.

use std::{
    fmt,
    io,
    sync::{
        Arc,
        Mutex,
    },
};

use base64::{
    Engine as _,
    engine::general_purpose::URL_SAFE_NO_PAD,
};
use co_core::{
    Clock,
    Whole as _,
};
use co_shown::SiteName;
use hmac::{
    Hmac,
    KeyInit as _,
    Mac as _,
};
use jiff::SignedDuration;
use p256::{
    ecdsa::{
        DerSignature,
        VerifyingKey,
        signature::Verifier as _,
    },
    pkcs8::DecodePublicKey as _,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};
use thiserror::Error;

use crate::{
    button::Mark,
    door::pass::Random as _,
};

/// How long a challenge can be answered.
const CHALLENGE_LASTS: SignedDuration = SignedDuration::from_mins(2);

/// What a passkey is shown for. A signature for one counts for no other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "for", rename_all = "snake_case", deny_unknown_fields)]
pub enum Purpose {
    /// A new passkey is to join the owner's list.
    Join,
    /// A browser signs in.
    SignIn,
    /// One press or one answer.
    Act {
        /// The mark of all that the owner read before it.
        mark: Mark,
    },
}

/// Bytes, written as browsers write them: base64 for addresses, without `=`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Encoded(Vec<u8>);

/// A passkey on the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passkey {
    /// Its number, by which a browser names it.
    pub number: Encoded,
    /// Its public key.
    pub key: PasskeyKey,
}

/// A passkey's public key, on the curve secp256r1, as a browser hands it over: `SubjectPublicKeyInfo` in DER.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Encoded", into = "Encoded")]
pub struct PasskeyKey {
    written: Encoded,
    key: VerifyingKey,
}

/// What a browser says of a passkey it used: both texts as the browser gave them, since the signature covers each byte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Told {
    /// What the browser says of the page and the challenge, in JSON.
    pub client: Encoded,
    /// What the device says of the host and the person before it.
    pub device: Encoded,
}

/// A passkey a browser has just made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    /// The passkey.
    pub passkey: Passkey,
    /// What the browser says of it.
    pub told: Told,
}

/// A passkey that a browser shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    /// The passkey's number.
    pub number: Encoded,
    /// What was signed.
    pub told: Told,
    /// The signature, in DER.
    pub signature: Encoded,
}

/// Why a passkey does not count.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PasskeyError {
    /// It is no base64 for addresses.
    #[error("not base64 for addresses")]
    Encoding,
    /// The key is of another kind, or none.
    #[error("no public key on the curve secp256r1")]
    Key,
    /// What the browser or the device says does not read.
    #[error("what the browser says of the passkey does not read")]
    Unread,
    /// It was made where it had to be used, or the other way round.
    #[error("the passkey did something else: {0:?}")]
    Kind(String),
    /// Another page asked for it.
    #[error("the passkey was asked for by another page: {0:?}")]
    Page(String),
    /// It belongs to another host.
    #[error("the passkey belongs to another host")]
    Host,
    /// The device did not check who is before it.
    #[error("the device did not check the person")]
    Person,
    /// The challenge was not given out by this program since its start, or for something else.
    #[error("the challenge was not given for this")]
    Challenge,
    /// The challenge has run out, or was answered already.
    #[error("the challenge has run out: ask again")]
    Over,
    /// The signature is not the passkey's.
    #[error("the signature is not the passkey's")]
    Signature,
}

/// What the browser says, as WebAuthn names it; it may say more.
#[derive(Deserialize)]
struct Client {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    /// Whether the page stood inside a page of another site.
    #[serde(default, rename = "crossOrigin")]
    inside_another: bool,
}

/// What a browser did with a passkey, as WebAuthn names it.
#[derive(Clone, Copy)]
enum Did {
    Make,
    Use,
}

impl Did {
    const fn name(self) -> &'static str {
        match self {
            Did::Make => "webauthn.create",
            Did::Use => "webauthn.get",
        }
    }
}

/// The passkeys of one page: gives out challenges, and judges what comes back.
pub struct Passkeys {
    /// The page's address as a browser names it, with its port.
    origin: String,
    /// The digest of its host, without the port: a passkey belongs to a host.
    host: [u8; 32],
    /// Seals the challenges. It is drawn at the start and kept nowhere else, so a restart ends those that are out.
    seal: [u8; 64],
    /// The challenges answered already, until they would have run out.
    answered: Mutex<Vec<Drawn>>,
    clock: Arc<dyn Clock + Send + Sync>,
}

/// What tells one challenge from another.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
struct Drawn {
    random: [u8; Drawn::RANDOM],
    /// Until when it can be answered, in milliseconds.
    until: i64,
}

impl Drawn {
    const RANDOM: usize = 16;
    const TIME: usize = size_of::<i64>();
}

impl Passkeys {
    /// The passkeys of the page at `host`.
    pub fn new(
        host: &SiteName,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> io::Result<Passkeys> {
        Ok(Passkeys {
            origin: host.origin(),
            host: Sha256::digest(host.name()).into(),
            seal: <[u8; 64]>::random()?,
            answered: Mutex::default(),
            clock,
        })
    }

    /// A challenge for `purpose`. Nothing is kept of it, so asking for many fills nothing.
    pub fn challenge(&self, purpose: &Purpose) -> io::Result<Encoded> {
        let until = self.clock.now() + CHALLENGE_LASTS;
        let drawn = Drawn {
            random: <[u8; Drawn::RANDOM]>::random()?,
            until: until.as_millisecond(),
        };
        let sealed = self.sealed(&drawn, purpose)?.finalize().into_bytes();
        Ok(Encoded(
            [&drawn.random[..], &drawn.until.to_be_bytes(), &sealed].concat(),
        ))
    }

    /// The passkey that a browser made for this page, when the owner's own device checked the person.
    pub fn join(&self, Made { passkey, told }: Made) -> Result<Passkey, PasskeyError> {
        let drawn = self.judge(&told, Did::Make, &Purpose::Join)?;
        self.answer(drawn)?;
        Ok(passkey)
    }

    /// Whether `signed` shows `passkey` for `purpose`. A challenge counts once.
    pub fn show(
        &self,
        signed: &Signed,
        passkey: &Passkey,
        purpose: &Purpose,
    ) -> Result<(), PasskeyError> {
        let drawn = self.judge(&signed.told, Did::Use, purpose)?;
        let signature = DerSignature::try_from(&*signed.signature.0)
            .map_err(|_| PasskeyError::Signature)?;
        let Told { client, device } = &signed.told;
        let over = [&*device.0, &Sha256::digest(&client.0)].concat();
        let own = signed.number == passkey.number
            && passkey.key.key.verify(&over, &signature).is_ok();
        match own {
            true => self.answer(drawn),
            false => Err(PasskeyError::Signature),
        }
    }

    /// The challenge that `told` answers, when a page of this address had a passkey of this host do `did` for `purpose`,
    /// and the device checked the person.
    fn judge(
        &self,
        told: &Told,
        did: Did,
        purpose: &Purpose,
    ) -> Result<Drawn, PasskeyError> {
        /// Where the digest of the host ends, and the device's flags stand.
        const FLAGS: usize = 32;
        /// The flags and the count of uses. A passkey that several devices share counts none.
        const LEAST: usize = FLAGS + 1 + 4;
        /// Somebody was there, and the device checked who.
        const PERSON: u8 = 0b101;

        let client: Client =
            serde_json::from_slice(&told.client.0).map_err(|_| PasskeyError::Unread)?;
        if client.kind != did.name() {
            return Err(PasskeyError::Kind(client.kind));
        }
        if client.origin != self.origin || client.inside_another {
            return Err(PasskeyError::Page(client.origin));
        }
        let device = &told.device.0;
        if device.len() < LEAST {
            return Err(PasskeyError::Unread);
        }
        if device[..FLAGS] != self.host {
            return Err(PasskeyError::Host);
        }
        if device[FLAGS] & PERSON != PERSON {
            return Err(PasskeyError::Person);
        }
        self.drawn(&client.challenge, purpose)
    }

    /// The challenge `text`, when this program gave it out for `purpose`.
    fn drawn(&self, text: &str, purpose: &Purpose) -> Result<Drawn, PasskeyError> {
        let Encoded(bytes) =
            Encoded::try_from(text.to_owned()).map_err(|_| PasskeyError::Challenge)?;
        let parts = bytes.split_first_chunk::<{ Drawn::RANDOM }>();
        let (random, rest) = parts.ok_or(PasskeyError::Challenge)?;
        let (until, seal) = rest
            .split_first_chunk::<{ Drawn::TIME }>()
            .ok_or(PasskeyError::Challenge)?;
        let drawn = Drawn {
            random: *random,
            until: i64::from_be_bytes(*until),
        };
        let sealed = self
            .sealed(&drawn, purpose)
            .map_err(|_| PasskeyError::Challenge)?;
        match sealed.verify_slice(seal) {
            Ok(()) => Ok(drawn),
            Err(_) => Err(PasskeyError::Challenge),
        }
    }

    fn sealed(
        &self,
        drawn: &Drawn,
        purpose: &Purpose,
    ) -> serde_json::Result<Hmac<Sha256>> {
        let seal = Hmac::<Sha256>::new(&self.seal.into());
        Ok(seal.chain_update(serde_json::to_vec(&(drawn, purpose))?))
    }

    /// Counts `drawn` as answered: once, and in time.
    fn answer(&self, drawn: Drawn) -> Result<(), PasskeyError> {
        let now = self.clock.now().as_millisecond();
        let mut answered = self.answered.lock().whole();
        answered.retain(|earlier| now < earlier.until);
        if now >= drawn.until || answered.contains(&drawn) {
            return Err(PasskeyError::Over);
        }
        answered.push(drawn);
        Ok(())
    }
}

impl TryFrom<String> for Encoded {
    type Error = PasskeyError;

    fn try_from(text: String) -> Result<Encoded, PasskeyError> {
        let bytes = URL_SAFE_NO_PAD.decode(text);
        bytes.map(Encoded).map_err(|_| PasskeyError::Encoding)
    }
}

impl From<Vec<u8>> for Encoded {
    fn from(bytes: Vec<u8>) -> Encoded {
        Encoded(bytes)
    }
}

impl From<Encoded> for String {
    fn from(Encoded(bytes): Encoded) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }
}

impl fmt::Display for Encoded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(&self.0))
    }
}

impl TryFrom<Encoded> for PasskeyKey {
    type Error = PasskeyError;

    fn try_from(written: Encoded) -> Result<PasskeyKey, PasskeyError> {
        let key = VerifyingKey::from_public_key_der(&written.0)
            .map_err(|_| PasskeyError::Key)?;
        Ok(PasskeyKey { written, key })
    }
}

impl From<PasskeyKey> for Encoded {
    fn from(key: PasskeyKey) -> Encoded {
        key.written
    }
}
