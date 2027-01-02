//! What went through the network threads since the program started. The totals only grow: whoever
//! wants a rate keeps the previous ones (see [`Totals::since`]).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

macro_rules! counters {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        #[derive(Default)]
        pub struct Counters { $($(#[$doc])* pub $name: AtomicU64),* }

        #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
        pub struct Totals { $($(#[$doc])* pub $name: u64),* }

        impl Counters {
            const fn new() -> Counters {
                Counters { $($name: AtomicU64::new(0)),* }
            }

            pub fn totals(&self) -> Totals {
                Totals { $($name: self.$name.load(Relaxed)),* }
            }
        }

        impl Totals {
            /// How much each one grew.
            pub fn since(&self, before: &Totals) -> Totals {
                Totals { $($name: self.$name.saturating_sub(before.$name)),* }
            }

            pub fn plus(&self, other: &Totals) -> Totals {
                Totals { $($name: self.$name + other.$name),* }
            }
        }
    };
}

counters! {
    /// RakNet datagrams and their bytes, headers of RakNet included (not the 28 bytes of IP and UDP)
    datagrams_in,
    datagrams_out,
    /// the messages of NetherNet too, without what WebRTC puts around them
    datagram_bytes_in,
    datagram_bytes_out,
    /// datagrams sent again: the peer said they were missing, or never confirmed them
    resent,
    /// datagrams that did not come and were asked for again
    missed,
    /// datagrams with rubbish
    bad_datagrams,
    /// game payloads (batches, as they travel: compressed and encrypted) of every transport
    batches_in,
    batches_out,
    batch_bytes_in,
    batch_bytes_out,
}

pub static NET: Counters = Counters::new();

pub(crate) fn add(counter: &AtomicU64, n: usize) {
    counter.fetch_add(n as u64, Relaxed);
}

/// How the connection of one player is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkStats {
    /// there and back, in milliseconds, up to 40 ms of it being the peer gathering confirmations
    pub ping_ms: f32,
    /// datagrams on their way and pieces waiting for their turn
    pub waiting: u32,
}
