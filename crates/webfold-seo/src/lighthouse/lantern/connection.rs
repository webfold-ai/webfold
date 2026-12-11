//! TCP connections, the per-origin connection pool, and the DNS cache, as Lantern's simulation
//! models them. Times are milliseconds and sizes are bytes.

use std::collections::BTreeMap;

use super::network_analyzer::{coarse_reuse, group_by_origin, Record};

/// Segment size used for congestion windows.
pub(super) const TCP_SEGMENT_BYTES: f64 = 1460.0;
const INITIAL_CONGESTION_WINDOW: f64 = 10.0;
/// Server response time used when an origin has none, or a zero one.
const DEFAULT_SERVER_RESPONSE_MS: f64 = 30.0;
/// Connections opened per origin for HTTP/1.1 (multiplexed origins get one).
const CONNECTIONS_PER_ORIGIN: usize = 6;
/// Bound on the slow-start loop: each window adds at least one segment.
const MAX_SLOW_START_WINDOWS: usize = 10_000_000;
/// DNS lookups take this many round trips.
const DNS_ROUND_TRIPS: f64 = 2.0;

/// One simulated TCP connection.
#[derive(Debug, Clone)]
pub(super) struct Tcp {
    pub warmed: bool,
    pub ssl: bool,
    pub multiplexed: bool,
    pub rtt: f64,
    /// Bits per second, shared between the requests in flight.
    pub throughput: f64,
    pub server_latency: f64,
    pub congestion_window: f64,
    /// Bytes of a multiplexed response that arrived before their request was served.
    pub h2_overflow: f64,
}

/// The outcome of downloading for a while on one connection.
#[derive(Debug, Clone, Copy)]
pub(super) struct Download {
    pub time_elapsed: f64,
    pub bytes_downloaded: f64,
    pub extra_bytes: f64,
    pub congestion_window: f64,
}

impl Tcp {
    pub(super) fn new(
        rtt: f64,
        throughput: f64,
        server_latency: f64,
        ssl: bool,
        multiplexed: bool,
    ) -> Self {
        Self {
            warmed: false,
            ssl,
            multiplexed,
            rtt,
            throughput,
            server_latency,
            congestion_window: INITIAL_CONGESTION_WINDOW,
            h2_overflow: 0.0,
        }
    }

    /// Segments the link can carry in one round trip.
    fn max_congestion_window(&self) -> f64 {
        let bytes_per_round_trip = (self.throughput / 8.0) * (self.rtt / 1000.0);
        (bytes_per_round_trip / TCP_SEGMENT_BYTES).floor()
    }

    /// Download `bytes` on this connection, starting `already_elapsed` ms into the request, for at
    /// most `max_time` ms. `dns` is the lookup time still to pay before the request is sent.
    pub(super) fn simulate_download_until(
        &self,
        bytes: f64,
        already_elapsed: f64,
        max_time: f64,
        dns: f64,
    ) -> Download {
        let bytes = if self.multiplexed {
            bytes - self.h2_overflow
        } else {
            bytes
        };
        let two_way = self.rtt;
        let one_way = two_way / 2.0;
        let max_window = self.max_congestion_window();

        // A new connection needs DNS, TCP (one and a half round trips), then TLS.
        let handshake = if self.warmed {
            one_way
        } else {
            dns + one_way * 3.0 + if self.ssl { two_way } else { 0.0 }
        };
        let mut first_byte = handshake + self.server_latency + one_way;
        if self.warmed && self.multiplexed {
            first_byte = 0.0;
        }
        let first_byte_elapsed = (first_byte - already_elapsed).max(0.0);
        let download_limit = max_time - first_byte_elapsed;

        let mut window = self.congestion_window.min(max_window);
        let mut total = if first_byte_elapsed > 0.0 {
            window * TCP_SEGMENT_BYTES
        } else {
            0.0
        };
        let mut download_elapsed = 0.0;
        let mut remaining = bytes - total;
        let mut windows = 0usize;
        while remaining > 0.0
            && download_elapsed <= download_limit
            && windows < MAX_SLOW_START_WINDOWS
        {
            download_elapsed += two_way;
            window = max_window.min(window * 2.0).max(1.0);
            let in_window = window * TCP_SEGMENT_BYTES;
            total += in_window;
            remaining -= in_window;
            windows += 1;
        }

        Download {
            time_elapsed: first_byte_elapsed + download_elapsed,
            bytes_downloaded: total.min(bytes).max(0.0),
            extra_bytes: if self.multiplexed {
                (total - bytes).max(0.0)
            } else {
                0.0
            },
            congestion_window: window,
        }
    }
}

