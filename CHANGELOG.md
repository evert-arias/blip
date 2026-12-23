# Changelog

All notable changes to `blip` are documented in this file.

## [v0.10.0]

### Added
- **Bufferbloat Soak Mode (`[B]` / `--bufferbloat`) & `blip Score` (`A+`–`F`):** Waveform-aligned grading on loaded latency delta (`+Δ ms`) with `p95` tail-spike alerts, local gateway probing (`Likely local`, `Likely upstream`, `Mixed`, `Clean`), and transparent App Readiness ratings (`Web/4K`, `Calls`, `Gaming`, `SSH/RDP`).
- **Export & Privacy Redaction (`[E]` / `--export` / `--history --csv|--md`):** Export selected, visible, or all runs to CSV, JSON, or Markdown with atomic writes, clipboard copy, and standardized privacy masking (`null` in JSON, blank in CSV, `` `******` `` in Markdown).
- **Upgraded `HISTORY` Browser:** Responsive columns, live in-memory test row with failed-state feedback, `[o]`/`[O]` sorting, `[f]`/`[/]`/`[Ctrl+F]` filtering with `@field:value` autocomplete (`@type:bloat`/`normal`) and `#id` jump.
- **Themes, Glyphs, & Help Overhaul:** 10 built-in themes (`[C]`), `[N]` glyph modes (`Unicode` / `Nerd Font` / `ASCII`), `[W]` text weight (`Crisp` / `Soft` / `Light`), and tabbed `[?]` Help & Guide (`Keys`, `Metrics`, `Tips & CLI`).
- **In-App Release Notes & Changelog (`[U]` / `--check-update --open` / `--changelog`):** View release notes directly in the update modal or CLI and open the GitHub Release page in one keypress.

### Fixed & Improved
- **Core Engine Accuracy & Reliability:**
  - Warm HTTP/1.1 keep-alive reuse for idle warmup + 10 latency probes and Cloudflare `Server-Timing` (`cfRequestDuration`) subtraction on idle and loaded RTTs.
  - Exact throughput timing snapshotted before worker teardown grace wait, incompressible upload payloads, throughput-scaled POST chunks (`512 KB`–`16 MB`), wire-drain stream scaling, and slow-start exclusion on early-capped multi-gigabit downloads.
  - Automatic HTTP packet-loss fallback when ICMP is 100% blocked, locale-agnostic Windows `ping` parsing, cancellable `LC_ALL=C` Unix `ping` (`20`/`25` probes), and lowest-metric Linux route selection.
  - `5s` loaded latency probe timeout with timeout tracking, Hyndman & Fan Type 7 linear-interpolated `p95`, true even-length medians, directional/mixed gateway diagnosis, and persisted/displayed loaded jitter.
- **Change Server Reliability:** Fixed Hetzner `StaticHttp` nodes (rate-limit-free `/` ping, `/1GB.bin` plain streaming download avoiding `416`/`429`, `speed.cloudflare.com/__up` upload with 64 KB `postman-echo.com` fallback), removed rate-limited `ovh-rbx`, fixed TUI server display race on startup and switching back to Cloudflare, persisted actual fallback `server_id`, and expanded country detection.
- **Cross-Platform Update Channels & CLI Polish:** Fixed Windows path detection and PowerShell upgrade command (`install.ps1`), added symlink canonicalization for Homebrew, added `pip` (virtualenv-safe), `uv`, `pnpm`, and `scoop` install channel detection, guarded headless Linux browser opens, and enclosed all `BLIP SUMMARY` rows inside auto-sized rounded borders.
- **Standalone Installer Hardening & Multi-Shell `PATH` Setup (`install.sh` / `install.ps1`):** Automatically and idempotently configures `PATH` across `bash`, `zsh`, `fish` (`conf.d/blip.fish`), and POSIX `sh` with `--no-modify-path` / `BLIP_NO_MODIFY_PATH` opt-out and clean `--uninstall` reversal ([#33](https://github.com/picogeeks/blip/issues/33)), plus single-quoted dotfile injection guards, atomic in-use binary upgrades, and hardened `wget`/TLS 1.2/`SHA256SUMS` verification.

## [v0.9.0]

### Added
- **Adaptive Multi-Stream Engine:** Time-bounded transfers (`Quick 4s` / `Standard 8s` / `Extended 12s`) with dynamic `2`–`8` parallel streams, 100ms atomic sampling, warmup exclusion, and 10% trimmed mean.
- **Static Linux `musl` Release Binaries:** Zero runtime glibc dependencies on Linux `x86_64` and `aarch64`.

## [v0.8.1]

### Added
- **Server & Country Selection (`[G]` / `--server` / `--country` / `--list-servers`):** Choose built-in nodes, cached LibreSpeed servers, or custom endpoints in `~/.blip/config.json`, plus `--expect-edge` Anycast monitoring.

## [v0.8.0]

### Added
- **Latency Distribution, Jitter, Packet Loss, & Loaded Latency:** Added min/max RTT, intra-run jitter, ICMP/HTTP packet loss, and concurrent loaded latency measurements across TUI, CLI, and SQLite.
- **Windows Support:** Native `x86_64` Windows binary, PowerShell installer (`install.ps1`), and Windows interface/ping detection.
