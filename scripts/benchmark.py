#!/usr/bin/env python3
"""
Cross-tool speedtest benchmark and version-regression harness for `blip`.

Runs `blip` sequentially against installed reference CLIs (`speedtest`,
`networkQuality`, `fast`, `librespeed-cli`), records version + git + network
metadata to JSONL, generates a Markdown report, and compares recorded versions.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shlex
import shutil
import statistics
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

try:
    import resource as _resource
except ImportError:
    _resource = None

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = REPO_ROOT / "benchmarks" / "results.jsonl"
DEFAULT_LATEST_MD = REPO_ROOT / "benchmarks" / "latest.md"
DEFAULT_REPORT_HTML = REPO_ROOT / "benchmarks" / "report.html"
IS_WINDOWS = platform.system() == "Windows"
DEFAULT_BLIP_BIN = REPO_ROOT / "target" / "release" / ("blip.exe" if IS_WINDOWS else "blip")

ALL_TOOLS = ["blip", "speedtest", "networkQuality", "fast", "librespeed-cli"]


def configure_stdio_utf8() -> None:
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if callable(reconfigure):
            try:
                reconfigure(encoding="utf-8", errors="replace")
            except Exception:
                pass


def format_local_ts(dt: datetime | None = None) -> str:
    local_dt = (dt or datetime.now().astimezone()).astimezone()
    tz_name = local_dt.tzname() or ""
    offset = local_dt.strftime("%z")
    offset_fmt = f"UTC{offset[:3]}:{offset[3:]}" if len(offset) == 5 else ""
    tz_part = f"{tz_name} ({offset_fmt})" if (tz_name and offset_fmt) else (tz_name or offset_fmt)
    return f"{local_dt.strftime('%d %b %Y, %H:%M:%S')} {tz_part}".strip()


def git_info() -> tuple[str, str]:
    sha = "unknown"
    branch = "unknown"
    try:
        sha = subprocess.check_output(
            ["git", "rev-parse", "--short", "HEAD"],
            cwd=REPO_ROOT,
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        branch = subprocess.check_output(
            ["git", "rev-parse", "--abbrev-ref", "HEAD"],
            cwd=REPO_ROOT,
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    except Exception:
        pass
    return sha, branch


def detect_tool_path(name: str, blip_bin: Path) -> str | None:
    if name == "networkQuality" and platform.system() != "Darwin":
        return None
    if name == "blip":
        if blip_bin.exists():
            return str(blip_bin)
        return shutil.which("blip.exe" if IS_WINDOWS else "blip")
    if IS_WINDOWS and name == "fast":
        return shutil.which("fast.cmd") or shutil.which("fast")
    return shutil.which(name)


def run_cmd(cmd: list[str], timeout: int = 120) -> tuple[int, str, str, float, dict[str, Any]]:
    t0 = time.monotonic()
    rusage_metrics: dict[str, Any] = {
        "cpu_time_s": None,
        "cpu_pct": None,
        "peak_rss_mb": None,
    }
    use_wait4 = hasattr(os, "wait4") and _resource is not None
    if use_wait4:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            _, status, rusage = os.wait4(proc.pid, 0)
            out = proc.stdout.read() if proc.stdout else ""
            err = proc.stderr.read() if proc.stderr else ""
            rc = os.waitstatus_to_exitcode(status)
            elapsed = max(time.monotonic() - t0, 0.001)
            cpu_time = float(rusage.ru_utime) + float(rusage.ru_stime)
            max_rss = float(rusage.ru_maxrss)
            # macOS reports ru_maxrss in bytes; Linux reports KiB
            rss_mb = max_rss / (1024.0 * 1024.0) if platform.system() == "Darwin" else max_rss / 1024.0
            rusage_metrics = {
                "cpu_time_s": round(cpu_time, 2),
                "cpu_pct": round((cpu_time / elapsed) * 100.0, 1),
                "peak_rss_mb": round(rss_mb, 1),
            }
            return rc, out, err, elapsed, rusage_metrics
        except subprocess.TimeoutExpired:
            proc.kill()
            raise
    else:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        elapsed = time.monotonic() - t0
        return proc.returncode, proc.stdout, proc.stderr, elapsed, rusage_metrics


def parse_blip(stdout: str, blip_args: list[str] | None = None) -> dict[str, Any]:
    data = json.loads(stdout)
    profile = data.get("profile") or {}
    streams: str | None = None
    if data.get("down_streams") is not None or data.get("up_streams") is not None:
        streams = f"{data.get('down_streams', '?')}↓/{data.get('up_streams', '?')}↑"
    elif blip_args:
        for i, tok in enumerate(blip_args):
            if tok == "--streams" and i + 1 < len(blip_args):
                streams = blip_args[i + 1]
                break
            if tok.startswith("--streams="):
                streams = tok.split("=", 1)[1]
                break
    if streams is None:
        streams = "auto (2–8)"
    return {
        "down_mbps": float(data.get("download_mbps", 0.0)),
        "up_mbps": float(data.get("upload_mbps", 0.0)),
        "ping_ms": data.get("ping_ms"),
        "jitter_ms": data.get("jitter_ms"),
        "down_latency_ms": data.get("down_latency_ms"),
        "up_latency_ms": data.get("up_latency_ms"),
        "down_bloat_ms": data.get("down_bloat_ms"),
        "up_bloat_ms": data.get("up_bloat_ms"),
        "blip_score": data.get("blip_score"),
        "gateway": data.get("gateway"),
        "timings": data.get("timings"),
        "streams": streams,
        "version": data.get("version"),
        "server": profile.get("server"),
        "edge": profile.get("edge"),
        "iface": profile.get("iface"),
        "vpn": profile.get("vpn"),
        "isp": profile.get("isp"),
        "location": profile.get("location"),
        "protocol": profile.get("protocol"),
        "down_mb": data.get("down_mb"),
        "up_mb": data.get("up_mb"),
    }


def parse_speedtest(stdout: str) -> dict[str, Any]:
    # speedtest may emit multiple JSON lines when progress is printed; pick final result
    last_obj = None
    for line in stdout.strip().splitlines():
        line = line.strip()
        if line.startswith("{"):
            try:
                obj = json.loads(line)
                if obj.get("type") == "result" or "download" in obj:
                    last_obj = obj
            except json.JSONDecodeError:
                pass
    if last_obj is None:
        last_obj = json.loads(stdout)
    dl_obj = last_obj.get("download") or {}
    ul_obj = last_obj.get("upload") or {}
    dl_bps = float(dl_obj.get("bandwidth", 0.0)) * 8.0
    ul_bps = float(ul_obj.get("bandwidth", 0.0)) * 8.0
    dl_bytes = dl_obj.get("bytes")
    ul_bytes = ul_obj.get("bytes")
    ping = last_obj.get("ping") or {}
    srv = last_obj.get("server") or {}
    loc = srv.get("location") or ""
    name = srv.get("name") or ""
    server_str = f"{name} ({loc})" if (name and loc) else (name or loc)
    dl_lat = (dl_obj.get("latency") or {}).get("iqm")
    ul_lat = (ul_obj.get("latency") or {}).get("iqm")
    return {
        "down_mbps": round(dl_bps / 1_000_000.0, 2),
        "up_mbps": round(ul_bps / 1_000_000.0, 2),
        "down_mb": round(float(dl_bytes) / 1_000_000.0, 1) if dl_bytes is not None else None,
        "up_mb": round(float(ul_bytes) / 1_000_000.0, 1) if ul_bytes is not None else None,
        "ping_ms": ping.get("latency"),
        "jitter_ms": ping.get("jitter"),
        "down_latency_ms": round(float(dl_lat), 1) if dl_lat is not None else None,
        "up_latency_ms": round(float(ul_lat), 1) if ul_lat is not None else None,
        "server": server_str,
    }


def parse_network_quality(stdout: str) -> dict[str, Any]:
    data = json.loads(stdout)
    dl_bps = float(data.get("dl_throughput", 0.0))
    ul_bps = float(data.get("ul_throughput", 0.0))
    dl_bytes = data.get("dl_bytes_transferred") or data.get("dl_bytes")
    ul_bytes = data.get("ul_bytes_transferred") or data.get("ul_bytes")
    dl_flows = data.get("dl_flows")
    ul_flows = data.get("ul_flows")
    streams = f"{dl_flows}↓/{ul_flows}↑" if (dl_flows is not None or ul_flows is not None) else None
    dl_rpm = data.get("dl_responsiveness")
    ul_rpm = data.get("ul_responsiveness")
    dl_lat = (60_000.0 / float(dl_rpm)) if dl_rpm and float(dl_rpm) > 0 else None
    ul_lat = (60_000.0 / float(ul_rpm)) if ul_rpm and float(ul_rpm) > 0 else None
    return {
        "down_mbps": round(dl_bps / 1_000_000.0, 2),
        "up_mbps": round(ul_bps / 1_000_000.0, 2),
        "down_mb": round(float(dl_bytes) / 1_000_000.0, 1) if dl_bytes is not None else None,
        "up_mb": round(float(ul_bytes) / 1_000_000.0, 1) if ul_bytes is not None else None,
        "streams": streams,
        "ping_ms": data.get("base_rtt"),
        "jitter_ms": None,
        "down_latency_ms": round(dl_lat, 1) if dl_lat is not None else None,
        "up_latency_ms": round(ul_lat, 1) if ul_lat is not None else None,
        "server": "Apple networkQuality",
    }


def parse_fast(stdout: str) -> dict[str, Any]:
    data = json.loads(stdout)
    dl_mb = data.get("downloaded")
    ul_mb = data.get("uploaded")
    return {
        "down_mbps": float(data.get("downloadSpeed", 0.0)),
        "up_mbps": float(data.get("uploadSpeed", 0.0)),
        "down_mb": round(float(dl_mb), 1) if dl_mb is not None else None,
        "up_mb": round(float(ul_mb), 1) if ul_mb is not None else None,
        "ping_ms": data.get("latency"),
        "jitter_ms": None,
        "server": "Netflix Fast (OCA)",
    }


def parse_librespeed(stdout: str) -> dict[str, Any]:
    data = json.loads(stdout)
    if isinstance(data, list):
        data = data[0] if data else {}
    srv = data.get("server") or {}
    dl_bytes = data.get("bytes_received")
    ul_bytes = data.get("bytes_sent")
    return {
        "down_mbps": float(data.get("download", 0.0)),
        "up_mbps": float(data.get("upload", 0.0)),
        "down_mb": round(float(dl_bytes) / 1_000_000.0, 1) if dl_bytes is not None else None,
        "up_mb": round(float(ul_bytes) / 1_000_000.0, 1) if ul_bytes is not None else None,
        "ping_ms": data.get("ping"),
        "jitter_ms": data.get("jitter"),
        "server": srv.get("name") or "LibreSpeed",
    }


def run_single_tool(
    tool: str,
    exe: str,
    blip_args: list[str],
    timeout: int,
) -> dict[str, Any]:
    if tool == "blip":
        cmd = [exe, "--cli", "--no-save", "--json", *blip_args]
        parser = lambda s: parse_blip(s, blip_args)
    elif tool == "baseline":
        cmd = [exe, "--cli", "--no-save", "--json"]
        parser = lambda s: parse_blip(s, None)
    elif tool == "speedtest":
        cmd = [exe, "--format=json", "--accept-license", "--accept-gdpr"]
        parser = parse_speedtest
    elif tool == "networkQuality":
        cmd = [exe, "-s", "-c"]
        parser = parse_network_quality
    elif tool == "fast":
        cmd = [exe, "--upload", "--json"]
        parser = parse_fast
    elif tool == "librespeed-cli":
        cmd = [exe, "--json"]
        parser = parse_librespeed
    else:
        raise ValueError(f"Unknown tool: {tool}")

    rc, out, err, elapsed, rusage = run_cmd(cmd, timeout=timeout)
    if rc != 0:
        raise RuntimeError(f"{tool} exited {rc}: {(err or out).strip()[:300]}")
    parsed = parser(out)
    parsed["elapsed_s"] = round(elapsed, 2)
    parsed["cpu_time_s"] = rusage["cpu_time_s"]
    parsed["cpu_pct"] = rusage["cpu_pct"]
    parsed["peak_rss_mb"] = rusage["peak_rss_mb"]
    return parsed


def median_or_none(vals: list[float | None]) -> float | None:
    clean = [float(v) for v in vals if v is not None]
    return round(statistics.median(clean), 2) if clean else None


def fmt_val(v: float | None, suffix: str = "") -> str:
    return f"{v:.2f}{suffix}" if v is not None else "--"


def pct_delta(val: float | None, ref: float | None) -> str:
    if val is None or ref is None or ref <= 0:
        return "--"
    d = ((val - ref) / ref) * 100.0
    sign = "+" if d >= 0 else ""
    return f"{sign}{d:.1f}%"


def render_box_table(headers: list[str], rows: list[list[str]], right_align: set[int] | None = None) -> str:
    right_align = right_align or set()
    widths = [len(h) for h in headers]
    for row in rows:
        for i, cell in enumerate(row):
            widths[i] = max(widths[i], len(cell))

    def fmt_row(cols: list[str]) -> str:
        cells = []
        for i, c in enumerate(cols):
            cells.append(c.rjust(widths[i]) if i in right_align else c.ljust(widths[i]))
        return "│ " + " │ ".join(cells) + " │"

    top = "┌─" + "─┬─".join("─" * w for w in widths) + "─┐"
    mid = "├─" + "─┼─".join("─" * w for w in widths) + "─┤"
    bot = "└─" + "─┴─".join("─" * w for w in widths) + "─┘"
    out = [top, fmt_row(headers), mid]
    for r in rows:
        out.append(fmt_row(r))
    out.append(bot)
    return "\n".join(out)


def compute_total_data_mb(tool_runs: dict[str, list[dict[str, Any]]]) -> tuple[float, float, float]:
    tot_dl = 0.0
    tot_ul = 0.0
    for runs in tool_runs.values():
        for r in runs:
            if r.get("down_mb") is not None:
                tot_dl += float(r["down_mb"])
            if r.get("up_mb") is not None:
                tot_ul += float(r["up_mb"])
    tot_dl = round(tot_dl, 1)
    tot_ul = round(tot_ul, 1)
    return tot_dl, tot_ul, round(tot_dl + tot_ul, 1)


def build_summary_table(
    tool_runs: dict[str, list[dict[str, Any]]],
    ref_tool: str | None,
) -> tuple[list[dict[str, Any]], str, str]:
    rows: list[dict[str, Any]] = []
    ref_dl = None
    ref_ul = None
    if ref_tool and ref_tool in tool_runs and tool_runs[ref_tool]:
        ref_dl = median_or_none([r.get("down_mbps") for r in tool_runs[ref_tool]])
        ref_ul = median_or_none([r.get("up_mbps") for r in tool_runs[ref_tool]])

    for tool, runs in tool_runs.items():
        if not runs:
            continue
        dl = median_or_none([r.get("down_mbps") for r in runs])
        ul = median_or_none([r.get("up_mbps") for r in runs])
        dl_mb = median_or_none([r.get("down_mb") for r in runs])
        ul_mb = median_or_none([r.get("up_mb") for r in runs])
        ping = median_or_none([r.get("ping_ms") for r in runs])
        elapsed = median_or_none([r.get("elapsed_s") for r in runs])
        cpu_time_s = median_or_none([r.get("cpu_time_s") for r in runs])
        cpu_pct = median_or_none([r.get("cpu_pct") for r in runs])
        peak_rss_mb = median_or_none([r.get("peak_rss_mb") for r in runs])
        down_latency_ms = median_or_none([r.get("down_latency_ms") for r in runs])
        up_latency_ms = median_or_none([r.get("up_latency_ms") for r in runs])
        blip_score = next((r.get("blip_score") for r in reversed(runs) if r.get("blip_score")), None)
        streams = next((r.get("streams") for r in reversed(runs) if r.get("streams")), None)
        rows.append(
            {
                "tool": tool,
                "samples": len(runs),
                "down_mbps": dl,
                "up_mbps": ul,
                "down_mb": dl_mb,
                "up_mb": ul_mb,
                "ping_ms": ping,
                "down_latency_ms": down_latency_ms,
                "up_latency_ms": up_latency_ms,
                "blip_score": blip_score,
                "elapsed_s": elapsed,
                "cpu_time_s": cpu_time_s,
                "cpu_pct": cpu_pct,
                "peak_rss_mb": peak_rss_mb,
                "streams": streams,
                "down_delta": pct_delta(dl, ref_dl) if tool != ref_tool else "ref",
                "up_delta": pct_delta(ul, ref_ul) if tool != ref_tool else "ref",
                "server": runs[-1].get("server") or "",
            }
        )

    lines = [
        "| Tool | Runs | Streams | Down (Mbps) | Δ Down | Down MB | Up (Mbps) | Δ Up | Up MB | Ping (ms) | Time (s) | CPU % | Peak RAM (MB) | Server |",
        "| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :--- |",
    ]
    term_rows: list[list[str]] = []
    res_rows: list[list[str]] = []
    for r in rows:
        streams_str = r["streams"] or "--"
        lines.append(
            f"| `{r['tool']}` | {r['samples']} | {streams_str} | {fmt_val(r['down_mbps'])} | {r['down_delta']} | "
            f"{fmt_val(r['down_mb'])} | {fmt_val(r['up_mbps'])} | {r['up_delta']} | "
            f"{fmt_val(r['up_mb'])} | {fmt_val(r['ping_ms'])} | {fmt_val(r['elapsed_s'])} | "
            f"{fmt_val(r['cpu_pct'], '%')} | {fmt_val(r['peak_rss_mb'])} | {r['server']} |"
        )
        term_rows.append(
            [
                r["tool"],
                str(r["samples"]),
                fmt_val(r["down_mbps"]),
                r["down_delta"],
                fmt_val(r["down_mb"]),
                fmt_val(r["up_mbps"]),
                r["up_delta"],
                fmt_val(r["up_mb"]),
                fmt_val(r["ping_ms"]),
                fmt_val(r["elapsed_s"]),
                r["server"][:32],
            ]
        )
        res_rows.append(
            [
                r["tool"],
                streams_str,
                fmt_val(r["cpu_pct"], "%"),
                fmt_val(r["cpu_time_s"], "s"),
                fmt_val(r["peak_rss_mb"], " MB"),
                fmt_val(r["elapsed_s"], "s"),
            ]
        )
    speed_table = render_box_table(
        ["Tool", "Runs", "Down Mbps", "Δ Down", "Down MB", "Up Mbps", "Δ Up", "Up MB", "Ping ms", "Time s", "Server"],
        term_rows,
        right_align={1, 2, 3, 4, 5, 6, 7, 8, 9},
    )
    res_table = render_box_table(
        ["Tool", "Streams", "Avg CPU", "CPU Time", "Peak RAM", "Wall Time"],
        res_rows,
        right_align={2, 3, 4, 5},
    )
    term_table = speed_table + "\n\nSystem Load & Concurrency:\n" + res_table
    return rows, "\n".join(lines), term_table


def compare_versions(jsonl_path: Path) -> int:
    if not jsonl_path.exists():
        print(f"No benchmark history found at {jsonl_path}", file=sys.stderr)
        return 1

    by_ver: dict[tuple[str, str], dict[str, list[float]]] = {}
    for line in jsonl_path.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        rec = json.loads(line)
        ver = rec.get("blip_version") or "unknown"
        sha = rec.get("git_sha") or "?"
        conn = rec.get("connection") or {}
        isp = conn.get("isp") or rec.get("isp") or "unknown ISP"
        iface = conn.get("iface") or rec.get("iface") or "?"
        vpn = conn.get("vpn") or rec.get("vpn")
        conn_label = f"{isp} ({iface}" + (f" + {vpn}" if vpn else "") + ")"
        key = (f"{ver} ({sha})", conn_label)
        bucket = by_ver.setdefault(key, {"blip_dl": [], "blip_ul": [], "ref_dl": [], "ref_ul": []})
        summary = {row["tool"]: row for row in rec.get("summary", [])}
        if "blip" in summary:
            if summary["blip"].get("down_mbps") is not None:
                bucket["blip_dl"].append(summary["blip"]["down_mbps"])
            if summary["blip"].get("up_mbps") is not None:
                bucket["blip_ul"].append(summary["blip"]["up_mbps"])
        ref = summary.get("speedtest") or summary.get("networkQuality")
        if ref:
            if ref.get("down_mbps") is not None:
                bucket["ref_dl"].append(ref["down_mbps"])
            if ref.get("up_mbps") is not None:
                bucket["ref_ul"].append(ref["up_mbps"])

    print("\n=== blip Version & Connection Comparison ===")
    cmp_rows: list[list[str]] = []
    for (ver_key, conn_label), b in by_ver.items():
        bd = median_or_none(b["blip_dl"])
        bu = median_or_none(b["blip_ul"])
        rd = median_or_none(b["ref_dl"])
        ru = median_or_none(b["ref_ul"])
        cmp_rows.append(
            [
                ver_key,
                conn_label,
                str(len(b["blip_dl"])),
                fmt_val(bd),
                fmt_val(bu),
                fmt_val(rd),
                fmt_val(ru),
                pct_delta(bd, rd),
                pct_delta(bu, ru),
            ]
        )
    print(
        render_box_table(
            ["Version (Git)", "Connection", "Runs", "blip ↓", "blip ↑", "Ref ↓", "Ref ↑", "Δ ↓", "Δ ↑"],
            cmp_rows,
            right_align={2, 3, 4, 5, 6, 7, 8},
        )
    )
    return 0


def generate_html_report(jsonl_path: Path, html_path: Path = DEFAULT_REPORT_HTML) -> Path:
    records: list[dict[str, Any]] = []
    if jsonl_path.exists():
        for line in jsonl_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            try:
                rec = json.loads(line)
                if rec.get("summary"):
                    records.append(rec)
            except json.JSONDecodeError:
                pass

    data_json = json.dumps(records)
    html = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>blip Benchmark Dashboard</title>
<style>
  :root {{
    --bg: #0d1117; --card: #161b22; --border: #30363d; --text: #e6edf3;
    --muted: #8b949e; --accent: #38bdf8; --down: #3fb950; --up: #a78bfa; --warn: #f59e0b; --bad: #f85149;
  }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 24px; background: var(--bg); color: var(--text); font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; }}
  .wrap {{ max-width: 1120px; margin: 0 auto; }}
  header {{ display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 20px; }}
  h1 {{ margin: 0; font-size: 20px; }}
  .filters {{ display: flex; gap: 10px; flex-wrap: wrap; }}
  select {{ background: var(--card); color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 6px 10px; }}
  .kpis {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 12px; margin-bottom: 20px; }}
  .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 14px 16px; }}
  .lbl {{ color: var(--muted); font-size: 12px; text-transform: uppercase; letter-spacing: .04em; }}
  .val {{ font-size: 24px; font-weight: 700; margin-top: 4px; }}
  .sub {{ font-size: 12px; color: var(--muted); margin-top: 4px; }}
  .badge {{ display: inline-block; padding: 2px 7px; border-radius: 999px; font-size: 11px; font-weight: 600; }}
  .ok {{ background: rgba(63,185,80,.15); color: var(--down); }}
  .mid {{ background: rgba(245,158,11,.15); color: var(--warn); }}
  .bad {{ background: rgba(248,81,73,.15); color: var(--bad); }}
  .grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 14px; margin-bottom: 20px; }}
  @media (max-width: 820px) {{ .grid {{ grid-template-columns: 1fr; }} }}
  .bar-row {{ margin: 10px 0; }}
  .bar-head {{ display: flex; justify-content: space-between; font-size: 13px; margin-bottom: 4px; }}
  .track {{ height: 10px; background: #21262d; border-radius: 999px; overflow: hidden; }}
  .fill-down {{ height: 100%; background: var(--down); border-radius: 999px; }}
  .fill-up {{ height: 100%; background: var(--up); border-radius: 999px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); }}
  th {{ color: var(--muted); font-weight: 600; }}
  tr.clickable {{ cursor: pointer; }}
  tr.clickable:hover, tr.selected {{ background: #1f2937; }}
  td.trunc {{ max-width: 170px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div>
      <h1>blip Benchmark Dashboard</h1>
      <div class="sub" id="meta">Loading...</div>
    </div>
    <div class="filters">
      <select id="connFilter"><option value="">All Connections</option></select>
      <select id="tagFilter"><option value="">All Tags</option></select>
    </div>
  </header>
  <div class="kpis" id="kpis"></div>
  <div class="grid">
    <div class="card"><div class="lbl">Download (Mbps)</div><div id="dlBars"></div></div>
    <div class="card"><div class="lbl">Upload (Mbps)</div><div id="ulBars"></div></div>
  </div>
  <div class="card" style="margin-bottom:20px">
    <div class="lbl" style="margin-bottom:8px">Selected Session Breakdown (Speed + System Load)</div>
    <table><thead><tr><th>Tool</th><th>Streams</th><th>Down (Mbps / MB)</th><th>Up (Mbps / MB)</th><th>Ping (ms)</th><th>Time (s)</th><th>CPU %</th><th>Peak RAM (MB)</th><th>Server</th></tr></thead><tbody id="detailBody"></tbody></table>
  </div>
  <div class="card">
    <div class="lbl" style="margin-bottom:8px">Recorded Sessions (click a row to inspect)</div>
    <table><thead><tr><th>Time</th><th>blip Version</th><th>Connection</th><th>Tag</th><th>blip ↓</th><th>blip ↑</th><th>Ref ↓</th><th>Ref ↑</th></tr></thead><tbody id="histBody"></tbody></table>
  </div>
</div>
<script>
const RECORDS = {data_json};
const connSel = document.getElementById('connFilter');
const tagSel = document.getElementById('tagFilter');
let selectedIdx = RECORDS.length - 1;

function fmtTs(iso, withSec=false) {{
  if (!iso) return '--';
  const d = new Date(iso);
  if (isNaN(d)) return iso;
  const opts = {{
    day: '2-digit', month: 'short', year: 'numeric',
    hour: '2-digit', minute: '2-digit', hour12: false,
    timeZoneName: 'short',
  }};
  if (withSec) opts.second = '2-digit';
  return new Intl.DateTimeFormat(undefined, opts).format(d);
}}
function connLabel(r) {{
  const c = r.connection || {{}};
  const isp = c.isp || 'unknown ISP';
  const iface = c.iface || r.iface || '?';
  const vpn = c.vpn || r.vpn;
  return `${{isp}} (${{iface}}${{vpn ? ' + ' + vpn : ''}})`;
}}
function badgeClass(delta) {{
  if (!delta || delta === 'ref' || delta === '--') return '';
  const n = Math.abs(parseFloat(delta));
  if (isNaN(n)) return '';
  return n <= 10 ? 'ok' : (n <= 25 ? 'mid' : 'bad');
}}
function fmt(v, s='') {{ return v == null ? '--' : `${{Number(v).toFixed(2)}}${{s}}`; }}

const conns = [...new Set(RECORDS.map(connLabel))];
conns.forEach(c => connSel.add(new Option(c, c)));
const tags = [...new Set(RECORDS.map(r => r.tag).filter(Boolean))];
tags.forEach(t => tagSel.add(new Option(t, t)));

function filtered() {{
  return RECORDS.map((r, i) => ({{r, i}})).filter(({{r}}) =>
    (!connSel.value || connLabel(r) === connSel.value) &&
    (!tagSel.value || r.tag === tagSel.value)
  );
}}

function render() {{
  const list = filtered();
  if (!list.length) {{
    document.getElementById('meta').textContent = 'No matching benchmark sessions.';
    return;
  }}
  if (!list.some(x => x.i === selectedIdx)) selectedIdx = list[list.length - 1].i;
  const rec = RECORDS[selectedIdx];
  const byTool = Object.fromEntries((rec.summary || []).map(x => [x.tool, x]));
  const b = byTool.blip || {{}};
  const ref = byTool[rec.ref_tool] || byTool.speedtest || byTool.networkQuality || {{}};

  const c = rec.connection || {{}};
  document.getElementById('meta').textContent =
    `${{fmtTs(rec.timestamp, true)}} · v${{rec.blip_version}} (${{rec.branch || ''}} @ ${{rec.git_sha || ''}}) · ISP: ${{c.isp || 'Unknown ISP'}} · ${{c.location || '--'}} · ${{c.iface || rec.iface || '--'}}${{(c.vpn || rec.vpn) ? ' + ' + (c.vpn || rec.vpn) : ''}} · Edge: ${{c.edge || rec.edge || '--'}}`;

  document.getElementById('kpis').innerHTML = `
    <div class="card"><div class="lbl">blip Download</div><div class="val" style="color:var(--down)">${{fmt(b.down_mbps,' Mbps')}}</div><div class="sub">vs ${{rec.ref_tool||'ref'}}: <span class="badge ${{badgeClass(b.down_delta)}}">${{b.down_delta||'--'}}</span> (${{b.down_mb ?? '--'}} MB)</div></div>
    <div class="card"><div class="lbl">blip Upload</div><div class="val" style="color:var(--up)">${{fmt(b.up_mbps,' Mbps')}}</div><div class="sub">vs ${{rec.ref_tool||'ref'}}: <span class="badge ${{badgeClass(b.up_delta)}}">${{b.up_delta||'--'}}</span> (${{b.up_mb ?? '--'}} MB)</div></div>
    <div class="card"><div class="lbl">Reference (${{rec.ref_tool||'none'}})</div><div class="val" style="color:var(--accent)">${{fmt(ref.down_mbps)}} / ${{fmt(ref.up_mbps)}}</div><div class="sub">Down / Up Mbps · Ping ${{fmt(ref.ping_ms,' ms')}}</div></div>
    <div class="card"><div class="lbl">Sessions &amp; Data</div><div class="val">${{list.length}}</div><div class="sub">Rounds: ${{rec.rounds}} · Total used: ${{rec.total_mb != null ? rec.total_mb + ' MB' : '--'}} (${{rec.total_down_mb ?? '--'}}↓ / ${{rec.total_up_mb ?? '--'}}↑)</div></div>
  `;

  const maxDl = Math.max(...(rec.summary||[]).map(x => x.down_mbps || 0), 1);
  const maxUl = Math.max(...(rec.summary||[]).map(x => x.up_mbps || 0), 1);
  document.getElementById('dlBars').innerHTML = (rec.summary||[]).map(x => `
    <div class="bar-row"><div class="bar-head"><span>${{x.tool}}</span><span>${{fmt(x.down_mbps,' Mbps')}}</span></div>
    <div class="track"><div class="fill-down" style="width:${{((x.down_mbps||0)/maxDl*100).toFixed(1)}}%"></div></div></div>`).join('');
  document.getElementById('ulBars').innerHTML = (rec.summary||[]).map(x => `
    <div class="bar-row"><div class="bar-head"><span>${{x.tool}}</span><span>${{fmt(x.up_mbps,' Mbps')}}</span></div>
    <div class="track"><div class="fill-up" style="width:${{((x.up_mbps||0)/maxUl*100).toFixed(1)}}%"></div></div></div>`).join('');

  const rows = rec.summary || [];
  function rankBadge(val, key, lowerBetter=true) {{
    if (val == null || isNaN(Number(val))) return '--';
    const nums = rows.map(r => r[key]).filter(v => v != null && !isNaN(Number(v))).map(Number);
    const display = key === 'cpu_pct' ? fmt(val, '%') : fmt(val);
    if (nums.length < 2) return display;
    const min = Math.min(...nums), max = Math.max(...nums);
    if (min === max) return display;
    const n = Number(val);
    const isBest = lowerBetter ? n === min : n === max;
    const isWorst = lowerBetter ? n === max : n === min;
    if (isBest) return `<span class="badge ok">${{display}}</span>`;
    if (isWorst) return `<span class="badge bad">${{display}}</span>`;
    return display;
  }}

  document.getElementById('detailBody').innerHTML = rows.map(x => `
    <tr><td><b>${{x.tool}}</b></td><td>${{x.streams ?? '--'}}</td><td>${{fmt(x.down_mbps)}} / ${{x.down_mb != null ? fmt(x.down_mb) : '--'}} <span class="badge ${{badgeClass(x.down_delta)}}">${{x.down_delta}}</span></td>
    <td>${{fmt(x.up_mbps)}} / ${{x.up_mb != null ? fmt(x.up_mb) : '--'}} <span class="badge ${{badgeClass(x.up_delta)}}">${{x.up_delta}}</span></td>
    <td>${{rankBadge(x.ping_ms, 'ping_ms', true)}}</td><td>${{rankBadge(x.elapsed_s, 'elapsed_s', true)}}</td><td>${{rankBadge(x.cpu_pct, 'cpu_pct', true)}}</td><td>${{rankBadge(x.peak_rss_mb, 'peak_rss_mb', true)}}</td><td class="trunc" title="${{(x.server||'').replace(/"/g,'&quot;')}}">${{x.server||''}}</td></tr>`).join('');

  document.getElementById('histBody').innerHTML = list.slice().reverse().map(({{r, i}}) => {{
    const m = Object.fromEntries((r.summary||[]).map(x => [x.tool, x]));
    const rb = m.blip || {{}}, rr = m[r.ref_tool] || {{}};
    return `<tr class="clickable ${{i===selectedIdx?'selected':''}}" data-idx="${{i}}">
      <td>${{fmtTs(r.timestamp, false)}}</td><td>${{r.blip_version}} (${{r.git_sha}})</td>
      <td>${{connLabel(r)}}</td><td>${{r.tag||'--'}}</td><td>${{fmt(rb.down_mbps)}}</td><td>${{fmt(rb.up_mbps)}}</td>
      <td>${{fmt(rr.down_mbps)}}</td><td>${{fmt(rr.up_mbps)}}</td></tr>`;
  }}).join('');
}}
document.getElementById('histBody').addEventListener('click', (e) => {{
  const row = e.target.closest('tr[data-idx]');
  if (!row) return;
  selectedIdx = Number(row.dataset.idx);
  render();
  window.scrollTo({{ top: 0, behavior: 'smooth' }});
}});
connSel.onchange = render;
tagSel.onchange = render;
render();
</script>
</body>
</html>"""
    html_path.parent.mkdir(parents=True, exist_ok=True)
    html_path.write_text(html, encoding="utf-8")
    return html_path


