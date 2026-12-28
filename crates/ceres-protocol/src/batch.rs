//! Game packet batches: varint-length-prefixed packets, optionally deflated.

use crate::compat::{self, BlockIds};
use ceres_codec::binary::{R, Res, W};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

pub const COMPRESSION_ZLIB: u8 = 0;
pub const COMPRESSION_NONE: u8 = 0xff;
const COMPRESSION_THRESHOLD: usize = 256;
const MAX_DECOMPRESSED: usize = 8 * 1024 * 1024;
/// a part of an outbox this large is closed, and the next packet starts another
const PART: usize = 1 << 20;
/// made once and sent to many (chunks, skins): worth the time
const LEVEL_SHARED: u32 = 6;
/// made for one player: mostly movement, which hardly gets smaller with more effort
const LEVEL_OWN: u32 = 2;

thread_local! {
    // making these takes longer than compressing most batches
    static DEFLATE: RefCell<[Compress; 2]> =
        RefCell::new([LEVEL_OWN, LEVEL_SHARED].map(|l| Compress::new(Compression::new(l), false)));
    static INFLATE: RefCell<Decompress> = RefCell::new(Decompress::new(false));
}

/// Packet = unsigned varint header (id, sub-client ids 0) + payload.
pub fn packet(id: u32, f: impl FnOnce(&mut W)) -> Vec<u8> {
    let mut w = W::new();
    w.uvarint(id);
    f(&mut w);
    w.0
}

/// Packets already laid out one after the other -> the batch, with its compression byte.
fn compress(raw: &[u8], level: u32) -> Vec<u8> {
    if raw.len() < COMPRESSION_THRESHOLD {
        let mut out = Vec::with_capacity(raw.len() + 1);
        out.push(COMPRESSION_NONE);
        out.extend_from_slice(raw);
        return out;
    }
    DEFLATE.with_borrow_mut(|both| {
        let z = &mut both[(level == LEVEL_SHARED) as usize];
        z.reset();
        let mut out = Vec::with_capacity(raw.len() / 2 + 64);
        out.push(COMPRESSION_ZLIB);
        while !matches!(z.compress_vec(&raw[z.total_in() as usize..], &mut out, FlushCompress::Finish), Ok(Status::StreamEnd)) {
            out.reserve(raw.len() / 2 + 64);
        }
        out
    })
}

fn lay_out<'a>(packets: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut raw = W::new();
    for p in packets {
        raw.uvarint(p.len() as u32);
        raw.bytes(p);
    }
    raw.0
}

pub fn encode_batch(packets: &[Vec<u8>], compression: bool) -> Vec<u8> {
    let raw = lay_out(packets.iter().map(Vec::as_slice));
    if compression { compress(&raw, LEVEL_OWN) } else { raw }
}

pub fn decode_batch(payload: &[u8], compression: bool) -> Res<Vec<Vec<u8>>> {
    let raw: Vec<u8>;
    let data: &[u8] = if compression {
        match payload.first() {
            None => return Err("empty batch".into()),
            Some(&COMPRESSION_NONE) => &payload[1..],
            Some(&COMPRESSION_ZLIB) => {
                raw = inflate(&payload[1..])?;
                &raw
            }
            Some(a) => return Err(format!("unsupported compression algorithm {a}")),
        }
    } else {
        payload
    };
    let mut r = R::new(data);
    let mut out = Vec::new();
    while !r.eof() {
        let n = r.uvarint()? as usize;
        out.push(r.take(n)?.to_vec());
        if out.len() > 2048 {
            return Err("too many packets in batch".into());
        }
    }
    Ok(out)
}

fn inflate(data: &[u8]) -> Res<Vec<u8>> {
    INFLATE.with_borrow_mut(|z| {
        z.reset(false);
        let mut out = Vec::with_capacity((data.len() * 4).max(1024));
        loop {
            let (read, wrote) = (z.total_in(), z.total_out());
            let status = z.decompress_vec(&data[read as usize..], &mut out, FlushDecompress::None).map_err(|e| format!("inflate: {e}"))?;
            if status == Status::StreamEnd {
                return Ok(out);
            }
            if out.len() >= MAX_DECOMPRESSED {
                return Err("inflate: batch too large".into());
            }
            if out.len() < out.capacity() && (z.total_in(), z.total_out()) == (read, wrote) {
                return Err("inflate: the batch ends too early".into());
            }
            out.reserve(out.capacity().min(MAX_DECOMPRESSED));
        }
    })
}

/// A batch for many players, compressed once: by the first network thread that needs it.
#[derive(Clone)]
pub struct SharedBatch(Arc<LazyLock<Vec<u8>, Box<dyn FnOnce() -> Vec<u8> + Send>>>, Arc<AtomicUsize>);

impl SharedBatch {
    /// The packets must already be in the layout of whoever gets them (`compat`).
    pub fn new(packets: Vec<Vec<u8>>) -> SharedBatch {
        let size = Arc::new(AtomicUsize::new(packets.iter().map(Vec::len).sum()));
        let now = size.clone();
        let make = move || {
            let batch = compress(&lay_out(packets.iter().map(Vec::as_slice)), LEVEL_SHARED).into_boxed_slice().into_vec();
            now.store(batch.len(), Relaxed);
            batch
        };
        SharedBatch(Arc::new(LazyLock::new(Box::new(make))), size)
    }

