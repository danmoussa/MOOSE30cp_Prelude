//! Outgoing frames to the adapter. Control, heartbeat and audio frames always
//! leave before network frames; the network queue is bounded so a Wi-Fi burst
//! cannot delay music or starve heartbeats.

use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

#[derive(Debug, Default)]
struct Inner {
    high: VecDeque<Vec<u8>>,
    network: VecDeque<Vec<u8>>,
    closed: bool,
    dropped: u64,
}

#[derive(Debug)]
pub struct TxQueue {
    inner: Mutex<Inner>,
    ready: Condvar,
    network_limit: usize,
}

impl TxQueue {
    pub fn new(network_limit: usize) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            ready: Condvar::new(),
            network_limit,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push_high(&self, frame: Vec<u8>) {
        let mut inner = self.lock();
        if !inner.closed {
            inner.high.push_back(frame);
            self.ready.notify_one();
        }
    }

    /// Returns false when the frame was dropped because the queue is full.
    pub fn push_network(&self, frame: Vec<u8>) -> bool {
        let mut inner = self.lock();
        if inner.closed {
            return false;
        }
        if inner.network.len() >= self.network_limit {
            inner.dropped += 1;
            return false;
        }
        inner.network.push_back(frame);
        self.ready.notify_one();
        true
    }

    /// Next frame, high priority first. `None` once closed and drained, or on timeout.
    pub fn pop(&self, timeout: Duration) -> Option<Vec<u8>> {
        let mut inner = self.lock();
        loop {
            if let Some(frame) = inner.high.pop_front().or_else(|| inner.network.pop_front()) {
                return Some(frame);
            }
            if inner.closed {
                return None;
            }
            let (next, result) = self
                .ready
                .wait_timeout(inner, timeout)
                .unwrap_or_else(PoisonError::into_inner);
            inner = next;
            if result.timed_out() && inner.high.is_empty() && inner.network.is_empty() {
                return None;
            }
        }
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    pub fn dropped(&self) -> u64 {
        self.lock().dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_priority_frames_jump_the_network_queue() {
        let queue = TxQueue::new(2);
        assert!(queue.push_network(vec![1]));
        assert!(queue.push_network(vec![2]));
        assert!(
            !queue.push_network(vec![3]),
            "third network frame is over the limit"
        );
        queue.push_high(vec![9]);
        let order: Vec<_> = (0..3)
            .filter_map(|_| queue.pop(Duration::from_millis(1)))
            .collect();
        assert_eq!(order, vec![vec![9], vec![1], vec![2]]);
        assert_eq!(queue.dropped(), 1);
    }

    #[test]
    fn close_wakes_a_waiting_writer() {
        let queue = std::sync::Arc::new(TxQueue::new(4));
        let waiter = {
            let queue = std::sync::Arc::clone(&queue);
            std::thread::spawn(move || queue.pop(Duration::from_secs(10)))
        };
        std::thread::sleep(Duration::from_millis(20));
        queue.close();
        assert_eq!(waiter.join().ok().flatten(), None);
        assert!(!queue.push_network(vec![1]));
    }
}