def main() -> int:
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(
        description="Benchmark `blip` sequentially against reference speedtest CLIs."
    )
    parser.add_argument(
        "--tools",
        default=",".join(ALL_TOOLS),
        help=f"Comma-separated tools to run (default: {','.join(ALL_TOOLS)})",
    )
    parser.add_argument("--rounds", type=int, default=1, help="Interleaved rounds (default: 1)")
    parser.add_argument("--cooldown", type=int, default=3, help="Seconds between tools (default: 3)")
    parser.add_argument("--timeout", type=int, default=120, help="Per-tool timeout seconds (default: 120)")
    parser.add_argument("--blip-bin", type=Path, default=DEFAULT_BLIP_BIN, help="Path to blip binary")
    parser.add_argument("--baseline-bin", type=Path, default=None, help="Optional baseline blip binary for A/B")
    parser.add_argument("--blip-args", default="", help="Extra args for blip (e.g. '--duration 8')")
    parser.add_argument("--tag", default="", help="Environment tag (e.g. 'home-fiber-1g', 'vpn')")
    parser.add_argument("--notes", default="", help="Free-form notes")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="JSONL log path")
    parser.add_argument("--compare-versions", action="store_true", help="Summarize recorded versions and exit")
    parser.add_argument("--report", action="store_true", help="Regenerate benchmarks/report.html from results.jsonl and exit")
    args = parser.parse_args()

    if args.compare_versions:
        return compare_versions(args.out)
    if args.report:
        out_html = generate_html_report(args.out)
        print(f"Saved HTML dashboard -> {out_html}")
        return 0

    requested = [t.strip() for t in args.tools.split(",") if t.strip()]
    available: list[tuple[str, str]] = []
    if args.baseline_bin:
        if args.baseline_bin.exists():
            available.append(("baseline", str(args.baseline_bin)))
        else:
            print(f"[warn] baseline binary not found: {args.baseline_bin}", file=sys.stderr)

    for tool in requested:
        if tool == "networkQuality" and platform.system() != "Darwin":
            print("[skip] networkQuality (macOS only)", file=sys.stderr)
            continue
        exe = detect_tool_path(tool, args.blip_bin)
        if exe:
            available.append((tool, exe))
        else:
            print(f"[skip] {tool} not installed", file=sys.stderr)

    if not available:
        print("No benchmark tools available.", file=sys.stderr)
        return 1

    blip_args = shlex.split(args.blip_args)
    sha, branch = git_info()
    tool_runs: dict[str, list[dict[str, Any]]] = {name: [] for name, _ in available}

    print(f"Running {args.rounds} round(s) across: {', '.join(n for n, _ in available)}")
    for r_idx in range(1, args.rounds + 1):
        print(f"\n--- Round {r_idx}/{args.rounds} ---")
        for t_idx, (tool, exe) in enumerate(available):
            print(f"  [{tool}] running...", flush=True)
            try:
                res = run_single_tool(tool, exe, blip_args, timeout=args.timeout)
                tool_runs[tool].append(res)
                print(
                    f"  [{tool}] down={res['down_mbps']:.2f} Mbps ({fmt_val(res.get('down_mb'), ' MB')})  "
                    f"up={res['up_mbps']:.2f} Mbps ({fmt_val(res.get('up_mb'), ' MB')})  "
                    f"ping={fmt_val(res.get('ping_ms'), ' ms')}  "
                    f"cpu={fmt_val(res.get('cpu_pct'), '%')}  ram={fmt_val(res.get('peak_rss_mb'), ' MB')}  "
                    f"({res['elapsed_s']}s)"
                )
            except Exception as e:
                print(f"  [{tool}] ERROR: {e}", file=sys.stderr)

            is_last = r_idx == args.rounds and t_idx == len(available) - 1
            if not is_last and args.cooldown > 0:
                time.sleep(args.cooldown)

    ref_tool = next(
        (t for t in ("speedtest", "networkQuality", "fast", "librespeed-cli") if tool_runs.get(t)),
        None,
    )
    summary_rows, md_table, term_table = build_summary_table(tool_runs, ref_tool)
    total_down_mb, total_up_mb, total_mb = compute_total_data_mb(tool_runs)

    blip_meta = tool_runs.get("blip", [{}])[-1] if tool_runs.get("blip") else {}
    connection = {
        "isp": blip_meta.get("isp"),
        "location": blip_meta.get("location"),
        "iface": blip_meta.get("iface"),
        "vpn": blip_meta.get("vpn"),
        "edge": blip_meta.get("edge"),
        "protocol": blip_meta.get("protocol"),
    }
    now_local = datetime.now().astimezone()
    record = {
        "timestamp": now_local.isoformat(),
        "timestamp_human": format_local_ts(now_local),
        "blip_version": blip_meta.get("version") or "unknown",
        "git_sha": sha,
        "branch": branch,
        "os": f"{platform.system()} {platform.machine()}",
        "tag": args.tag,
        "notes": args.notes,
        "rounds": args.rounds,
        "total_down_mb": total_down_mb,
        "total_up_mb": total_up_mb,
        "total_mb": total_mb,
        "connection": connection,
        "iface": connection["iface"],
        "vpn": connection["vpn"],
        "edge": connection["edge"],
        "ref_tool": ref_tool,
        "summary": summary_rows,
        "raw": tool_runs,
    }

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("a", encoding="utf-8") as f:
        f.write(json.dumps(record) + "\n")

    md_report = "\n".join(
        [
            f"# `blip` Benchmark Report",
            f"",
            f"- **Timestamp:** `{record['timestamp_human']}`",
            f"- **blip Version:** `{record['blip_version']}` (`{branch}` @ `{sha}`)",
            f"- **OS:** `{record['os']}` | **ISP:** `{connection['isp'] or '--'}` | **Location:** `{connection['location'] or '--'}`",
            f"- **Interface:** `{connection['iface'] or '--'}` | **VPN:** `{connection['vpn'] or 'none'}` | **Edge:** `{connection['edge'] or '--'}`",
            f"- **Rounds:** `{args.rounds}` | **Total Data Used:** `{total_mb:.1f} MB` (`{total_down_mb:.1f} MB` ↓ / `{total_up_mb:.1f} MB` ↑) | **Reference:** `{ref_tool or 'none'}`"
            + (f" | **Tag:** `{args.tag}`" if args.tag else ""),
            f"",
            md_table,
            "",
        ]
    )
    DEFAULT_LATEST_MD.write_text(md_report, encoding="utf-8")
    html_path = generate_html_report(args.out)

    print(
        f"\nConnection: {connection['isp'] or '--'} | {connection['location'] or '--'} | "
        f"{connection['iface'] or '--'}"
        + (f" + {connection['vpn']}" if connection["vpn"] else "")
        + f" | Edge: {connection['edge'] or '--'}"
    )
    print(f"Total Data Used ({args.rounds} round(s)): {total_mb:.1f} MB ({total_down_mb:.1f} MB ↓ + {total_up_mb:.1f} MB ↑)\n")
    print(term_table)
    print(f"\nSaved JSONL -> {args.out}")
    print(f"Saved report -> {DEFAULT_LATEST_MD}")
    print(f"Saved dashboard -> {html_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
