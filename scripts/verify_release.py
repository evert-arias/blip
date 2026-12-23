#!/usr/bin/env python3
"""
Automated end-to-end verifier for blip's Update/Changelog and Change Server systems.

Tests the compiled `blip` binary in isolated temp directories without needing to
install older versions or touch ~/.blip.

Usage:
    python3 scripts/verify_release.py                 # offline checks + local mock servers (~5s)
    python3 scripts/verify_release.py --live          # also run live Cloudflare/Hetzner/LibreSpeed checks
    python3 scripts/verify_release.py --bin ./target/release/blip
"""

from __future__ import annotations

import argparse
import http.server
import json
import os
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
from pathlib import Path
from typing import Any


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BIN = REPO_ROOT / "target" / "release" / ("blip.exe" if os.name == "nt" else "blip")


class ThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class MockSpeedHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    PAYLOAD = bytes((i * 31 + 17) & 0xFF for i in range(131_072))

    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        return

    def do_HEAD(self) -> None:  # noqa: N802
        # Mimic Hetzner nginx behavior: refuse HEAD on static files.
        self.send_response(405)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self) -> None:  # noqa: N802
        path = self.path.split("?", 1)[0]
        if path in ("/", "/empty.php"):
            body = b"ok"
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "keep-alive")
            self.end_headers()
            self.wfile.write(body)
            return
        if path in ("/garbage.php", "/100MB.bin", "/1GB.bin"):
            if path in ("/100MB.bin", "/1GB.bin") and self.headers.get("Range"):
                # Verify plain streaming GET is used for StaticHttp downloads (no Range 416).
                if self.headers.get("Range", "").lower() == "bytes=0-0":
                    self.send_response(206)
                    self.send_header("Content-Length", "1")
                    self.send_header("Content-Range", f"bytes 0-0/{len(self.PAYLOAD)}")
                    self.send_header("Connection", "keep-alive")
                    self.end_headers()
                    self.wfile.write(b"x")
                    return
                self.send_response(416)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(self.PAYLOAD)))
            self.send_header("Connection", "close")
            self.end_headers()
            try:
                self.wfile.write(self.PAYLOAD)
            except BrokenPipeError:
                pass
            return
        self.send_response(404)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_POST(self) -> None:  # noqa: N802
        length = int(self.headers.get("Content-Length", "0"))
        remaining = length
        while remaining > 0:
            chunk = self.rfile.read(min(remaining, 65_536))
            if not chunk:
                break
            remaining -= len(chunk)
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.send_header("Connection", "close")
        self.end_headers()


def run_blip(
    blip_bin: Path,
    args: list[str],
    home_dir: Path,
    extra_env: dict[str, str] | None = None,
    timeout: int = 45,
) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    env["HOME"] = str(home_dir)
    env["XDG_CONFIG_HOME"] = str(home_dir / ".config")
    # Clean any ambient fake env vars unless explicitly set for this check.
    for key in (
        "BLIP_NO_UPDATE_CHECK",
        "BLIP_UPDATE_INTERVAL",
        "BLIP_UPDATE_FAKE_LATEST",
        "BLIP_UPDATE_FAKE_CHANNEL",
        "BLIP_UPDATE_FAKE_NOTES",
        "BLIP_CONFIG",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ):
        env.pop(key, None)
    if extra_env:
        env.update(extra_env)
    return subprocess.run(
        [str(blip_bin), *args],
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
    )


