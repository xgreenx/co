//! What a passkey has to say before it counts.

use std::sync::Arc;

use co_core::Way;
use co_fixtures::clock::Hands;
use co_messages::{
    button::Mark,
    door::{
        Encoded,
        Made,
        Passkey,
        PasskeyError,
        PasskeyKey,
        Passkeys,
        Purpose,
        Signed,
        Told,
    },
};
use jiff::SignedDuration;
use p256::ecdsa::{
    DerSignature,
    SigningKey,
    signature::Signer as _,
};
use sha2::{
    Digest as _,
    Sha256,
};

pub(crate) const PAGE: &str = "mac.example:8443";
/// The same page for whoever comes over the internet.
pub(crate) const AWAY: &str = "mac.example:10000";
/// What stands before the point in a public key as a browser hands it over: the algorithm and the curve, in DER.
const KEY_AHEAD: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
    0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// Somebody was there, and the device checked who.
const CHECKED: u8 = 0b101;

/// A device with one passkey, and what it and its browser say.
pub(crate) struct Phone {
    key: SigningKey,
    /// The address of the page that asks it.
    pub(crate) page: &'static str,
    host: &'static str,
    kind: &'static str,
    inside_another: bool,
    flags: u8,
}

impl Phone {
    pub(crate) fn new() -> Phone {
        Phone {
            key: SigningKey::from_slice(&[7; 32]).expect("a key"),
            page: PAGE,
            host: "mac.example",
            kind: "webauthn.get",
            inside_another: false,
            flags: CHECKED,
        }
    }

    /// One whose browser is at the page's address for whoever comes by `way`.
    pub(crate) fn at(way: Way) -> Phone {
        let page = match way {
            Way::Inside => PAGE,
            Way::Internet => AWAY,
        };
        Phone {
            page,
            ..Phone::new()
        }
    }

    /// One that makes its passkey now.
    pub(crate) fn making() -> Phone {
        Phone {
            kind: "webauthn.create",
            ..Phone::new()
        }
    }

    pub(crate) fn passkey(&self) -> Passkey {
        let der = [
            &KEY_AHEAD[..],
            self.key.verifying_key().to_sec1_point(false).as_bytes(),
        ]
        .concat();
        Passkey {
            number: b"one".to_vec().into(),
            key: PasskeyKey::try_from(Encoded::from(der)).expect("a public key"),
        }
    }

    fn client(&self, challenge: &Encoded) -> Vec<u8> {
        let Phone {
            kind,
            page,
            inside_another,
            ..
        } = self;
        format!(
            r#"{{"type":"{kind}","challenge":"{challenge}","origin":"https://{page}","crossOrigin":{inside_another},"more":1}}"#
        )
        .into_bytes()
    }

    fn device(&self) -> Vec<u8> {
        [&Sha256::digest(self.host)[..], &[self.flags], &[0; 4]].concat()
    }

    pub(crate) fn told(&self, challenge: &Encoded) -> Told {
        Told {
            client: self.client(challenge).into(),
            device: self.device().into(),
        }
    }

    pub(crate) fn signs(&self, challenge: &Encoded) -> Signed {
        let over = [
            self.device(),
            Sha256::digest(self.client(challenge)).to_vec(),
        ]
        .concat();
        let signature: DerSignature = self.key.sign(&over);
        Signed {
            number: self.passkey().number,
            told: self.told(challenge),
            signature: signature.as_bytes().to_vec().into(),
        }
    }
}

struct Page {
    clock: Arc<Hands>,
    passkeys: Passkeys,
}

impl Page {
    fn new() -> Page {
        let clock =
            Arc::new(Hands::at("2026-12-18T12:00:00Z".parse().expect("a moment")));
        let host = PAGE.parse().expect("a host");
        Page {
            passkeys: Passkeys::new(&host, clock.clone()).expect("random bytes"),
            clock,
        }
    }

    fn asks(&self, purpose: &Purpose) -> Encoded {
        self.passkeys.challenge(purpose).expect("a challenge")
    }

    /// What becomes of a sign-in with `phone`, whose passkey is on the list.
    fn signs_in(&self, phone: &Phone) -> Result<(), PasskeyError> {
        let signed = phone.signs(&self.asks(&Purpose::SignIn));
        self.passkeys
            .show(&signed, &phone.passkey(), &Purpose::SignIn)
    }
}

/// Break: remember no answered challenge, and whoever copied one answer signs in with it again.
#[test]
fn a_passkey_signs_in_once_for_each_challenge() {
    let page = Page::new();
    let phone = Phone::new();
    let signed = phone.signs(&page.asks(&Purpose::SignIn));
    let show = || {
        page.passkeys
            .show(&signed, &phone.passkey(), &Purpose::SignIn)
    };
    assert_eq!(show(), Ok(()));
    assert_eq!(show(), Err(PasskeyError::Over));
    assert_eq!(page.signs_in(&phone), Ok(()));
}