/// The connections of every origin in one simulation, and which request holds which.
#[derive(Debug, Clone)]
pub(super) struct Pool {
    pub conns: Vec<Tcp>,
    by_origin: BTreeMap<String, Vec<usize>>,
    pub in_use: Vec<bool>,
    /// Request id to the connection it holds.
    assigned: BTreeMap<usize, usize>,
}

impl Pool {
    /// One connection per request that opened one (per the coarse reuse estimate), padded per
    /// origin to the number Lantern uses: six for HTTP/1.1, one for a multiplexed protocol.
    pub(super) fn new(
        records: &[&Record],
        additional_rtt: &BTreeMap<String, f64>,
        server_response: &BTreeMap<String, f64>,
        rtt: f64,
        throughput: f64,
    ) -> Result<Self, String> {
        let reused = coarse_reuse(records);
        let mut conns: Vec<Tcp> = Vec::new();
        let mut by_origin: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (origin, indices) in group_by_origin(records) {
            let extra = additional_rtt.get(&origin).copied().unwrap_or(0.0);
            let server = server_response
                .get(&origin)
                .copied()
                .filter(|v| *v != 0.0)
                .unwrap_or(DEFAULT_SERVER_RESPONSE_MS);
            let mut list = Vec::new();
            for &i in &indices {
                if reused[i] {
                    continue;
                }
                let rec = records[i];
                conns.push(Tcp::new(
                    rtt + extra,
                    throughput,
                    server,
                    rec.tls(),
                    rec.multiplexed(),
                ));
                list.push(conns.len() - 1);
            }
            let Some(&first) = list.first() else {
                return Err(format!("could not find a connection for origin {origin}"));
            };
            let minimum = if conns[first].multiplexed {
                1
            } else {
                CONNECTIONS_PER_ORIGIN
            };
            while list.len() < minimum {
                let copy = conns[first].clone();
                conns.push(copy);
                list.push(conns.len() - 1);
            }
            by_origin.insert(origin, list);
        }
        let in_use = vec![false; conns.len()];
        Ok(Self {
            conns,
            by_origin,
            in_use,
            assigned: BTreeMap::new(),
        })
    }

    /// Give the request the free connection with the largest congestion window. False when none is
    /// free.
    pub(super) fn acquire(&mut self, request: usize, origin: &str) -> Result<bool, String> {
        if self.assigned.contains_key(&request) {
            return Err("a request already holds a connection".to_string());
        }
        let Some(list) = self.by_origin.get(origin) else {
            return Ok(false);
        };
        let mut best: Option<usize> = None;
        for &c in list {
            if self.in_use[c] {
                continue;
            }
            // A window of zero counts as no window, as in the source.
            let current = best
                .map(|b| self.conns[b].congestion_window)
                .filter(|w| *w != 0.0)
                .unwrap_or(f64::NEG_INFINITY);
            if self.conns[c].congestion_window > current {
                best = Some(c);
            }
        }
        let Some(chosen) = best else {
            return Ok(false);
        };
        self.in_use[chosen] = true;
        self.assigned.insert(request, chosen);
        Ok(true)
    }

    pub(super) fn connection(&self, request: usize) -> Result<usize, String> {
        self.assigned
            .get(&request)
            .copied()
            .ok_or_else(|| "could not find an active connection for a request".to_string())
    }

    pub(super) fn release(&mut self, request: usize) {
        if let Some(c) = self.assigned.remove(&request) {
            self.in_use[c] = false;
        }
    }
}

/// The time each host takes to resolve, cached per host.
#[derive(Debug, Clone)]
pub(super) struct Dns {
    rtt: f64,
    resolved_at: BTreeMap<String, f64>,
}

impl Dns {
    pub(super) fn new(rtt: f64) -> Self {
        Self {
            rtt,
            resolved_at: BTreeMap::new(),
        }
    }

    /// Time from `requested_at` until the host resolves. A lookup in flight is shared, and the
    /// cache keeps the earliest resolution time.
    pub(super) fn time_until_resolved(&mut self, host: &str, requested_at: f64) -> f64 {
        let fresh = self.rtt * DNS_ROUND_TRIPS;
        let time = match self.resolved_at.get(host) {
            Some(&cached) => (cached - requested_at).max(0.0).min(fresh),
            None => fresh,
        };
        let resolved = requested_at + time;
        let entry = self.resolved_at.entry(host.to_string()).or_insert(resolved);
        *entry = entry.min(resolved);
        time
    }
}
