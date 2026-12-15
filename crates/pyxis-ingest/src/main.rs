// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pyxis-ingest` binary.
//!
//! ```text
//! pyxis-ingest --cert FILE --key FILE [--listen ADDR] [--broker DIR] [--registry FILE] [--dedup N]
//!              [--idle-timeout SECS] [--max-per-address N]
//! pyxis-ingest --plain [--listen ADDR] [--broker DIR] [--registry FILE] [--dedup N]
//! ```
//!
//! Defaults: listen on 127.0.0.1:8443 over TLS (`--plain` turns TLS off), broker in
//! ./data/broker, registry in ./devices.txt, dedup window 100000, idle timeout 120 s, and at most
//! 8 connections per address.
//! Timestamps more than five minutes from server time are rejected (CLOCK_SKEW).

use pyxis_broker::broker::Broker;
use pyxis_broker::log::{FsyncPolicy, LogConfig, Retention};
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_ingest::pipeline::{system_now_ms, Pipeline, DEFAULT_MAX_SKEW_MS};
use pyxis_ingest::registry::Registry;
use pyxis_ingest::server::{self, ServerConfig};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

struct Args {
    listen: String,
    broker: PathBuf,
    registry: PathBuf,
    dedup: usize,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    plain: bool,
    idle_timeout_secs: u64,
    max_per_address: usize,
}

fn parse_args() -> Result<Args, String> {
    let defaults = ServerConfig::default();
    let mut args = Args {
        listen: "127.0.0.1:8443".into(),
        broker: PathBuf::from("data/broker"),
        registry: PathBuf::from("devices.txt"),
        dedup: 100_000,
        cert: None,
        key: None,
        plain: false,
        idle_timeout_secs: defaults.idle_timeout.as_secs(),
        max_per_address: defaults.max_per_address,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        if flag == "--plain" {
            args.plain = true;
            continue;
        }
        let value = it
            .next()
            .ok_or_else(|| std::format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--listen" => args.listen = value,
            "--broker" => args.broker = PathBuf::from(value),
            "--registry" => args.registry = PathBuf::from(value),
            "--cert" => args.cert = Some(PathBuf::from(value)),
            "--key" => args.key = Some(PathBuf::from(value)),
            "--dedup" => {
                args.dedup = value
                    .parse()
                    .map_err(|_| "--dedup must be a number".to_string())?
            }
            "--idle-timeout" => {
                args.idle_timeout_secs =
                    value.parse().ok().filter(|&n| n >= 1).ok_or_else(|| {
                        "--idle-timeout must be a whole number of seconds, at least 1".to_string()
                    })?
            }
            "--max-per-address" => {
                args.max_per_address =
                    value.parse().ok().filter(|&n| n >= 1).ok_or_else(|| {
                        "--max-per-address must be a number, at least 1".to_string()
                    })?
            }
            other => return Err(std::format!("unknown flag {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("pyxis-ingest: {e}");
            return ExitCode::from(2);
        }
    };
    let tls = match (&args.cert, &args.key, args.plain) {
        (Some(cert), Some(key), false) => match pyxis_ingest::tls::load_server_config(cert, key) {
            Ok(config) => Some(config),
            Err(e) => {
                eprintln!("pyxis-ingest: {e}");
                return ExitCode::from(2);
            }
        },
        (None, None, true) => None,
        (None, None, false) => {
            eprintln!(
                "pyxis-ingest: TLS is required: give --cert and --key, or --plain to run without TLS"
            );
            return ExitCode::from(2);
        }
        _ => {
            eprintln!(
                "pyxis-ingest: --cert and --key must be given together, and not with --plain"
            );
            return ExitCode::from(2);
        }
    };
    let registry = match Registry::load(&args.registry) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pyxis-ingest: {e}");
            return ExitCode::from(2);
        }
    };
    let log_cfg = LogConfig {
        fsync: FsyncPolicy::Always,
        retention: Retention::KeepAll,
        ..LogConfig::default()
    };
    let broker = match Broker::open(&args.broker, log_cfg) {
        Ok(b) => Arc::new(b),
        Err(e) => {
            eprintln!("pyxis-ingest: cannot open broker: {e}");
            return ExitCode::from(1);
        }
    };
    let pipeline = Arc::new(
        Pipeline::new(registry, DEFAULT_LIMITS, Arc::clone(&broker), args.dedup)
            .with_time_window(DEFAULT_MAX_SKEW_MS, system_now_ms),
    );
    match pipeline.recover_from(&broker) {
        Ok(n) => eprintln!("pyxis-ingest: restored state from {n} accepted records"),
        Err(e) => {
            eprintln!("pyxis-ingest: cannot restore state: {e}");
            return ExitCode::from(1);
        }
    }
    let listener = match TcpListener::bind(&args.listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("pyxis-ingest: cannot bind {}: {e}", args.listen);
            return ExitCode::from(1);
        }
    };
    eprintln!(
        "pyxis-ingest: listening on {} ({})",
        args.listen,
        if tls.is_some() { "TLS" } else { "plain" }
    );
    let server_cfg = ServerConfig {
        idle_timeout: std::time::Duration::from_secs(args.idle_timeout_secs),
        max_per_address: args.max_per_address,
        ..ServerConfig::default()
    };
    match server::serve_with(listener, pipeline, server_cfg, tls) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pyxis-ingest: {e}");
            ExitCode::from(1)
        }
    }
}
