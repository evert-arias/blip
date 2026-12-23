# `blip` Methodology, **`blip Score`**, & Formulas

This document explains exactly how `blip` measures throughput, latency, jitter, packet loss, **bufferbloat (`blip Score`)**, and **app readiness ratings** — with zero black boxes.

You can also view a compact summary directly in the terminal with `blip --explain` or by pressing **`?`** inside the TUI (or inside the Run Details modal).

---

## 1. Plain-English Glossary

- **Idle Latency (Ping):** Median round-trip time (ms) across 10 timed HTTP probes on a warmed keep-alive TLS connection when the network is quiet. On Cloudflare endpoints, server processing time (`Server-Timing: cfRequestDuration`) is subtracted so the figure reflects network RTT.
- **Jitter:** Average bounce between consecutive ping samples (`mean(|RTT[i] - RTT[i-1]|)`). High jitter causes robotic voice and choppy video calls.
- **Packet Loss:** Percentage of probes that never returned. Uses OS ICMP `ping` (`20` probes normally, `25` in bufferbloat soak mode on macOS/Linux) when reachable, automatically falling back to HTTP probe loss if ICMP is blocked or unavailable.
- **Loaded Latency:** Round-trip time measured *while* download or upload is running at full saturation (with a `5s` probe timeout so severe bufferbloat spikes are captured rather than silently dropped, and `Server-Timing` subtracted on Cloudflare).
- **Bufferbloat (`+Δ ms`):** Extra latency added by full router, modem, or ISP queues under load:
  ```text
  down_bloat_ms = max(0, down_loaded_median_ms - idle_ping_ms)
  up_bloat_ms   = max(0, up_loaded_median_ms   - idle_ping_ms)
  ```
- **`p95` (95th Percentile):** Sort steady-state loaded RTT samples ascending and take the linearly interpolated 95th percentile (`pos = 0.95 × (n - 1)`, Hyndman & Fan Type 7 — matching NumPy/R/Excel `PERCENTILE.INC`). Shows how bad real lag spikes feel while ignoring the single worst freak glitch.

---

## 2. Throughput Measurement

