# Prometheus and Grafana

Lantern has no server by default. To feed Prometheus, enable the optional endpoint
on the collector. Prometheus scrapes it and stores the numbers; Grafana reads them
from Prometheus. Lantern's own history (about seven days, with events and culprit
processes) stays in its local database either way.

```text
Lantern /metrics  <-- scrape every 5s --  Prometheus (stores)  <-- queries --  Grafana
```

## Enable the endpoint

```sh
lantern --collect --metrics-addr 100.x.y.z:9101   # your Tailscale IP
```

For the systemd service, run `systemctl --user edit lantern.service` and override
`ExecStart=` (first an empty `ExecStart=` line, then
`ExecStart="%h/.local/bin/lantern" --collect --metrics-addr 100.x.y.z:9101`), then
`systemctl --user restart lantern.service`. This override is untested.

- Only `GET /metrics` is served. Everything else is 404, and it returns 503 until the
  first sample exists.
- A scrape reads the latest in-memory sample. It never measures or reads SQLite.
- If the address cannot be bound (for example Tailscale is not up yet), the collector
  logs a warning, keeps sampling, and retries every 30 seconds.
- There is no authentication or TLS. Bind to a private address such as the Tailscale
  IP, never `0.0.0.0`.

## Metrics

All are gauges. A missing reading is omitted, never reported as 0. No process names or
other per-process data are exposed, on purpose: changing labels would create
high-cardinality series.

| Metric | Meaning |
| --- | --- |
| `lantern_up` | Always 1 while the endpoint answers |
| `lantern_last_sample_timestamp_seconds` | Unix time of the latest sample |
| `lantern_cpu_usage_percent`, `lantern_load1`, `lantern_load5`, `lantern_load15` | CPU and load |
| `lantern_memory_used_bytes`, `lantern_memory_total_bytes` | RAM |
| `lantern_swap_used_bytes`, `lantern_swap_total_bytes` | Swap |
| `lantern_net_rx_bytes_per_second`, `lantern_net_tx_bytes_per_second` | Network, excluding loopback |
| `lantern_net_group_{rx,tx}_bytes_per_second`, `..._{rx,tx}_errors_per_second`, `..._{rx,tx}_drops_per_second` | Per network group, label `group="ethernet\|wifi\|virtual\|unknown"` |
| `lantern_disk_read_bytes_per_second`, `lantern_disk_write_bytes_per_second` | Disk |
| `lantern_cpu_temperature_celsius` | CPU temperature |
| `lantern_gpu_utilisation_percent`, `lantern_gpu_temperature_celsius`, `lantern_gpu_memory_used_bytes`, `lantern_gpu_memory_total_bytes` | NVIDIA GPU, when available |

Network and disk values are rates over the last five seconds, not counters.

## Prometheus

Scrape every 5 seconds. Lantern takes a sample every 5 seconds and the endpoint only
holds the latest one, so a slower scrape skips samples and can miss short spikes.

```yaml
scrape_configs:
  - job_name: lantern
    scrape_interval: 5s
    static_configs:
      - targets: ['100.x.y.z:9101']
```

Prometheus keeps data for 15 days by default. For longer history, start it with
`--storage.tsdb.retention.time=180d`. A machine that is off, or unreachable over
Tailscale, leaves a gap that is not filled in later.

## Grafana

Add Prometheus as a data source, then build panels from the metrics above. Two useful
alert rules (Grafana alerting on the Prometheus data source):

- **Collector down:** `up{job="lantern"} == 0`
- **Collector alive but not sampling:** `time() - lantern_last_sample_timestamp_seconds`
  above 60. The endpoint keeps serving the last sample if sampling stalls, so this
  catches what `up` cannot.

## What was tested

The text output of `/metrics` was checked with `curl`, including 404, 503, bind
retry, and the NVIDIA GPU gauges. A real Prometheus or Grafana, the systemd override,
and a Tailscale address were not tested.
