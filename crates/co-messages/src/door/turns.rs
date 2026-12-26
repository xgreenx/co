//! How many browsers wait for an account's provider at once. Whoever comes over the internet can start such a wait.

use std::{
    net::{
        IpAddr,
        Ipv6Addr,
    },
    sync::Mutex,
};

use co_core::{
    Way,
    Whole as _,
};

/// How many wait at once at each door.
const AT_ONCE: usize = 8;
/// The bits of an IPv6 address that name its network: one sender has the whole of the rest.
const NETWORK: u128 = !0 << 64;

/// The browsers that wait: one from each address, and [`AT_ONCE`] at each door.
#[derive(Default)]
pub struct Turns(Mutex<Vec<Sender>>);

/// Where a browser comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sender {
    way: Way,
    network: IpAddr,
}

/// One wait, over once dropped.
pub(crate) struct Turn<'t> {
    turns: &'t Turns,
    sender: Sender,
}

impl Turns {
    /// The turn of a browser at `address`; none while it has one, or while too many wait at its door.
    pub(crate) fn take(&self, way: Way, address: IpAddr) -> Option<Turn<'_>> {
        let network = match address.to_canonical() {
            IpAddr::V6(address) => {
                Ipv6Addr::from_bits(address.to_bits() & NETWORK).into()
            }
            address => address,
        };
        let sender = Sender { way, network };
        let mut waits = self.0.lock().whole();
        let beside = waits.iter().filter(|other| other.way == way).count();
        if beside >= AT_ONCE || waits.contains(&sender) {
            return None;
        }
        waits.push(sender);
        Some(Turn {
            turns: self,
            sender,
        })
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut waits = self.turns.0.lock().whole();
        waits.retain(|other| *other != self.sender);
    }
}