- **Adaptive Multi-Stream Concurrency:** Starts each phase with `2` parallel TLS/HTTP streams and scales dynamically (`2` for `<15 Mbps`, `4` for `15–100`, `6` for `100–500`, `8` for `>=500`) after initial ramp-up (`0.6s` + a second check at `1.6s` on download; wire-drain check at `0.7s` + `1.8s` on upload so initial socket-buffer bursts don't over-scale slow links). Override with `--streams N`.
- **Time-Bounded Phases:** Runs `Quick (4s)`, `Standard (8s, default)`, or `Extended (12s)` per phase (override with `--duration SECS`), bounded by safety byte ceilings (`500 MB / 1 GB / 2 GB` down, `250 MB / 500 MB / 1 GB` up; override with `--max-bytes MB`). Bufferbloat soak mode (`--bufferbloat` / `[B]`) enforces at least `12s` and `Extended` byte ceilings unless `--max-bytes` is explicitly set.
- **Download:** Samples aggregate bytes every `100ms` via lock-free atomic counters (excluding connection/TTFB setup), excludes the initial `1.2s` TCP slow-start warmup (extended to `2.2s` if streams scale up mid-run), keeps `0.0` draining ticks, and computes a **10% trimmed mean**.
- **Upload:** Sends incompressible pseudo-random payloads with throughput-scaled HTTP POST chunks (`512 KB → 1 MB → 4 MB → 8 MB → 16 MB`) and computes steady-state throughput `(final_bytes - warmup_bytes) * 8 / (total_secs - warmup_secs)` after warmup so steady-state socket-buffer fill cancels out (falling back to HTTP-acknowledged bytes on short runs).

---

## 3. **`blip Score`** (Bufferbloat Grade: `A+` to `F`)

`blip Score` uses **Waveform's bufferbloat grade cutoffs** applied to the **median** added latency (`+Δ ms`) in whichever direction is **worse** (whereas Waveform grades on mean added latency, `blip` grades on outlier-resistant median and separately flags `tail_spike` when `p95` added latency exceeds `max(2.5 × median_bloat, median_bloat + 40 ms)` and `>= 60 ms`):

```text
grade_basis_ms = max(down_bloat_ms, up_bloat_ms)
```

| **blip Score** | Added Latency (`+Δ ms`) | Meaning |
| :---: | :---: | :--- |
| **`A+`** | `< 5 ms` | Rock-solid under load — virtually zero queueing delay |
| **`A`** | `5 – 29 ms` | Excellent — smooth gaming, calls, and remote work |
| **`B`** | `30 – 59 ms` | Good — minor spikes possible under full saturation |
| **`C`** | `60 – 199 ms` | Fair — noticeable lag during big downloads/uploads |
| **`D`** | `200 – 399 ms` | Poor — calls and games likely stutter under load |
| **`F`** | `≥ 400 ms` | Severe bufferbloat — heavy queueing delay under load |

---

## 4. App Readiness Ratings

Each category is rated **Good (`●`)**, **Fair (`◐`)**, or **Poor (`○`)**, showing the **exact limiting metric** when below Good (and disclosing `bloat n/a` if loaded latency wasn't measured):

| Category | Good (`●`) | Fair (`◐`) | Poor (`○`) |
| :--- | :--- | :--- | :--- |
| **Web / 4K** | `down ≥ 25 Mbps`, `loss ≤ 1.0%` | `down ≥ 10 Mbps`, `loss ≤ 3.0%` | Otherwise |
| **Calls** | `down ≥ 5`, `up ≥ 3`, `idle < 150 ms`, `bloat < 60 ms`, `jitter < 25 ms`, `loss < 1%` | `down ≥ 2`, `up ≥ 1`, `idle < 250 ms`, `bloat < 150 ms`, `jitter < 50 ms`, `loss < 2.5%` | Otherwise |
| **Gaming** | `down ≥ 5`, `up ≥ 1`, `idle < 50 ms`, `bloat < 30 ms`, `p95_bloat < 60 ms`, `jitter < 15 ms`, `loss = 0%` | `down ≥ 2`, `up ≥ 0.5`, `idle < 90 ms`, `bloat < 60 ms`, `p95_bloat < 120 ms`, `jitter < 30 ms`, `loss < 1%` | Otherwise |
| **SSH / RDP** | `idle < 100 ms`, `bloat < 30 ms`, `p95_bloat < 60 ms`, `jitter < 20 ms`, `loss < 0.5%` | `idle < 200 ms`, `bloat < 80 ms`, `p95_bloat < 150 ms`, `jitter < 40 ms`, `loss < 1.5%` | Otherwise |

*(When `p95` is not available — e.g., legacy history rows — `Gaming` and `SSH / RDP` fall back to median `bloat`.)*

---

## 5. Gateway Diagnosis & What To Do If Your Grade Is `C`, `D`, or `F`

In bufferbloat soak mode (`--bufferbloat` or `[B]` in the TUI), `blip` also pings your local default gateway in parallel during download and upload, comparing the gateway's steady-state bloat against the same direction's internet bloat to distinguish **Likely local** (Wi-Fi/router queue), **Likely upstream** (modem/ISP queue), and **Mixed** (both local and upstream adding significant delay). *(Note: some consumer routers deprioritize ICMP replies to their own CPU under heavy forwarding load, which can make local gateway pings appear higher than forwarded latency.)*

1. **Test over Ethernet** — Wi-Fi airtime contention frequently causes latency spikes that look like bufferbloat.
2. **Test without VPN** — encrypted tunnels add latency and can introduce queueing overhead.
3. **Enable SQM / CAKE** on your router (available on OpenWrt, UniFi, and many modern routers) to keep queues small under full load.
