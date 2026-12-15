// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Topics and in-process fan-out.
//!
//! Publishing appends to the topic's log, then delivers the message to every
//! subscriber's bounded queue. A full queue blocks the publisher (backpressure).
//!
//! **Ordering.** Publishers to one topic are serialised, so every subscriber sees
//! offsets in increasing order.
//!
//! **Catch-up.** A subscription registers its queue and reads the log up to the
//! registration point, then switches to the queue. Messages are delivered exactly
//! once, in offset order, with no gap at the switch.
//!
//! **Known limit.** A thread that calls [`Broker::subscribe`] on a topic while
//! that topic's publisher is blocked on a full queue of the same thread's other
//! subscription will wait. Keep consumers draining their queues.

use crate::log::{validate_consumer, Log, LogConfig, Record};
use crate::BrokerError;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};

/// Largest number of backlog records fetched per log read during catch-up.
const BACKLOG_BATCH: usize = 256;

/// A message delivered to a subscriber or returned by [`Broker::read`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Offset within the topic.
    pub offset: u64,
    /// Payload.
    pub payload: Arc<[u8]>,
}

struct Topic {
    log: Mutex<Log>,
    /// Serialises publishers and guards the subscriber list.
    subs: Mutex<Vec<SyncSender<Message>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock means a panic elsewhere. The data is still consistent for
    // append-only state, so keep serving.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Topic names: 1 to 128 characters from `[a-z0-9._-]`.
pub fn validate_topic(name: &str) -> Result<(), BrokerError> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        });
    if ok {
        Ok(())
    } else {
        Err(BrokerError::InvalidName(name.to_string()))
    }
}

/// The broker: a directory of topic logs plus their live subscribers.
pub struct Broker {
    root: PathBuf,
    cfg: LogConfig,
    topics: Mutex<HashMap<String, Arc<Topic>>>,
}

impl Broker {
    /// Open a broker rooted at `root`. Topics are opened lazily on first use.
    pub fn open(root: &Path, cfg: LogConfig) -> Result<Broker, BrokerError> {
        std::fs::create_dir_all(root)?;
        Ok(Broker {
            root: root.to_path_buf(),
            cfg,
            topics: Mutex::new(HashMap::new()),
        })
    }

    fn topic(&self, name: &str) -> Result<Arc<Topic>, BrokerError> {
        validate_topic(name)?;
        let mut map = lock(&self.topics);
        if let Some(t) = map.get(name) {
            return Ok(Arc::clone(t));
        }
        let log = Log::open(&self.root.join(name), self.cfg)?;
        let t = Arc::new(Topic {
            log: Mutex::new(log),
            subs: Mutex::new(Vec::new()),
        });
        map.insert(name.to_string(), Arc::clone(&t));
        Ok(t)
    }

    /// Append `payload` to `topic` and deliver it to subscribers. Returns the offset.
    pub fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, BrokerError> {
        let t = self.topic(topic)?;
        let mut subs = lock(&t.subs);
        let offset = lock(&t.log).append(payload)?;
        let msg = Message {
            offset,
            payload: Arc::from(payload),
        };
        subs.retain(|tx| tx.send(msg.clone()).is_ok());
        Ok(offset)
    }

    /// Read up to `max` messages starting at `from`.
    pub fn read(&self, topic: &str, from: u64, max: usize) -> Result<Vec<Message>, BrokerError> {
        let t = self.topic(topic)?;
        let records = lock(&t.log).read(from, max)?;
        Ok(records.into_iter().map(to_message).collect())
    }

    /// Offset the next publish to `topic` will receive.
    pub fn end_offset(&self, topic: &str) -> Result<u64, BrokerError> {
        let t = self.topic(topic)?;
        let end = lock(&t.log).next_offset();
        Ok(end)
    }

    /// Subscribe from `from` (inclusive). Backlog is replayed from the log, then live
    /// messages follow. `capacity` bounds the live queue, and a full queue blocks publishers.
    pub fn subscribe(
        &self,
        topic: &str,
        from: u64,
        capacity: usize,
    ) -> Result<Subscription, BrokerError> {
        let t = self.topic(topic)?;
        let (tx, rx) = sync_channel(capacity.max(1));
        let live_from = {
            let mut subs = lock(&t.subs);
            let end = lock(&t.log).next_offset();
            subs.push(tx);
            end
        };
        Ok(Subscription {
            topic: t,
            next: from,
            live_from,
            rx,
            backlog: VecDeque::new(),
        })
    }

    /// Record a consumer's position. Stored with the topic.
    pub fn commit(&self, topic: &str, consumer: &str, offset: u64) -> Result<(), BrokerError> {
        validate_consumer(consumer)?;
        let t = self.topic(topic)?;
        let log = lock(&t.log);
        log.commit(consumer, offset)
    }

    /// A consumer's last committed offset, if any.
    pub fn committed(&self, topic: &str, consumer: &str) -> Result<Option<u64>, BrokerError> {
        validate_consumer(consumer)?;
        let t = self.topic(topic)?;
        let log = lock(&t.log);
        log.committed(consumer)
    }

    /// Flush all open topic logs to disk.
    pub fn flush(&self) -> Result<(), BrokerError> {
        let topics: Vec<Arc<Topic>> = lock(&self.topics).values().cloned().collect();
        for t in topics {
            lock(&t.log).flush()?;
        }
        Ok(())
    }
}

fn to_message(r: Record) -> Message {
    Message {
        offset: r.offset,
        payload: Arc::from(r.payload),
    }
}

/// A subscription. Yields every message from its start offset, in order, without duplicates.
pub struct Subscription {
    topic: Arc<Topic>,
    next: u64,
    live_from: u64,
    rx: Receiver<Message>,
    backlog: VecDeque<Message>,
}

impl Subscription {
    /// Offset of the next message this subscription will return.
    pub fn position(&self) -> u64 {
        self.next
    }

    /// Block until the next message arrives.
    pub fn recv(&mut self) -> Result<Message, BrokerError> {
        loop {
            if let Some(m) = self.backlog.pop_front() {
                self.next = m.offset + 1;
                return Ok(m);
            }
            if self.next < self.live_from {
                let batch = lock(&self.topic.log).read(self.next, BACKLOG_BATCH)?;
                if batch.is_empty() {
                    return Err(BrokerError::Corrupt {
                        segment: 0,
                        position: self.next,
                    });
                }
                self.backlog.extend(batch.into_iter().map(to_message));
                continue;
            }
            let m = self.rx.recv().map_err(|_| BrokerError::Disconnected)?;
            if m.offset < self.next {
                continue;
            }
            self.next = m.offset + 1;
            return Ok(m);
        }
    }
}