/// Breaks, each in turn: compare the host without its port, and a program on another port of this machine gets answers
/// that count here; take a device that only felt a touch, and whoever holds the unlocked phone passes.
#[test]
fn a_passkey_counts_only_from_this_page_and_a_checked_person() {
    let page = Page::new();
    let refused = |change: fn(&mut Phone)| {
        let mut phone = Phone::new();
        change(&mut phone);
        page.signs_in(&phone).expect_err("it does not count")
    };
    assert_eq!(
        refused(|phone| phone.page = AWAY),
        PasskeyError::Page(format!("https://{AWAY}"))
    );
    assert_eq!(
        refused(|phone| phone.inside_another = true),
        PasskeyError::Page(format!("https://{PAGE}"))
    );
    assert_eq!(
        refused(|phone| phone.host = "other.example"),
        PasskeyError::Host
    );
    assert_eq!(
        refused(|phone| phone.kind = "webauthn.create"),
        PasskeyError::Kind("webauthn.create".to_owned())
    );
    for flags in [0b001, 0b100, 0] {
        let phone = Phone {
            flags,
            ..Phone::new()
        };
        assert_eq!(
            page.signs_in(&phone),
            Err(PasskeyError::Person),
            "{flags:b}"
        );
    }
}

/// Breaks, each in turn: leave the purpose out of the seal, and a sign-in merges a request; take a challenge without a
/// look at its seal, and the browser picks its own.
#[test]
fn a_challenge_counts_for_what_it_was_given_for_and_for_two_minutes() {
    let page = Page::new();
    let phone = Phone::new();
    let act = |read: &str| Purpose::Act {
        mark: Mark::of(&read).expect("a mark"),
    };
    let show = |challenge: &Encoded, purpose: &Purpose| {
        page.passkeys
            .show(&phone.signs(challenge), &phone.passkey(), purpose)
    };

    let merge = page.asks(&act("merge 12"));
    assert_eq!(show(&merge, &act("merge 13")), Err(PasskeyError::Challenge));
    assert_eq!(show(&merge, &Purpose::SignIn), Err(PasskeyError::Challenge));
    assert_eq!(show(&merge, &act("merge 12")), Ok(()));
    for own in [vec![], vec![0; 16], vec![0; 24], vec![0; 56]] {
        assert_eq!(
            show(&own.into(), &Purpose::SignIn),
            Err(PasskeyError::Challenge)
        );
    }
    assert_eq!(
        show(&Page::new().asks(&Purpose::SignIn), &Purpose::SignIn),
        Err(PasskeyError::Challenge)
    );

    let late = page.asks(&Purpose::SignIn);
    page.clock.pass(SignedDuration::from_mins(2));
    assert_eq!(show(&late, &Purpose::SignIn), Err(PasskeyError::Over));
}

/// Break: check the signature over the device's words alone, and one signature carries any challenge.
#[test]
fn a_signature_is_the_passkey_s_own_over_all_that_was_said() {
    let page = Page::new();
    let phone = Phone::new();
    let refused = |change: &dyn Fn(&mut Signed)| {
        let mut signed = phone.signs(&page.asks(&Purpose::SignIn));
        change(&mut signed);
        page.passkeys
            .show(&signed, &phone.passkey(), &Purpose::SignIn)
    };
    let another = Phone {
        key: SigningKey::from_slice(&[8; 32]).expect("a key"),
        ..Phone::new()
    };
    for change in [
        &(|signed: &mut Signed| signed.number = b"two".to_vec().into())
            as &dyn Fn(&mut Signed),
        &|signed| signed.signature = vec![].into(),
        &|signed| signed.told = phone.told(&page.asks(&Purpose::SignIn)),
        &|signed| *signed = another.signs(&page.asks(&Purpose::SignIn)),
    ] {
        assert_eq!(refused(change), Err(PasskeyError::Signature));
    }
    assert_eq!(refused(&|_| ()), Ok(()));
}

/// Break: let a passkey join on an answer to a sign-in, and one that a page only used takes another's place.
#[test]
fn a_new_passkey_joins_on_a_challenge_of_its_own() {
    let page = Page::new();
    let phone = Phone {
        kind: "webauthn.create",
        ..Phone::new()
    };
    let made = |purpose: &Purpose| Made {
        passkey: phone.passkey(),
        told: phone.told(&page.asks(purpose)),
    };
    let new = made(&Purpose::Join);
    let written = serde_json::to_string(&new).expect("it is JSON");
    let read: Made = serde_json::from_str(&written).expect("it reads back");
    assert_eq!(page.passkeys.join(read), Ok(phone.passkey()));
    assert_eq!(page.passkeys.join(new), Err(PasskeyError::Over));
    assert_eq!(
        page.passkeys.join(made(&Purpose::SignIn)),
        Err(PasskeyError::Challenge)
    );
    let short = PasskeyKey::try_from(Encoded::from(vec![4; 65]));
    assert_eq!(short, Err(PasskeyError::Key));
}
