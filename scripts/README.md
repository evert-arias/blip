# `blip` Benchmark & Regression Harness

`scripts/benchmark.py` runs `blip` sequentially against established speedtest CLIs across macOS, Linux, and Windows, recording throughput, MB transferred, latency, runtime, and git/version metadata for accuracy and regression tracking.

---

## TL;DR

```bash
# 1. Build release binary
cargo build --release

# 2. Run a 3-round comparison across all installed tools
python3 scripts/benchmark.py --rounds 3 --tag "home-fiber"

# 3. Compare recorded blip versions over time
python3 scripts/benchmark.py --compare-versions
```

Outputs are saved locally (gitignored, never committed to GitHub) to:
- `benchmarks/results.jsonl` — full raw + summary history per session
- `benchmarks/latest.md` — Markdown report of the latest run
- `benchmarks/report.html` — self-contained interactive HTML dashboard (open directly in any browser)

> [!WARNING]
> **Data Usage Notice:** Each benchmark round runs a full download + upload test on **every** selected tool. On a 50 Mbps link, 1 round across 4 tools transfers ~500–600 MB; on a 1 Gbps link, 1 round can transfer **2–5+ GB** (multiplied by `--rounds`). Avoid running large `--rounds` on metered or capped mobile/hotspot plans. The script prints and records the exact **Total Data Used (MB ↓ + MB ↑)** at the end of every run.

---

## Installing Reference CLIs

The script requires **Python 3.10+** (standard library only, zero `pip` packages) and automatically skips any CLI that isn't installed.

### macOS
```zsh
# Apple networkQuality is already built-in (/usr/bin/networkQuality)
brew tap teamookla/speedtest && brew install teamookla/speedtest/speedtest
npm install -g fast-cli          # optional: Netflix Fast CLI
brew install librespeed/tap/librespeed-cli  # optional: LibreSpeed CLI
```

### Linux (Debian / Ubuntu / Arch / etc.)
```bash
# Ookla Speedtest CLI (see https://www.speedtest.net/apps/cli)
# Or via package manager / tarball, plus:
npm install -g fast-cli
```

### Windows (PowerShell)
```powershell
# Ookla Speedtest CLI
winget install Ookla.Speedtest.CLI
# Optional: Netflix Fast CLI
npm install -g fast-cli
```
*(Note: `networkQuality` is macOS-only and is automatically skipped on Linux and Windows.)*

---

## How the Harness Works

1. **Sequential Execution:** Tools never run concurrently (which would split bandwidth). They run one after another with a `--cooldown` pause (default `3s`) so TCP queues drain.
2. **Interleaved Rounds (`--rounds N`):** Running `Round 1: blip → speedtest → ...`, `Round 2: ...` and taking **medians** prevents transient Wi-Fi or ISP bursts from skewing a single comparison.
3. **Metrics Captured:**
   - **Down / Up (Mbps):** Median throughput and `% Δ` relative to the reference tool (`speedtest` if available, otherwise `networkQuality` / `fast` / `librespeed-cli`).
   - **Down MB / Up MB:** Total megabytes transferred during each phase (when reported by the tool).
   - **Ping (ms) & Jitter (ms):** Idle latency and jitter.
   - **Time (s):** Wall-clock runtime of the CLI invocation.
   - **Streams & System Load:** Concurrency (`streams` for `blip`, `dl_flows`/`ul_flows` for `networkQuality` when reported), average **CPU %**, **CPU time (s)**, and **Peak RAM (MB)** per process (measured via `os.wait4` / `rusage` on macOS & Linux; `--` on Windows).
   - **Environment & Connection:** `blip` version, `git` SHA & branch, OS/arch, ISP, location, interface, VPN, and edge node (so runs across Wi-Fi, Ethernet, 5G hotspot, or VPN are tracked separately).

---

## Sample Output (Illustrative Example)

Running `python3 scripts/benchmark.py --rounds 3 --tag "home-fiber-1g"` produces a terminal table and `benchmarks/latest.md` like:

