//! Optional Prometheus endpoint. It only serves the latest collected sample;
//! a scrape never measures anything and never reads the database.
use std::{
    fmt::Write as _,
    io::{self, Write},
    net::SocketAddr,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use lantern::model::{NETWORK_GROUP_NAMES, SystemSample};
use tiny_http::{Header, Method, Request, Response, Server};

/// Per-group metrics, in the order of each `SystemSample::network_groups` row.
const GROUP_METRICS: [(&str, &str); 6] = [
    ("rx_bytes_per_second", "Receive rate"),
    ("tx_bytes_per_second", "Transmit rate"),
    ("rx_errors_per_second", "Receive errors"),
    ("tx_errors_per_second", "Transmit errors"),
    ("rx_drops_per_second", "Receive drops"),
    ("tx_drops_per_second", "Transmit drops"),
];

const BIND_RETRY: Duration = Duration::from_secs(30);

pub type Shared = Arc<Mutex<Option<SystemSample>>>;

/// Start the server thread. The thread retries binding, so a missing address
/// (for example Tailscale not up yet) never affects the collector.
pub fn spawn(addr: SocketAddr, shared: Shared) -> io::Result<()> {
    thread::Builder::new()
        .name("lantern-metrics".into())
        .spawn(move || {
            loop {
                match Server::http(addr) {
                    Ok(server) => {
                        warn(format_args!(
                            "serving Prometheus metrics on http://{addr}/metrics"
                        ));
                        for request in server.incoming_requests() {
                            respond(request, &shared);
                        }
                    }
                    Err(error) => warn(format_args!(
                        "cannot bind metrics endpoint {addr}; retrying in 30 seconds: {error}"
                    )),
                }
                thread::sleep(BIND_RETRY);
            }
        })
        .map(drop)
}

fn warn(message: std::fmt::Arguments<'_>) {
    // A closed log pipe must not stop the endpoint.
    let _ = writeln!(io::stderr().lock(), "lantern: {message}");
}

fn respond(request: Request, shared: &Shared) {
    let path = request.url().split('?').next().unwrap_or_default();
    let sample = if *request.method() == Method::Get && path == "/metrics" {
        // Copy under the lock; render after releasing it.
        Some(
            shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    } else {
        None
    };
    // A client that disconnected early is not an error worth reporting.
    let _ = match sample {
        Some(Some(sample)) => match Header::from_bytes("Content-Type", "text/plain; version=0.0.4")
        {
            Ok(header) => {
                request.respond(Response::from_string(render(&sample)).with_header(header))
            }
            Err(()) => request.respond(Response::empty(500)),
        },
        Some(None) => request
            .respond(Response::from_string("no sample collected yet\n").with_status_code(503)),
        None => request.respond(Response::from_string("not found\n").with_status_code(404)),
    };
}

/// Prometheus text format. Missing or non-finite readings are omitted, never zero.
/// Process names and other per-process data are deliberately not exposed.
pub fn render(sample: &SystemSample) -> String {
    let bytes = |value: Option<u64>| value.map(|v| v as f64);
    let gauges = [
        ("lantern_up", "Lantern collector is running.", Some(1.0)),
        (
            "lantern_last_sample_timestamp_seconds",
            "Unix time of the latest sample.",
            Some(sample.timestamp as f64),
        ),
        (
            "lantern_cpu_usage_percent",
            "CPU usage in percent.",
            sample.cpu_percent,
        ),
        ("lantern_load1", "1-minute load average.", sample.load_1),
        ("lantern_load5", "5-minute load average.", sample.load_5),
        ("lantern_load15", "15-minute load average.", sample.load_15),
        (
            "lantern_memory_used_bytes",
            "RAM in use.",
            bytes(sample.memory_used),
        ),
        (
            "lantern_memory_total_bytes",
            "Total RAM.",
            bytes(sample.memory_total),
        ),
        (
            "lantern_swap_used_bytes",
            "Swap in use.",
            bytes(sample.swap_used),
        ),
        (
            "lantern_swap_total_bytes",
            "Total swap.",
            bytes(sample.swap_total),
        ),
        (
            "lantern_net_rx_bytes_per_second",
            "Network receive rate, excluding loopback.",
            sample.network_rx_rate,
        ),
        (
            "lantern_net_tx_bytes_per_second",
            "Network transmit rate, excluding loopback.",
            sample.network_tx_rate,
        ),
        (
            "lantern_disk_read_bytes_per_second",
            "Disk read rate.",
            sample.disk_read_rate,
        ),
        (
            "lantern_disk_write_bytes_per_second",
            "Disk write rate.",
            sample.disk_write_rate,
        ),
        (
            "lantern_cpu_temperature_celsius",
            "CPU temperature.",
            sample.cpu_temperature,
        ),
        (
            "lantern_gpu_utilisation_percent",
            "GPU utilisation in percent.",
            sample.gpu_utilisation.map(f64::from),
        ),
        (
            "lantern_gpu_temperature_celsius",
            "GPU temperature.",
            sample.gpu_temperature.map(f64::from),
        ),
        (
            "lantern_gpu_memory_used_bytes",
            "GPU memory in use.",
            bytes(sample.gpu_memory_used),
        ),
        (
            "lantern_gpu_memory_total_bytes",
            "Total GPU memory.",
            bytes(sample.gpu_memory_total),
        ),
    ];
    let mut out = String::new();
    for (name, help, value) in gauges {
        if let Some(value) = value.filter(|value| value.is_finite()) {
            // Writing to a String cannot fail.
            let _ = write!(
                out,
                "# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}\n"
            );
        }
    }
    // One series per network group; the four group values are fixed.
    for (index, (suffix, help)) in GROUP_METRICS.iter().enumerate() {
        let name = format!("lantern_net_group_{suffix}");
        let mut lines = String::new();
        for (group, values) in NETWORK_GROUP_NAMES.iter().zip(&sample.network_groups) {
            if let Some(value) = values[index].filter(|value| value.is_finite()) {
                let label = group.to_lowercase().replace('-', "");
                let _ = writeln!(lines, "{name}{{group=\"{label}\"}} {value}");
            }
        }
        if !lines.is_empty() {
            let _ = write!(
                out,
                "# HELP {name} {help} by interface group.\n# TYPE {name} gauge\n{lines}"
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lantern::model::ProcessUsage;

    #[test]
    fn renders_present_readings_and_omits_missing_ones() {
        let mut sample = SystemSample::new(1_800_000_000);
        sample.cpu_percent = Some(12.5);
        sample.memory_used = Some(3_000_000_000);
        sample.network_rx_rate = Some(1234.5);
        sample.disk_read_rate = Some(0.0);
        sample.load_5 = Some(f64::NAN);
        sample.network_groups[1][0] = Some(500.0);
        sample.network_groups[1][2] = Some(0.5);
        sample.network_groups[3][1] = Some(f64::INFINITY);
        sample.top_cpu = Some(ProcessUsage {
            pid: 1,
            name: "secret-name".into(),
            start_ticks: 0,
            usage: 1.0,
        });
        let text = render(&sample);
        for line in [
            "# TYPE lantern_up gauge\nlantern_up 1\n",
            "lantern_last_sample_timestamp_seconds 1800000000\n",
            "lantern_cpu_usage_percent 12.5\n",
            "lantern_memory_used_bytes 3000000000\n",
            "lantern_net_rx_bytes_per_second 1234.5\n",
            "lantern_disk_read_bytes_per_second 0\n",
            "lantern_net_group_rx_bytes_per_second{group=\"wifi\"} 500\n",
            "lantern_net_group_rx_errors_per_second{group=\"wifi\"} 0.5\n",
        ] {
            assert!(text.contains(line), "missing {line:?} in {text}");
        }
        // Missing, non-finite, and per-process data never appear, not even as zero.
        for absent in [
            "ethernet",
            "unknown",
            "tx_errors",
            "load1",
            "load5",
            "swap",
            "gpu",
            "temperature",
            "secret-name",
        ] {
            assert!(!text.contains(absent), "unexpected {absent:?} in {text}");
        }
    }

    #[test]
    fn empty_sample_still_reports_liveness() {
        let text = render(&SystemSample::new(7));
        assert_eq!(text.matches("# TYPE").count(), 2);
        assert!(text.contains("lantern_last_sample_timestamp_seconds 7\n"));
    }
}