    /// Bytes it takes in memory now.
    pub fn size(&self) -> usize {
        self.1.load(Relaxed)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Packets waiting to go to one player, each already behind its length: adding one is a copy.
#[derive(Default)]
pub struct Outbox(Vec<Part>);

pub enum Part {
    /// a batch of its own, for this player only
    Own(Vec<u8>),
    Shared(SharedBatch),
}

impl Outbox {
    pub fn push(&mut self, pk: impl AsRef<[u8]>) {
        let pk = pk.as_ref();
        let raw = match self.0.last_mut() {
            Some(Part::Own(raw)) if raw.len() < PART => raw,
            _ => {
                self.0.push(Part::Own(Vec::with_capacity(pk.len().max(256))));
                let Some(Part::Own(raw)) = self.0.last_mut() else { unreachable!() };
                raw
            }
        };
        let mut n = pk.len();
        while n >= 0x80 {
            raw.push(n as u8 | 0x80);
            n >>= 7;
        }
        raw.push(n as u8);
        raw.extend_from_slice(pk);
    }

    pub fn share(&mut self, batch: SharedBatch) {
        self.0.push(Part::Shared(batch));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The packets for this player only.
    pub fn packets(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().flat_map(|p| match p {
            Part::Own(raw) => Packets { raw, at: 0 },
            Part::Shared(_) => Packets { raw: &[], at: 0 },
        })
    }

    pub fn take(&mut self) -> Vec<Part> {
        std::mem::take(&mut self.0)
    }
}

impl<P: AsRef<[u8]>> Extend<P> for Outbox {
    fn extend<I: IntoIterator<Item = P>>(&mut self, packets: I) {
        for pk in packets {
            self.push(pk);
        }
    }
}

impl Part {
    /// The batch as it goes out to a player on `protocol`: packets are built for 1.26.60, and the ones
    /// whose layout changed in the player's version are rewritten.
    pub fn into_batch(self, protocol: u32, ids: &BlockIds, compression: bool, give: &mut dyn FnMut(&[u8])) {
        match self {
            Part::Shared(b) => give(b.bytes()),
            Part::Own(raw) => {
                let raw = rewrite(protocol, raw, ids);
                if compression { give(&compress(&raw, LEVEL_OWN)) } else { give(&raw) }
            }
        }
    }
}

/// Walks packets laid out one after the other.
struct Packets<'a> {
    raw: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Packets<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let mut r = R::new(self.raw);
        r.p = self.at;
        if r.eof() {
            return None;
        }
        let n = r.uvarint().ok()? as usize;
        let pk = r.take(n).ok()?;
        self.at = r.p;
        Some(pk)
    }
}

fn rewrite(protocol: u32, raw: Vec<u8>, ids: &BlockIds) -> Vec<u8> {
    let mut out: Option<W> = None;
    let mut copied = 0;
    let mut start = 0;
    let mut packets = Packets { raw: &raw, at: 0 };
    while let Some(pk) = packets.next() {
        if let Some(new) = compat::rewrite(protocol, pk, ids) {
            let w = out.get_or_insert_with(|| W::with_capacity(raw.len() + raw.len() / 8));
            w.bytes(&raw[copied..start]);
            w.uvarint(new.len() as u32);
            w.bytes(&new);
            copied = packets.at;
        }
        start = packets.at;
    }
    match out {
        None => raw,
        Some(mut w) => {
            w.bytes(&raw[copied..]);
            w.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batches(out: &mut Outbox, protocol: u32, compression: bool) -> Vec<Vec<Vec<u8>>> {
        let mut got = Vec::new();
        for part in out.take() {
            part.into_batch(protocol, &BlockIds::default(), compression, &mut |b| got.push(decode_batch(b, compression).unwrap()));
        }
        got
    }

    #[test]
    fn what_goes_in_an_outbox_comes_out_in_order() {
        let small = |n: u8| vec![0x12, n];
        let big: Vec<u8> = (0..300_000u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
        for compression in [false, true] {
            let mut out = Outbox::default();
            out.push(small(1));
            out.push(&big);
            out.push(small(2));
            assert_eq!(out.packets().map(<[u8]>::len).collect::<Vec<_>>(), [2, big.len(), 2]);
            assert_eq!(batches(&mut out, crate::PROTOCOL, compression), [vec![small(1), big.clone()], vec![small(2)]]);
            assert!(out.is_empty());
        }
        let mut out = Outbox::default();
        out.push(small(1));
        out.share(SharedBatch::new(vec![small(2), vec![7; 5000]]));
        out.push(small(3));
        assert_eq!(batches(&mut out, crate::PROTOCOL, true), [vec![small(1)], vec![small(2), vec![7; 5000]], vec![small(3)]]);
    }

    #[test]
    fn packets_of_another_version_are_rewritten_in_place() {
        let transfer = packet(0x55, |w| w.string("somewhere"));
        let mut out = Outbox::default();
        for _ in 0..3 {
            out.push([0x12, 1]);
            out.push(&transfer);
        }
        let longer = compat::layout(compat::PROTOCOL_2259, &transfer).unwrap();
        let expected = vec![[vec![0x12, 1], longer]; 3].concat();
        assert_eq!(batches(&mut out, compat::PROTOCOL_2259, true), [expected]);
    }

    #[test]
    fn rubbish_does_not_inflate() {
        assert!(decode_batch(&[COMPRESSION_ZLIB, 1, 2, 3], true).is_err());
        let good = encode_batch(&[vec![1; 4000]], true);
        assert!(decode_batch(&good[..good.len() / 2], true).is_err(), "cut short");
        // 64 MB of zeros in 64 KB
        let mut z = Compress::new(Compression::new(6), false);
        let mut bomb = Vec::with_capacity(1 << 20);
        bomb.push(COMPRESSION_ZLIB);
        z.compress_vec(&vec![0u8; 64 << 20], &mut bomb, FlushCompress::Finish).unwrap();
        assert!(decode_batch(&bomb, true).unwrap_err().contains("too large"));
    }
}
