//! What in a text says who somebody is, by its shape alone.

use std::{
    net::{
        Ipv4Addr,
        Ipv6Addr,
    },
    sync::LazyLock,
};

use co_core::pattern;
use regex::{
    Error as RegexError,
    Regex,
    escape,
};

use crate::line::Held;

/// A wallet's address, or anything as long: a transaction's hash, a call's data. Also one cut short by an ellipsis; after
/// two or three digits its end has to follow, since `0x10..0x20` is a range.
static WALLET: LazyLock<Regex> = pattern!(
    r"0[xX](?:[0-9a-fA-F]{40}|[0-9a-fA-F]{4,}\s?(?:…|\.\.)|[0-9a-fA-F]{2,3}\s?(?:…|\.{2,3})\s?[0-9a-fA-F]{2})"
);
/// A link writes its sign as `%40`.
static MAIL: LazyLock<Regex> = pattern!(r"[\w.+%-]+(?:[@＠]|%40)(?:[\w-]+\.)+\p{L}{2,}");
/// `@name`, or five digits and more in its place. A package's scope, `@scope/name`, and what follows a word,
/// `image@tag`, are none.
static AT: LazyLock<Regex> = pattern!(
    r"(?:^|[^\w@＠])(?:[@＠]|%40)(?:[0-9]*[\p{L}_][\w-]{2,}|[\p{L}_][\w-]?\.\p{L}[\w-]+|[0-9]{5,})(?:[^\w/-]|/(?:\W|$)|$)"
);
/// Four numbers with dots between; one above 255 makes them a program's version.
static IPV4: LazyLock<Regex> = pattern!(r"(?:[0-9]+\.){3}[0-9]+");
/// As a host's name spells it: `ec2-192-0-2-1`.
static DASHED: LazyLock<Regex> =
    pattern!(r"(?i)(?:^|\W)(?:ec2|ip)-((?:[0-9]+-){3}[0-9]+)");
static IPV6: LazyLock<Regex> = pattern!(r"[0-9a-fA-F:]*:[0-9a-fA-F:]+");

/// Where a word starts. Before a letter or digit it says what `\b` says, and the fast engine reads it past a `—` or a
/// `…`, where `\b` falls back to the slowest. The sign before the word is part of the match.
const START: &str = r"(?:^|\W)";

/// Finds the shapes. It reads whole texts: half an address passes.
#[derive(Clone, Debug)]
pub(crate) struct Shapes {
    /// Somebody's name beside a platform's; none where no platform is listed.
    named: Option<Regex>,
}

impl Shapes {
    /// `platforms` are what a name stands beside: a word, as in `x:name`, `/x/name` and `name.x`, or a site, as in
    /// `x.example/name` and `name.x.example`.
    pub(crate) fn of(platforms: &[String]) -> Result<Shapes, RegexError> {
        let (sites, words): (Vec<&String>, Vec<&String>) =
            platforms.iter().partition(|name| name.contains('.'));
        let any = |names: &[&String]| {
            names
                .iter()
                .map(|name| escape(name))
                .collect::<Vec<_>>()
                .join("|")
        };
        let name = r"[0-9]*[a-z_]\w{2,}";
        // An account's number says who somebody is as well.
        let account = format!("(?:{name}|[0-9]{{5,}})");
        let mut beside = Vec::new();
        if !words.is_empty() {
            let word = any(&words);
            beside.push(format!(
                r"{START}(?:{word}):{account}|/(?:{word})/{account}"
            ));
            // `name.x.y` and `name.x(` are code.
            beside.push(format!(r"{START}{name}\.(?:{word})(?:[^\w.(-]|\.\W|\.?$)"));
        }
        if !sites.is_empty() {
            let site = any(&sites);
            beside.push(format!(
                r"{START}(?:{site})/(?:{account}|[a-z_]\w?\.[a-z]\w+)|{START}{name}\.(?:{site})(?:[^\w-]|$)"
            ));
        }
        let named = (!beside.is_empty())
            .then(|| Regex::new(&format!("(?i){}", beside.join("|"))));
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
        } else if AT.is_match(text)
            || self
                .named
                .as_ref()
                .is_some_and(|named| named.is_match(text))
        {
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
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_link_local()
                || shared)
        };
        let mut v4 = IPV4
            .find_iter(text)
            .filter_map(|found| found.as_str().parse().ok());
        let mut dashed = DASHED
            .captures_iter(text)
            .filter_map(|found| found[1].replace('-', ".").parse().ok());
        let public_v6 = |written: &str| {
            // A word before the address may end in a colon of its own, so each colon may be where it starts.
            let starts = written
                .match_indices(':')
                .map(|(at, colon)| at + colon.len());
            [0].into_iter()
                .chain(starts)
                .filter_map(|start| written.get(start..)?.parse::<Ipv6Addr>().ok())
                // Public ones start with 2 or 3; a path in code, `::f`, parses as an address too.
                .any(|ip| ip.segments()[0] & 0xe000 == 0x2000)
        };
        let mut v6 = IPV6.find_iter(text).map(|found| found.as_str());
        v4.any(public)
            || dashed.any(public)
            // A colon behind an address ends a clause, or is its own, as in `2001:db8::`.
            || v6.any(|found| public_v6(found) || public_v6(found.trim_end_matches(':')))
    }
}
