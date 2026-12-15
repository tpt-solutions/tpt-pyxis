// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Topics and in-process fan-out.
//!
//! Publishing appends to the topic's log, then delivers the message to every
//! subscriber's bounded queue. A full queue blocks the publisher (backpressure).
//!
//! **Ordering.** Every subscriber sees offsets in increasing order. Publishers to one
//! topic append in turn, and deliver in offset order, but their fsyncs can overlap.
//!
//! **Durability (`FsyncPolicy::Always`).** A publish returns only after a sync covers its
//! record. The log lock is not held across the sync. One publisher syncs on behalf of every
//! record appended so far (group commit), so concurrent publishers share one fsync. Readers and
//! subscribers see only records below the durable point. With other fsync policies, publishes
//! keep the old behaviour: the append and its sync happen under the topic's subscriber lock.
//!
//! **Catch-up.** A subscription registers its queue and reads the log up to the
//! registration point, then switches to the queue. Messages are delivered exactly
//! once, in offset order, with no gap at the switch.
//!
//! **Known limit.** A thread that calls [`Broker::subscribe`] on a topic while
//! that topic's publisher is blocked on a full queue of the same thread's other
//! subscription will wait. Keep consumers draining their queues.

use crate::log::{validate_consumer, FsyncPolicy, Log, LogConfig, Record};
use crate::BrokerError;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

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
    /// The subscriber list. Held while delivering, so deliveries do not interleave.
    subs: Mutex<Vec<SyncSender<Message>>>,
    /// Records with offset below `end` are synced to disk.
    durable: Mutex<Durable>,
    durable_cv: Condvar,
    /// The offset whose turn it is to be delivered. Deliveries run in offset order.
    turn: Mutex<u64>,
    turn_cv: Condvar,
}

/// Durability state of a topic. `syncing` is true while one publisher is in `fsync`.
#[derive(Debug)]
struct Durable {
    end: u64,
    syncing: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock means a panic elsewhere. The data is still consistent for
    // append-only state, so keep serving.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn wait<'a, T>(cv: &Condvar, g: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    cv.wait(g).unwrap_or_else(|e| e.into_inner())
}

/// Send `payload` at `offset` to every live subscriber, dropping the ones that have gone.
fn deliver(subs: &mut Vec<SyncSender<Message>>, offset: u64, payload: &[u8]) {
    let msg = Message {
        offset,
        payload: Arc::from(payload),
    };
    subs.retain(|tx| tx.send(msg.clone()).is_ok());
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
        // Records already on disk were synced before this process started.
        let end = log.next_offset();
        let t = Arc::new(Topic {
            log: Mutex::new(log),
            subs: Mutex::new(Vec::new()),
            durable: Mutex::new(Durable {
                end,
                syncing: false,
            }),
            durable_cv: Condvar::new(),
            turn: Mutex::new(end),
            turn_cv: Condvar::new(),
        });
        map.insert(name.to_string(), Arc::clone(&t));
        Ok(t)
    }

    /// Append `payload` to `topic` and deliver it to subscribers. Returns the offset.
    pub fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, BrokerError> {
        let t = self.topic(topic)?;
        if matches!(self.cfg.fsync, FsyncPolicy::Always) {
            return self.publish_grouped(&t, payload);
        }
        let mut subs = lock(&t.subs);
        let offset = lock(&t.log).append(payload)?;
        deliver(&mut subs, offset, payload);
        Ok(offset)
    }

    /// Append, make the record durable (sharing a sync with other publishers), then deliver
    /// in offset order. Delivery is skipped if the sync failed, so subscribers never see a
    /// record that is not on disk. Its offset is then missing from their stream.
    fn publish_grouped(&self, t: &Topic, payload: &[u8]) -> Result<u64, BrokerError> {
        let offset = lock(&t.log).append_unsynced(payload)?;
        let durable = self.make_durable(t, offset);
        {
            let mut turn = lock(&t.turn);
            while *turn != offset {
                turn = wait(&t.turn_cv, turn);
            }
            if durable.is_ok() {
                deliver(&mut lock(&t.subs), offset, payload);
            }
            *turn = offset + 1;
            t.turn_cv.notify_all();
        }
        durable.map(|()| offset)
    }

    /// Return once the record at `offset` is synced. If a sync is already running, wait for it,
    /// then check again. Otherwise sync for everyone appended so far.
    fn make_durable(&self, t: &Topic, offset: u64) -> Result<(), BrokerError> {
        loop {
            let mut d = lock(&t.durable);
            if d.end > offset {
                return Ok(());
            }
            if d.syncing {
                drop(wait(&t.durable_cv, d));
                continue;
            }
            d.syncing = true;
            drop(d);

            // Take the end and a handle under the log lock, then sync without it, so
            // publishers can keep appending while the disk works.
            let (end, handle) = {
                let log = lock(&t.log);
                (log.next_offset(), log.sync_handle())
            };
            let result = match handle {
                Ok(Some(f)) => f.sync_data().map_err(BrokerError::from),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };

            let mut d = lock(&t.durable);
            d.syncing = false;
            if result.is_ok() && end > d.end {
                d.end = end;
            }
            t.durable_cv.notify_all();
            drop(d);
            result?;
        }
    }

    /// Offset below which records are visible to readers: the durable end when syncing per
    /// append, otherwise the log end.
    fn visible_end(&self, t: &Topic) -> u64 {
        if matches!(self.cfg.fsync, FsyncPolicy::Always) {
            lock(&t.durable).end
        } else {
            lock(&t.log).next_offset()
        }
    }

    /// Read up to `max` messages starting at `from`. Only durable records are returned.
    pub fn read(&self, topic: &str, from: u64, max: usize) -> Result<Vec<Message>, BrokerError> {
        let t = self.topic(topic)?;
        let visible = self.visible_end(&t);
        let records = lock(&t.log).read(from, max)?;
        Ok(records
            .into_iter()
            .filter(|r| r.offset < visible)
            .map(to_message)
            .collect())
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
        // Registration and the end read happen under the subscriber lock. Live messages start at
        // the durable end. Anything below it comes from the log as backlog, and anything at or
        // above it is delivered after its sync, so after registration.
        let live_from = {
            let mut subs = lock(&t.subs);
            let end = self.visible_end(&t);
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