class Verifier:
    def __init__(self, blip_bin: Path) -> None:
        self.blip_bin = blip_bin
        self.passed = 0
        self.failed = 0

    def check(self, name: str, cond: bool, detail: str = "") -> None:
        if cond:
            self.passed += 1
            print(f"  [PASS] {name}")
        else:
            self.failed += 1
            msg = f" — {detail}" if detail else ""
            print(f"  [FAIL] {name}{msg}", file=sys.stderr)

    def run_offline_suite(self) -> None:
        with tempfile.TemporaryDirectory(prefix="blip-verify-") as tmp:
            home = Path(tmp)
            print("=== 1. Version, Changelog & Offline Doctor ===")
            res = run_blip(self.blip_bin, ["--version"], home)
            self.check("--version exits 0", res.returncode == 0, res.stderr)
            installed_ver = res.stdout.strip().split()[-1] if res.stdout.strip() else ""
            self.check("--version prints semver", bool(installed_ver), res.stdout)

            cl_json = run_blip(self.blip_bin, ["--changelog", "--json"], home)
            self.check("--changelog --json exits 0", cl_json.returncode == 0, cl_json.stderr)
            cl_data = json.loads(cl_json.stdout)
            self.check(
                "--changelog --json embeds current_notes",
                bool(cl_data.get("current_notes")) and cl_data.get("version") == installed_ver,
                str(cl_data.keys()),
            )

            doc = run_blip(self.blip_bin, ["--doctor", "--offline", "--json"], home)
            self.check("--doctor --offline --json exits 0", doc.returncode == 0, doc.stderr)
            doc_data = json.loads(doc.stdout)
            self.check("--doctor reports ok=true", doc_data.get("ok") is True, doc.stdout)

            print("\n=== 2. Update Notification Across All 10 Install Channels ===")
            expected_snippets = {
                "standalone": "install.ps1" if os.name == "nt" else "install.sh",
                "homebrew": "brew upgrade blip-speedtest",
                "pipx": "pipx upgrade blip-speedtest",
                "uv": "uv tool upgrade blip-speedtest",
                "aur": "yay -Syu blip-speedtest-bin",
                "pip": "pip install --upgrade blip-speedtest",
                "npm": "npm install -g @picogeeks/blip-speedtest@latest",
                "scoop": "scoop update blip",
                "cargo": "cargo install blip-speedtest --force",
                "source": "git pull && cargo build --release",
            }
            for chan, snippet in expected_snippets.items():
                up = run_blip(
                    self.blip_bin,
                    ["--check-update", "--json"],
                    home,
                    extra_env={
                        "BLIP_UPDATE_FAKE_LATEST": "v99.0.0",
                        "BLIP_UPDATE_FAKE_CHANNEL": chan,
                        "BLIP_UPDATE_FAKE_NOTES": "### Added\n- Automated test release",
                    },
                )
                data = json.loads(up.stdout) if up.returncode == 0 else {}
                ok = (
                    up.returncode == 0
                    and data.get("update_available") is True
                    and data.get("channel") == chan
                    and snippet in str(data.get("upgrade_command", ""))
                    and "--user" not in str(data.get("upgrade_command", ""))
                    and "Automated test release" in str(data.get("release_notes", ""))
                    and str(data.get("url", "")).endswith("/tag/v99.0.0")
                )
                self.check(f"channel '{chan}' newer update JSON", ok, up.stdout or up.stderr)

            # Older tag than installed must NOT show the older tag's notes as current
            older = run_blip(
                self.blip_bin,
                ["--check-update", "--json"],
                home,
                extra_env={
                    "BLIP_UPDATE_FAKE_LATEST": "v0.1.0",
                    "BLIP_UPDATE_FAKE_CHANNEL": "homebrew",
                    "BLIP_UPDATE_FAKE_NOTES": "OLD_NOTES_SHOULD_NOT_SHOW",
                },
            )
            older_data = json.loads(older.stdout)
            self.check(
                "installed > latest uses embedded changelog instead of old notes",
                older.returncode == 0
                and older_data.get("update_available") is False
                and "OLD_NOTES_SHOULD_NOT_SHOW" not in str(older_data.get("release_notes", ""))
                and bool(older_data.get("release_notes")),
                older.stdout,
            )

            # Headless Linux --open must report opened=false instead of false positive
            if sys.platform.startswith("linux") and "WSL_DISTRO_NAME" not in os.environ:
                opened = run_blip(
                    self.blip_bin,
                    ["--check-update", "--open", "--json"],
                    home,
                    extra_env={"BLIP_UPDATE_FAKE_LATEST": "v99.0.0"},
                )
                opened_data = json.loads(opened.stdout)
                self.check(
                    "headless Linux --open reports opened=false (no DISPLAY/WAYLAND)",
                    opened.returncode == 0 and opened_data.get("opened") is False,
                    opened.stdout,
                )

            print("\n=== 3. Built-in Server Catalog & Local Mock Server Switching ===")
            ls_res = run_blip(self.blip_bin, ["--list-servers", "--offline", "--json"], home)
            self.check("--list-servers --offline --json exits 0", ls_res.returncode == 0, ls_res.stderr)
            ls_data = json.loads(ls_res.stdout)
            servers = ls_data.get("servers", [])
            ids = {s["id"] for s in servers}
            self.check(
                "built-in servers contain cloudflare + 6 hetzner and no ovh-rbx",
                "cloudflare" in ids
                and "ovh-rbx" not in ids
                and len([i for i in ids if i.startswith("hetzner-")]) == 6,
                str(sorted(ids)),
            )
            hetzners = [s for s in servers if s["id"].startswith("hetzner-")]
            self.check(
                "Hetzner nodes use root / ping, /1GB.bin down, speed.cloudflare.com/__up",
                all(
                    s["ping_url"].endswith("/")
                    and s["down_url"].endswith("/1GB.bin")
                    and s["up_url"] == "https://speed.cloudflare.com/__up"
                    for s in hetzners
                ),
                json.dumps(hetzners[:1]),
            )

            # Start local mock server implementing LibreSpeed + StaticHttp
            srv = ThreadingHTTPServer(("127.0.0.1", 0), MockSpeedHandler)
            port = srv.server_address[1]
            t = threading.Thread(target=srv.serve_forever, daemon=True)
            t.start()
            try:
                # 3a. Custom LibreSpeed URL (--json mode)
                ls_url = f"http://127.0.0.1:{port}/"
                db_path = home / "test-history.db"
                run_ls = run_blip(
                    self.blip_bin,
                    [
                        "--cli",
                        "--server",
                        ls_url,
                        "--duration",
                        "2",
                        "--max-bytes",
                        "10",
                        "--db",
                        str(db_path),
                        "--json",
                    ],
                    home,
                )
                self.check("mock LibreSpeed CLI --json run exits 0", run_ls.returncode == 0, run_ls.stderr)
                ls_out = json.loads(run_ls.stdout)
                self.check(
                    "mock LibreSpeed measures ping, download, upload & Plaintext",
                    ls_out.get("ok") is True
                    and ls_out.get("ping_ms", 0) > 0
                    and ls_out.get("download_mbps", 0) > 0
                    and ls_out.get("upload_mbps", 0) > 0
                    and "Plaintext" in str(ls_out.get("profile", {}).get("protocol", "")),
                    run_ls.stdout,
                )

                # 3b. Pretty --cli mode prints passive update hint on stderr with BLIP_UPDATE_FAKE_LATEST
                run_pretty = run_blip(
                    self.blip_bin,
                    [
                        "--cli",
                        "--server",
                        ls_url,
                        "--duration",
                        "2",
                        "--max-bytes",
                        "10",
                        "--no-save",
                        "--no-color",
                    ],
                    home,
                    extra_env={"BLIP_UPDATE_FAKE_LATEST": "v99.0.0"},
                )
                self.check(
                    "pretty --cli prints Plaintext protocol & passive update hint on stderr",
                    run_pretty.returncode == 0
                    and "Plaintext" in run_pretty.stdout
                    and "v99.0.0" in run_pretty.stderr,
                    f"rc={run_pretty.returncode} stderr={run_pretty.stderr!r}",
                )

                run_quiet = run_blip(
                    self.blip_bin,
                    [
                        "--cli",
                        "--server",
                        ls_url,
                        "--duration",
                        "2",
                        "--max-bytes",
                        "10",
                        "--no-save",
                        "--no-color",
                        "--no-update-check",
                    ],
                    home,
                    extra_env={"BLIP_UPDATE_FAKE_LATEST": "v99.0.0"},
                )
                self.check(
                    "--no-update-check suppresses passive update hint on stderr",
                    run_quiet.returncode == 0 and "v99.0.0" not in run_quiet.stderr,
                    f"rc={run_quiet.returncode} stderr={run_quiet.stderr!r}",
                )

                # 3c. Custom StaticHttp server via BLIP_CONFIG with 6 streams (verifies no Range 416)
                cfg_path = home / "config.json"
                cfg_path.write_text(
                    json.dumps(
                        {
                            "servers": [
                                {
                                    "id": "mock-static",
                                    "name": "Mock Static 6-Stream",
                                    "country": "DE",
                                    "type": "http",
                                    "ping_url": f"http://127.0.0.1:{port}/",
                                    "down_url": f"http://127.0.0.1:{port}/1GB.bin",
                                    "up_url": f"http://127.0.0.1:{port}/up",
                                }
                            ]
                        }
                    )
                )
                run_st = run_blip(
                    self.blip_bin,
                    [
                        "--cli",
                        "--server",
                        "mock-static",
                        "--duration",
                        "2",
                        "--streams",
                        "6",
                        "--max-bytes",
                        "10",
                        "--db",
                        str(db_path),
                        "--json",
                    ],
                    home,
                    extra_env={"BLIP_CONFIG": str(cfg_path)},
                )
                self.check("mock StaticHttp 6-stream CLI run exits 0", run_st.returncode == 0, run_st.stderr)
                st_out = json.loads(run_st.stdout)
                self.check(
                    "mock StaticHttp 6-stream succeeds with 6 streams and positive throughput",
                    st_out.get("ok") is True
                    and st_out.get("down_streams") == 6
                    and st_out.get("download_mbps", 0) > 0
                    and st_out.get("upload_mbps", 0) > 0,
                    run_st.stdout,
                )

                # Verify history persistence & --history --server filter
                hist = run_blip(
                    self.blip_bin,
                    ["--history", "10", "--server", "mock-static", "--db", str(db_path), "--json"],
                    home,
                )
                hist_data = json.loads(hist.stdout)
                self.check(
                    "--history --server filters saved custom server run",
                    hist.returncode == 0
                    and hist_data.get("shown_runs") == 1
                    and hist_data["runs"][0]["server"] == "mock-static",
                    hist.stdout,
                )
            finally:
                srv.shutdown()
                srv.server_close()

    def run_live_suite(self) -> None:
        with tempfile.TemporaryDirectory(prefix="blip-verify-live-") as tmp:
            home = Path(tmp)
            print("\n=== 4. Live Network Server Checks (--live) ===")
            ls_live = run_blip(self.blip_bin, ["--list-servers", "--json"], home, timeout=30)
            self.check("live --list-servers exits 0", ls_live.returncode == 0, ls_live.stderr)
            ls_data = json.loads(ls_live.stdout)
            intl = [s for s in ls_data.get("servers", []) if s.get("country") == "INTL"]
            self.check(
                f"live catalog has >10 servers and 0 INTL (got {ls_data.get('count')}, INTL={len(intl)})",
                ls_data.get("count", 0) > 10 and len(intl) == 0,
                str(intl),
            )

            # Live Hetzner check: verifies root ping, loaded latency, blip Score, and CF upload
            hz = run_blip(
                self.blip_bin,
                ["--cli", "--server", "hetzner-sin", "--duration", "4", "--no-save", "--json"],
                home,
                timeout=60,
            )
            self.check("live hetzner-sin run exits 0", hz.returncode == 0, hz.stderr or hz.stdout)
            if hz.returncode == 0:
                hz_data = json.loads(hz.stdout)
                self.check(
                    "hetzner-sin reports loaded latency, blip_score, fast upload & upload_server disclosure",
                    hz_data.get("ok") is True
                    and hz_data.get("download_mbps", 0) > 1
                    and hz_data.get("upload_mbps", 0) > 1
                    and hz_data.get("down_latency_ms") is not None
                    and hz_data.get("blip_score") is not None
                    and hz_data.get("upload_server") == "speed.cloudflare.com",
                    hz.stdout,
                )

            # Live Cloudflare check
            cf = run_blip(
                self.blip_bin,
                ["--cli", "--server", "cloudflare", "--duration", "4", "--no-save", "--json"],
                home,
                timeout=60,
            )
            self.check("live cloudflare run exits 0", cf.returncode == 0, cf.stderr or cf.stdout)
            if cf.returncode == 0:
                cf_data = json.loads(cf.stdout)
                self.check(
                    "cloudflare reports down/up, loaded latency, and blip_score",
                    cf_data.get("ok") is True
                    and cf_data.get("download_mbps", 0) > 1
                    and cf_data.get("upload_mbps", 0) > 1
                    and cf_data.get("blip_score") is not None,
                    cf.stdout,
                )


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify blip update & server-switching systems.")
    parser.add_argument(
        "--bin",
        type=Path,
        default=DEFAULT_BIN,
        help="Path to compiled blip binary (default: ./target/release/blip)",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="Also run live network checks against Cloudflare, Hetzner, and LibreSpeed catalog",
    )
    args = parser.parse_args()

    blip_bin = args.bin.resolve()
    if not blip_bin.exists():
        found = shutil.which("blip")
        if found:
            blip_bin = Path(found)
        else:
            print(f"error: blip binary not found at {blip_bin} (run `cargo build --release` first)", file=sys.stderr)
            return 2

    print(f"Verifying binary: {blip_bin}\n")
    v = Verifier(blip_bin)
    v.run_offline_suite()
    if args.live:
        v.run_live_suite()

    print(f"\nSummary: {v.passed} passed, {v.failed} failed")
    return 0 if v.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
