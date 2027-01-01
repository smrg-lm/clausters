//! **A stream fed by its owner**: frames a program that embeds the engine
//! reads and hands over, positioned by the transport, with the engine knowing
//! nothing of where they came from.
//!
//! An editing application holds its engine and its takes: the take's
//! structure, its files and its reading are the application's, and the
//! engine plays what it is handed. So a reader that follows the transport
//! (`TransportDiskIn`) has two sources. A segment list in the pool is read by
//! a thread the reader opens (`dsp::stream`); a **fed** buffer is read by its
//! owner, through the two rings made here. The reader keeps all of its
//! real-time half -- which frame each sample plays, the epochs a refill is
//! told apart by, a loop read straight through, the fade into a list that
//! replaced the one playing, whether a cue holds its frame -- and the owner
//! keeps the other: it takes the latest request, renders the frames from
//! there into the ring, and publishes the refill's epoch once its first
//! frames are in.
//!
//! The protocol is `dsp::stream`'s, unchanged: a request carries a frame and
//! an epoch (and the loop to read straight through), the owner publishes the
//! epoch with how many samples it had pushed before the refill's first frame,
//! and the reader throws away everything before that boundary in one commit.
//!
//! **The rings have one reader at a time.** The reader's halves (the samples'
//! consumer, the requests' producer) are held here and taken by the reader
//! that plays the buffer, with an atomic swap: no lock and no allocation on
//! the audio thread. A second reader over it finds nothing to take and is
//! silent. **A reader that goes, or plays another buffer, gives them back**
//! ([`Fed::give`]) with how far it read, so the node made again in its place
//! plays the same stream and its owner has nothing to do. An edit that changes
//! what the owner renders bumps the buffer's **generation**, which the reader
//! treats as a list replaced while it plays.
//!
//! **A stream may be read ahead of its first reader** ([`Feeder::read_ahead`]):
//! the owner renders from a frame it names before anything asked, and the
//! reader that comes to play it at a frame the ring already holds plays it from
//! its first sample, with no refill. It is how what plays is given to other
//! nodes, or to another stream, with nothing missing between the two.

use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::ListWrap;

/// The samples a fed ring holds, as a list reader's own ring does.
pub const FED_RING_SAMPLES: usize = 1 << 17;

/// How many requests may be in flight; the owner takes only the latest.
const REQUESTS: usize = 8;

/// The low 48 bits of the published word: the boundary in samples.
pub const BOUNDARY: u64 = (1 << 48) - 1;

/// **A refill the reader asks for**: render from `frame`, under `epoch`, and
/// read the loop `wrap` straight through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedRequest {
    /// The frame of the stream to render from.
    pub frame: u64,
    /// The refill's epoch, published back once its first frames are in.
    pub epoch: u16,
    /// The transport's loop in the stream's frames, if one crosses it.
    pub wrap: Option<ListWrap>,
}

/// **Where a stream was read from before anything asked**, and the loop it was
/// read through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadAhead {
    pub frame: u64,
    pub wrap: Option<ListWrap>,
}

/// What the two halves share besides the rings.
#[derive(Debug, Default)]
pub struct FeedShared {
    /// The epoch taken (high 16 bits) and the samples pushed before its first
    /// frame (low 48), as `dsp::stream` publishes it.
    pub ack: AtomicU64,
    /// Bumped by the owner when what it renders changed: the reader fades
    /// from what its ring holds into a refill of the new contents.
    pub generation: AtomicU64,
    /// Where its first frames were read from, when they were read ahead.
    ahead: OnceLock<ReadAhead>,
    /// The owner's reading thread, which the reader wakes after a request.
    waker: OnceLock<std::thread::Thread>,
}

impl FeedShared {
    /// Where its first frames were read from, when they were read ahead.
    pub fn ahead(&self) -> Option<ReadAhead> {
        self.ahead.get().copied()
    }

    /// Wakes the owner's reading thread, when one has said it is the one.
    pub fn wake(&self) {
        if let Some(thread) = self.waker.get() {
            thread.unpark();
        }
    }
}

/// **The reader's end of a fed stream**: held in the buffer, and lent to the
/// reader that plays it.
pub struct Fed {
    ends: AtomicPtr<FedEnds>,
    shared: Arc<FeedShared>,
}

impl std::fmt::Debug for Fed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fed").field("shared", &self.shared).finish()
    }
}

/// The halves a reader takes from a [`Fed`], in the box they were made in: a
/// reader swaps its contents rather than moving them out, so taking them and
/// giving them back frees nothing on the audio thread.
pub struct FedEnds {
    /// The samples, interleaved by the stream's channels.
    pub consumer: Consumer<f32>,
    /// Where refills are asked for.
    pub requests: Producer<FeedRequest>,
    /// Samples popped or thrown away since the stream was made, the measure
    /// its boundaries are in.
    pub popped: u64,
    /// The epoch last asked for. The next one goes on from it, so what was
    /// published for the reader before is not taken for an answer.
    pub epoch: u16,
}

