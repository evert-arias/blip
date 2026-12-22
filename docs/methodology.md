# `blip` Methodology, **`blip Score`**, & Formulas

This document explains exactly how `blip` measures throughput, latency, jitter, packet loss, **bufferbloat (`blip Score`)**, and **app readiness ratings** — with zero black boxes.

You can also view a compact summary directly in the terminal with `blip --explain` or by pressing **`?`** inside the TUI (or inside the Run Details modal).

---

## 1. Plain-English Glossary

- **Idle Latency (Ping):** Round-trip time (ms) for a tiny request when the network is quiet.
- **Jitter:** Average bounce between consecutive ping samples (`mean(|RTT[i] - RTT[i-1]|)`). High jitter causes robotic voice and choppy video calls.
- **Packet Loss:** Percentage of probes that never returned. Uses ICMP `ping` when available (with HTTP probe fallback).
- **Loaded Latency:** Round-trip time measured *while* download or upload is running at full saturation.
- **Bufferbloat (`+Δ ms`):** Extra latency added by full router, modem, or ISP queues under load:
  ```text
  down_bloat_ms = max(0, down_loaded_ms - idle_ping_ms)
  up_bloat_ms   = max(0, up_loaded_ms   - idle_ping_ms)
  ```
- **`p95` (95th Percentile):** Sort all loaded RTT samples ascending and take the value at `ceil(0.95 × n) - 1`. Shows how bad real lag spikes feel while ignoring the single worst freak glitch.

---

## 2. Throughput Measurement

- **Adaptive Multi-Stream Concurrency:** Starts each phase with `2` parallel TLS/HTTP streams and scales after `0.6s` based on observed throughput (`2` for `<15 Mbps`, `4` for `15–100`, `6` for `100–500`, `8` for `>=500`). Override with `--streams N`.
- **Time-Bounded Phases:** Runs `Quick (4s)`, `Standard (8s, default)`, or `Extended (12s)` per phase (override with `--duration SECS`), bounded by safety byte ceilings (`500 MB / 1 GB / 2 GB` down, `250 MB / 500 MB / 1 GB` up; override with `--max-bytes MB`).
- **Download:** Samples aggregate bytes every `100ms` via lock-free atomic counters, excludes the initial `1.2s` TCP slow-start warmup (when `>= 1.5s` of steady-state data exists), keeps `0.0` draining ticks, and computes a **10% trimmed mean**.
- **Upload:** Computes `(final_bytes - warmup_bytes) * 8 / (total_secs - warmup_secs)` after `t >= 1.2s` so chunked TCP writes are immune to both socket-buffer bursts and draining pauses.

---

## 3. **`blip Score`** (Bufferbloat Grade: `A+` to `F`)

`blip Score` is aligned with **Waveform's bufferbloat thresholds**, using whichever direction is **worse**:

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

Each category is rated **Good (`●`)**, **Fair (`◐`)**, or **Poor (`○`)**, showing the **exact limiting metric** when below Good:

| Category | Good (`●`) | Fair (`◐`) | Poor (`○`) |
| :--- | :--- | :--- | :--- |
| **Web / 4K** | `down ≥ 25 Mbps`, `loss ≤ 1.0%` | `down ≥ 10 Mbps`, `loss ≤ 3.0%` | Otherwise |
| **Calls** | `down ≥ 5`, `up ≥ 3`, `bloat < 60 ms`, `jitter < 25 ms`, `loss < 1%` | `down ≥ 2`, `up ≥ 1`, `bloat < 150 ms`, `jitter < 50 ms`, `loss < 2.5%` | Otherwise |
| **Gaming** | `idle < 50 ms`, `bloat < 30 ms`, `jitter < 15 ms`, `loss = 0%` | `idle < 90 ms`, `bloat < 60 ms`, `jitter < 30 ms`, `loss < 1%` | Otherwise |
| **SSH / RDP** | `bloat < 30 ms`, `p95_bloat < 60 ms`, `jitter < 20 ms`, `loss < 0.5%` | `bloat < 80 ms`, `p95_bloat < 150 ms`, `jitter < 40 ms`, `loss < 1.5%` | Otherwise |

*(When `p95` is not available — e.g., legacy history rows — `SSH / RDP` falls back to median `bloat`.)*

---

## 5. What To Do If Your Grade Is `C`, `D`, or `F`

1. **Test over Ethernet** — Wi-Fi airtime contention frequently causes latency spikes that look like bufferbloat.
2. **Test without VPN** — encrypted tunnels add latency and can introduce queueing overhead.
3. **Enable SQM / CAKE** on your router (available on OpenWrt, UniFi, and many modern routers) to keep queues small under full load.