```markdown
# `blip` Benchmark Report

- **Timestamp:** `2026-12-21T13:30:00+00:00`
- **blip Version:** `0.9.0` (`29-adaptive-multistream-engine` @ `40a5d46`)
- **OS:** `Darwin arm64` | **ISP:** `Example Fiber (AS64500)` | **Location:** `Mumbai, MH, IN`
- **Interface:** `Ethernet (en5)` | **VPN:** `none` | **Edge:** `BOM (Mumbai, IN)`
- **Rounds:** `3` | **Reference:** `speedtest` | **Tag:** `home-fiber-1g`

| Tool | Runs | Down (Mbps) | Δ Down | Down MB | Up (Mbps) | Δ Up | Up MB | Ping (ms) | Time (s) | Server |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| `blip` | 3 | 892.40 | -1.4% | 884.2 | 865.10 | -2.1% | 842.0 | 8.40 | 18.62 | speed.cloudflare.com (Anycast) |
| `speedtest` | 3 | 905.10 | ref | 1120.5 | 883.70 | ref | 980.4 | 4.20 | 24.15 | Example ISP (Mumbai) |
| `networkQuality` | 3 | 878.30 | -3.0% | -- | 840.50 | -4.9% | -- | 19.50 | 32.40 | Apple networkQuality |
| `fast` | 3 | 840.00 | -7.2% | -- | 790.00 | -10.6% | -- | 11.00 | 29.80 | Netflix Fast (OCA) |
```

And `--compare-versions` groups recorded sessions by both `blip` version and network connection:

```markdown
=== blip Version & Connection Comparison ===
| Version (Git) | Connection | Sessions | blip ↓ Mbps | blip ↑ Mbps | Ref ↓ Mbps | Ref ↑ Mbps | Δ ↓ | Δ ↑ |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 0.9.0 (40a5d46) | Example Fiber (AS64500) (Ethernet (en5)) | 2 | 892.40 | 865.10 | 905.10 | 883.70 | -1.4% | -2.1% |
| 0.9.0 (40a5d46) | Mobile 5G (AS64501) (Wi-Fi (en0) + utun4) | 1 | 142.30 | 38.40 | 148.10 | 40.20 | -3.9% | -4.5% |
```

---

## Common Workflows

```bash
# Quick 1-round check with custom blip flags
python3 scripts/benchmark.py --rounds 1 --blip-args "--duration 4" --tag "quick"

# Run only blip and Ookla speedtest
python3 scripts/benchmark.py --rounds 3 --tools blip,speedtest --tag "gigabit-eth"

# Test against a specific server or stream count
python3 scripts/benchmark.py --rounds 2 --blip-args "--streams 8 --duration 10"

# A/B compare a baseline binary (e.g. v0.8.1) against current release build
python3 scripts/benchmark.py --rounds 3 --baseline-bin /path/to/blip-0.8.1 --tag "ab-test"

# View cross-version accuracy table from benchmarks/results.jsonl
python3 scripts/benchmark.py --compare-versions

# Regenerate and open the interactive HTML dashboard
python3 scripts/benchmark.py --report
open benchmarks/report.html   # macOS (xdg-open on Linux, start on Windows)
```

---

## CLI Options

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--tools` | all 5 | Comma-separated subset (`blip,speedtest,networkQuality,fast,librespeed-cli`) |
| `--rounds` | `1` | Number of interleaved rounds |
| `--cooldown` | `3` | Seconds to wait between tool runs |
| `--timeout` | `120` | Per-tool timeout in seconds |
| `--blip-bin` | `target/release/blip(.exe)` | Path to `blip` binary under test |
| `--baseline-bin` | — | Optional second `blip` binary for A/B comparison |
| `--blip-args` | `""` | Extra arguments passed to `blip` (e.g. `"--duration 8 --streams 6"`) |
| `--tag` | `""` | Environment tag (e.g. `wifi`, `vpn`, `fiber-1g`) |
| `--notes` | `""` | Free-form notes saved in `results.jsonl` |
| `--out` | `benchmarks/results.jsonl` | Custom JSONL output path |
| `--compare-versions` | `false` | Print version-by-version summary from `results.jsonl` and exit |
| `--report` | `false` | Regenerate `benchmarks/report.html` from `results.jsonl` and exit |
