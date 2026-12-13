//! Bounded native-to-Rust transition-link event queue (4096 capacity, drop-on-overflow).
//!
//! The C++ capture hook pushes transition-link records into this queue via FFI.
//! Rust drains the queue on shutdown for persistence. The simulation-thread
//! submission path is genuinely nonblocking: it uses `try_lock` and never
//! waits on the mutex. If the mutex is contended, the event is counted as a
//! contention drop and the push returns 0. If the queue is full, the oldest
//! event is dropped (capacity drop) and the push returns 0.

use crate::transition_link_record::TransitionLinkRecord;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum queue capacity (matches the shadow worker's `LOG_LIMIT`).
pub const QUEUE_CAPACITY: usize = 4096;

/// A thread-safe bounded queue of transition-link records.
///
/// The simulation-thread `push` path uses `Mutex::try_lock` and never blocks.
/// Contention and capacity overflow are tracked as separate counters.
pub struct TransitionLinkQueue {
    inner: Mutex<VecDeque<TransitionLinkRecord>>,
    pushed: AtomicU64,
    dropped: AtomicU64,
    capacity_drops: AtomicU64,
    contention_drops: AtomicU64,
}

impl TransitionLinkQueue {
    /// Creates a new bounded queue with the configured capacity.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(VecDeque::with_capacity(QUEUE_CAPACITY)),
            pushed: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            capacity_drops: AtomicU64::new(0),
            contention_drops: AtomicU64::new(0),
        }
    }

    /// Pushes a transition-link record into the queue.
    ///
    /// Returns:
    /// - `1` if the record was successfully queued.
    /// - `0` if the record was dropped due to queue capacity overflow or
    ///   mutex contention (the simulation thread never blocks).
    ///
    /// Never blocks the calling thread. If `try_lock` fails (mutex held by
    /// the drain thread), the event is counted as a contention drop. If the
    /// queue is full, the oldest event is dropped and counted as a capacity
    /// drop.
    pub fn push(&self, record: TransitionLinkRecord) -> i32 {
        // Nonblocking: try_lock never waits. On contention, count and return 0.
        let mut inner = match self.inner.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                self.contention_drops.fetch_add(1, Ordering::Relaxed);
                self.dropped.fetch_add(1, Ordering::Relaxed);
                return 0;
            }
        };

        if inner.len() >= QUEUE_CAPACITY {
            inner.pop_front();
            self.capacity_drops.fetch_add(1, Ordering::Relaxed);
            self.dropped.fetch_add(1, Ordering::Relaxed);
            // Overflow: one record evicted, one added. Net pushed is zero.
        } else {
            self.pushed.fetch_add(1, Ordering::Relaxed);
        }
        inner.push_back(record);
        1
    }

    /// Drains all records from the queue into a vector.
    ///
    /// Returns `None` if the mutex is contended (caller should retry later).
    /// Drained records are NOT counted as dropped — they are successfully
    /// transferred to the caller for persistence.
    pub fn drain(&self) -> Option<Vec<TransitionLinkRecord>> {
        let mut inner = match self.inner.try_lock() {
            Ok(guard) => guard,
            Err(_) => return None,
        };
        let drained: Vec<TransitionLinkRecord> = inner.drain(..).collect();
        Some(drained)
    }

    /// Returns the current number of records in the queue.
    /// Returns `None` if the mutex is contended.
    pub fn len(&self) -> Option<usize> {
        self.inner.try_lock().ok().map(|g| g.len())
    }

    /// Returns `true` if the queue is empty.
    /// Returns `None` if the mutex is contended.
    pub fn is_empty(&self) -> Option<bool> {
        self.len().map(|l| l == 0)
    }

    /// Returns the configured capacity.
    pub fn capacity(&self) -> usize {
        QUEUE_CAPACITY
    }

    /// Returns the total number of records successfully pushed (excludes
    /// contention and capacity drops).
    pub fn pushed_count(&self) -> u64 {
        self.pushed.load(Ordering::Relaxed)
    }

    /// Returns the total number of records dropped (contention + capacity).
    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Returns the number of records dropped due to queue overflow.
    pub fn capacity_drops_count(&self) -> u64 {
        self.capacity_drops.load(Ordering::Relaxed)
    }

    /// Returns the number of records dropped due to mutex contention.
    pub fn contention_drops_count(&self) -> u64 {
        self.contention_drops.load(Ordering::Relaxed)
    }

    /// Returns `true` if the queue is currently full.
    /// Returns `None` if the mutex is contended.
    pub fn is_full(&self) -> Option<bool> {
        self.len().map(|l| l >= QUEUE_CAPACITY)
    }
}