impl Fed {
    /// **Takes the reader's halves**, if no reader has them: an atomic swap,
    /// so it is legal on the audio thread.
    pub fn take(&self) -> Option<Box<FedEnds>> {
        let ends = self.ends.swap(std::ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: a pointer here came from `Box::into_raw`, in `feed` or in
        // `give`, and was swapped out once, so this is its one owner now.
        (!ends.is_null()).then(|| unsafe { Box::from_raw(ends) })
    }

    /// **Gives the halves back**, for the next reader to take: an atomic swap
    /// too. They are the ones [`Self::take`] answered, so nothing is here.
    pub fn give(&self, ends: Box<FedEnds>) {
        let was = self.ends.swap(Box::into_raw(ends), Ordering::AcqRel);
        debug_assert!(was.is_null(), "the halves were taken before");
    }

    /// What the two halves share.
    pub fn shared(&self) -> &Arc<FeedShared> {
        &self.shared
    }
}

impl Drop for Fed {
    fn drop(&mut self) {
        // Halves no reader has are freed with the buffer, off the audio
        // thread (a buffer leaves the pool through the garbage FIFO).
        drop(self.take());
    }
}

/// **The owner's end of a fed stream**: the frames go in here, the requests
/// come out, and the refill's epoch is published once its first frames are
/// in.
pub struct Feeder {
    producer: Producer<f32>,
    inbox: Consumer<FeedRequest>,
    shared: Arc<FeedShared>,
    /// Samples pushed since the start, the boundary's measure.
    pushed: u64,
    /// The refill taken and not yet published: its epoch and its boundary.
    due: Option<(u16, u64)>,
}

impl Feeder {
    /// **The latest request**, if any arrived since the last: the ones before
    /// it are stale, as the reader only ever wants where it is now. Its
    /// boundary is fixed here, so [`Self::publish`] reports it once the
    /// refill's first frames are in.
    pub fn latest(&mut self) -> Option<FeedRequest> {
        let mut latest = None;
        while let Ok(request) = self.inbox.pop() {
            latest = Some(request);
        }
        if let Some(request) = latest {
            self.due = Some((request.epoch, self.pushed));
        }
        latest
    }

    /// **Says the first frames pushed are the ones from `ahead`**, read before
    /// any reader asked. Said before the stream is put in a buffer, and once.
    pub fn read_ahead(&self, ahead: ReadAhead) {
        let _ = self.shared.ahead.set(ahead);
    }

    /// The room in the ring, in samples.
    pub fn room(&self) -> usize {
        self.producer.slots()
    }

    /// Pushes interleaved samples, as many as fit; answers how many went in.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.producer.slots());
        if let Ok(chunk) = self.producer.write_chunk_uninit(n) {
            chunk.fill_from_iter(samples[..n].iter().copied());
        }
        self.pushed += n as u64;
        n
    }

    /// **Publishes the refill taken last**, so the reader lands it: called
    /// once its first frames are in, or when there is nothing to render.
    pub fn publish(&mut self) {
        if let Some((epoch, boundary)) = self.due.take() {
            self.shared.ack.store(
                ((epoch as u64) << 48) | (boundary & BOUNDARY),
                Ordering::Release,
            );
        }
    }

    /// **What it renders changed**: the reader fades into a refill of the
    /// new contents from where it is.
    pub fn changed(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Says the calling thread is the one the reader wakes after a request.
    /// The first call wins.
    pub fn wake_me(&self) {
        let _ = self.shared.waker.set(std::thread::current());
    }

    /// What the two halves share.
    pub fn shared(&self) -> &Arc<FeedShared> {
        &self.shared
    }
}

/// **A fed stream's two ends**: the reader's, to put in a buffer, and the
/// owner's, to feed it from.
pub fn feed() -> (Fed, Feeder) {
    let (producer, consumer) = RingBuffer::new(FED_RING_SAMPLES);
    let (requests, inbox) = RingBuffer::new(REQUESTS);
    let shared = Arc::new(FeedShared::default());
    let fed = Fed {
        ends: AtomicPtr::new(Box::into_raw(Box::new(FedEnds {
            consumer,
            requests,
            popped: 0,
            epoch: 0,
        }))),
        shared: Arc::clone(&shared),
    };
    let feeder = Feeder {
        producer,
        inbox,
        shared,
        pushed: 0,
        due: None,
    };
    (fed, feeder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reader has the halves at a time: a second finds none until the
    /// first gives them back, with how far it read.
    #[test]
    fn the_ends_have_one_reader_at_a_time() {
        let (fed, mut feeder) = feed();
        let mut ends = fed.take().expect("the first reader takes them");
        assert!(fed.take().is_none(), "and a second finds none");
        ends.requests
            .push(FeedRequest {
                frame: 5,
                epoch: 1,
                wrap: None,
            })
            .unwrap();
        assert_eq!(feeder.latest().map(|r| r.frame), Some(5));
        assert_eq!(feeder.push(&[1.0, 2.0]), 2);
        feeder.publish();
        assert_eq!(fed.shared().ack.load(Ordering::Acquire) >> 48, 1);
        assert_eq!(ends.consumer.pop(), Ok(1.0));
        (ends.popped, ends.epoch) = (1, 1);
        fed.give(ends);
        let mut next = fed.take().expect("the next reader takes them");
        assert_eq!((next.popped, next.epoch), (1, 1));
        assert_eq!(next.consumer.pop(), Ok(2.0));
    }
}
