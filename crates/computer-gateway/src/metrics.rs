//! Counters, rendered in the Prometheus text format. No label ever carries a token, a tenant's
//! free text or a client address.

use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! counters {
    ($($name:ident => $help:literal),* $(,)?) => {
        /// Gateway-wide monotonic counters.
        #[derive(Debug, Default)]
        pub struct GatewayMetrics {
            $(
                #[doc = $help]
                pub $name: AtomicU64,
            )*
        }

        impl GatewayMetrics {
            /// Renders every counter plus the supplied gauges.
            pub fn render(&self, gauges: &[(&str, &str, u64)]) -> String {
                let mut out = String::new();
                $(
                    out.push_str(&format!(
                        "# HELP computer_gateway_{n}_total {h}\n# TYPE computer_gateway_{n}_total counter\ncomputer_gateway_{n}_total {v}\n",
                        n = stringify!($name),
                        h = $help,
                        v = self.$name.load(Ordering::Relaxed),
                    ));
                )*
                for (name, help, v) in gauges {
                    out.push_str(&format!(
                        "# HELP computer_gateway_{name} {help}\n# TYPE computer_gateway_{name} gauge\ncomputer_gateway_{name} {v}\n"
                    ));
                }
                out
            }
        }
    };
}

counters! {
    requests => "HTTP requests handled.",
    rate_limited => "Requests refused by a rate limit.",
    unauthorized => "Requests refused for a missing, bad, expired or wrongly scoped token.",
    untrusted_peer => "Requests refused because the peer is not a trusted proxy.",
    not_found => "Requests for a Computer that does not exist for the tenant.",
    computers_created => "Computers created.",
    computers_destroyed => "Computers destroyed by request.",
    takeovers => "Takeovers granted.",
    handbacks => "Handbacks.",
    streams_opened => "WebSocket streams opened.",
    streams_rejected_origin => "Streams refused for a disallowed Origin.",
    streams_rejected_auth => "Streams refused for a bad token.",
    streams_rejected_limit => "Streams refused by a concurrency limit.",
    streams_closed_revoked => "Open streams closed because their token expired or was revoked or the Computer closed.",
    streams_closed_idle => "Open streams closed for inactivity.",
    input_rate_dropped => "Input events dropped by the per-connection rate limit.",
    ws_protocol_violations => "Streams closed for sending text frames or other protocol violations.",
    tokens_revoked => "Capability tokens revoked over HTTP (a token revoked twice counts once).",
    token_revocations_repeated => "Revocation requests for a token that was already revoked or unknown.",
    streams_closed_pushed => "Open streams closed at once by a revocation, without waiting for the re-check interval.",
    agent_resumes => "Agent resume requests granted.",
    agent_guards => "Agent guard queries answered.",
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn renders_counters_and_gauges() {
        let m = GatewayMetrics::default();
        m.requests.fetch_add(3, Ordering::Relaxed);
        let text = m.render(&[("computers_live", "Live Computers.", 2)]);
        assert!(text.contains("computer_gateway_requests_total 3"));
        assert!(text.contains("computer_gateway_computers_live 2"));
        assert!(text.contains("# TYPE computer_gateway_rate_limited_total counter"));
    }
}
