//! What in a text says who somebody is, by its shape alone.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::{Error as RegexError, Regex, escape};

use crate::line::Held;
use crate::pattern;

/// A wallet's address, or anything as long: a transaction's hash, a call's data. Also one cut short by an ellipsis.
static WALLET: LazyLock<Regex> = pattern!(r"0[xX](?:[0-9a-fA-F]{40}|[0-9a-fA-F]{4,}(?:…|\.\.))");
static MAIL: LazyLock<Regex> = pattern!(r"[\w.+%-]+[@＠](?:[\w-]+\.)+\p{L}{2,}");
/// `@name`. A package's scope, `@scope/name`, and what follows a word, `image@tag`, are none.
static AT: LazyLock<Regex> = pattern!(r"(?:^|[^\w@＠])[@＠][\p{L}_][\w-]{2,}(?:[^\w/-]|/(?:\W|$)|$)");
/// Four numbers with dots between; one above 255 makes them a program's version.
static IPV4: LazyLock<Regex> = pattern!(r"(?:[0-9]+\.){3}[0-9]+");
static IPV6: LazyLock<Regex> = pattern!(r"[0-9a-fA-F:]*:[0-9a-fA-F:]+");

/// Finds the shapes. It reads whole texts: half an address passes.
#[derive(Clone, Debug)]
pub(crate) struct Shapes {
    /// Somebody's name beside a platform's; none where no platform is listed.
    named: Option<Regex>,
}

impl Shapes {
    /// `platforms` are the words a name stands beside: `x:name`, `/x/name`, `name.x`.
    pub(crate) fn of(platforms: &[String]) -> Result<Shapes, RegexError> {
        let any = platforms.iter().map(|name| escape(name)).collect::<Vec<_>>().join("|");
        let named = (!platforms.is_empty()).then(|| {
            Regex::new(&format!(
                r"(?i)\b(?:{any}):[a-z_]\w{{2,}}|/(?:{any})/[a-z_]\w{{2,}}|\b[a-z_]\w{{2,}}\.(?:{any})(?:[^\w./(-]|\.\s|\.?$)"
            ))
        });
        Ok(Shapes {
            named: named.transpose()?,
        })
    }

    /// The first shape `text` holds.
    pub(crate) fn found(&self, text: &str) -> Option<Held> {
        if WALLET.is_match(text) {
            Some(Held::Wallet)
        } else if MAIL.is_match(text) {
            Some(Held::Mail)
        } else if AT.is_match(text) || self.named.as_ref().is_some_and(|named| named.is_match(text)) {
            Some(Held::Handle)
        } else if Shapes::public_ip(text) {
            Some(Held::Ip)
        } else {
            None
        }
    }

    /// Whether `text` holds an address of the open internet; one of a private network or of this machine is none.
    fn public_ip(text: &str) -> bool {
        let public = |ip: Ipv4Addr| {
            // 100.64.0.0/10, the network a provider or a VPN shares.
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            !(ip.is_private() || ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || shared)
        };
        let mut v4 = IPV4.find_iter(text).filter_map(|found| found.as_str().parse().ok());
        v4.any(public)
            || IPV6.find_iter(text).any(|found| {
                let written = found.as_str().trim_end_matches(':');
                // A word before the address may end in a colon of its own, so each colon may be where it starts.
                let starts = written.match_indices(':').map(|(at, colon)| at + colon.len());
                [0].into_iter()
                    .chain(starts)
                    .filter_map(|start| written.get(start..)?.parse::<Ipv6Addr>().ok())
                    // Public ones start with 2 or 3; a path in code, `::f`, parses as an address too.
                    .any(|ip| ip.segments()[0] & 0xe000 == 0x2000)
            })
    }
}