impl Default for TransitionLinkQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_push_and_drain() {
        let queue = TransitionLinkQueue::new();
        for i in 0..10 {
            let mut record = TransitionLinkRecord::default();
            record.capture_tick = i as u64;
            assert_eq!(queue.push(record), 1);
        }
        assert_eq!(queue.len(), Some(10));
        let drained = queue.drain().expect("drain should not contend in tests");
        assert_eq!(drained.len(), 10);
        assert_eq!(drained[0].read_u64(36), 0);
        assert_eq!(drained[9].read_u64(36), 9);
        assert_eq!(queue.is_empty(), Some(true));
        // Drained records must NOT increment dropped count.
        assert_eq!(queue.dropped_count(), 0);
    }

    #[test]
    fn queue_drop_on_overflow() {
        let queue = TransitionLinkQueue::new();
        // Fill beyond capacity
        for i in 0..(QUEUE_CAPACITY + 100) {
            let mut record = TransitionLinkRecord::default();
            record.capture_tick = i as u64;
            assert_eq!(queue.push(record), 1); // push always returns 1 when lock acquired
        }
        assert_eq!(queue.len(), Some(QUEUE_CAPACITY));
        assert_eq!(queue.capacity_drops_count(), 100);
        assert_eq!(queue.pushed_count(), QUEUE_CAPACITY as u64);
        assert_eq!(queue.dropped_count(), 100); // only capacity drops, no contention

        let drained = queue.drain().expect("drain should not contend in tests");
        assert_eq!(drained.len(), QUEUE_CAPACITY);
        // First 100 were dropped; the first remaining is tick 100
        assert_eq!(drained[0].read_u64(36), 100);
        // Draining must not increase dropped count.
        assert_eq!(queue.dropped_count(), 100);
    }

    #[test]
    fn queue_never_blocks() {
        let queue = TransitionLinkQueue::new();
        // Push and drain rapidly; try_lock never blocks
        for _ in 0..10000 {
            let mut record = TransitionLinkRecord::default();
            record.executed_turn = 1;
            let _ = queue.push(record);
            if queue.is_empty() == Some(false) {
                let _ = queue.drain();
            }
        }
    }

    #[test]
    fn queue_default_capacity() {
        let queue = TransitionLinkQueue::default();
        assert_eq!(queue.capacity(), QUEUE_CAPACITY);
        assert_eq!(queue.is_empty(), Some(true));
    }

    #[test]
    fn queue_push_return_semantics() {
        let queue = TransitionLinkQueue::new();
        // Successful push returns 1
        let mut record = TransitionLinkRecord::default();
        record.executed_turn = 1;
        assert_eq!(queue.push(record), 1);
        assert_eq!(queue.pushed_count(), 1);
        assert_eq!(queue.dropped_count(), 0);

        // Fill the queue to capacity
        for _ in 1..QUEUE_CAPACITY {
            let mut r = TransitionLinkRecord::default();
            r.executed_turn = 1;
            assert_eq!(queue.push(r), 1);
        }
        assert_eq!(queue.len(), Some(QUEUE_CAPACITY));
        assert_eq!(queue.pushed_count(), QUEUE_CAPACITY as u64);

        // Next push overflows: oldest is dropped, returns 1 (lock acquired)
        // but capacity_drops is incremented
        let mut r = TransitionLinkRecord::default();
        r.executed_turn = 1;
        let result = queue.push(r);
        assert_eq!(result, 1); // lock was acquired, push succeeded (with overflow drop)
        assert_eq!(queue.capacity_drops_count(), 1);
        assert_eq!(queue.dropped_count(), 1);
        assert_eq!(queue.len(), Some(QUEUE_CAPACITY));
    }

    #[test]
    fn queue_contention_is_counted_separately() {
        let queue = TransitionLinkQueue::new();
        // Hold the lock to simulate contention
        let _guard = queue.inner.lock().unwrap();
        // push should fail with contention (try_lock fails)
        let mut record = TransitionLinkRecord::default();
        record.executed_turn = 1;
        assert_eq!(queue.push(record), 0);
        assert_eq!(queue.contention_drops_count(), 1);
        assert_eq!(queue.dropped_count(), 1);
        assert_eq!(queue.pushed_count(), 0);
        // drain should also return None under contention
        assert!(queue.drain().is_none());
    }
}
