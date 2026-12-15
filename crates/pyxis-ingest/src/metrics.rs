// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Counters for the health and metrics endpoints. Plain atomics and one mutex,
//! no external crates. The text format is Prometheus-compatible.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Service counters.
#[derive(Debug, Default)]
pub struct Metrics {
    /// Connections being served right now.
    pub connections_active: AtomicUsize,
    /// Connections refused because the limit was reached.
    pub connections_refused: AtomicU64,
    /// Upgrade or HTTP requests that failed validation.
    pub handshakes_failed: AtomicU64,
    verdicts: Mutex<BTreeMap<&'static str, u64>>,
}

impl Metrics {
    /// Count one verdict. `code` is `"ACCEPTED"` or a rejection code.
    pub fn record_verdict(&self, code: &'static str) {
        let mut v = self.verdicts.lock().unwrap_or_else(|e| e.into_inner());
        *v.entry(code).or_insert(0) += 1;
    }

    /// Count for one verdict code.
    pub fn verdict_count(&self, code: &str) -> u64 {
        let v = self.verdicts.lock().unwrap_or_else(|e| e.into_inner());
        v.get(code).copied().unwrap_or(0)
    }

    /// Render all counters in Prometheus text format.
    pub fn render(&self) -> std::string::String {
        let mut out = std::string::String::new();
        out.push_str("# TYPE pyxis_messages_total counter\n");
        let v = self.verdicts.lock().unwrap_or_else(|e| e.into_inner());
        for (code, n) in v.iter() {
            let result = if *code == "ACCEPTED" {
                "accepted"
            } else {
                "rejected"
            };
            out.push_str(&format!(
                "pyxis_messages_total{{result=\"{result}\",code=\"{code}\"}} {n}\n"
            ));
        }
        drop(v);
        out.push_str("# TYPE pyxis_connections_active gauge\n");
        out.push_str(&format!(
            "pyxis_connections_active {}\n",
            self.connections_active.load(Ordering::SeqCst)
        ));
        out.push_str("# TYPE pyxis_connections_refused_total counter\n");
        out.push_str(&format!(
            "pyxis_connections_refused_total {}\n",
            self.connections_refused.load(Ordering::SeqCst)
        ));
        out.push_str("# TYPE pyxis_handshakes_failed_total counter\n");
        out.push_str(&format!(
            "pyxis_handshakes_failed_total {}\n",
            self.handshakes_failed.load(Ordering::SeqCst)
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_renders() {
        let m = Metrics::default();
        m.record_verdict("ACCEPTED");
        m.record_verdict("ACCEPTED");
        m.record_verdict("SPEED");
        assert_eq!(m.verdict_count("ACCEPTED"), 2);
        let text = m.render();
        assert!(text.contains("pyxis_messages_total{result=\"accepted\",code=\"ACCEPTED\"} 2"));
        assert!(text.contains("pyxis_messages_total{result=\"rejected\",code=\"SPEED\"} 1"));
        assert!(text.contains("pyxis_connections_active 0"));
    }
}
