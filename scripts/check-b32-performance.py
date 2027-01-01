#!/usr/bin/env python3
"""Verify B32 T08 archives offline, including cold and independent first opens."""
import argparse
from pathlib import Path
import hashlib
import json
import re
import subprocess
import sys

ROUNDS = (1, 2, 3)
SYSTEMS = {"mac": "macos", "windows": "windows"}
PHASES = {"open": 50000, "search": 30000, "hide": 0}
KINDS = ("zh", "en", "empty")
READY = "tray panel_key recording_off".split()
KEYS = ("transitions ui_passes hidden_passes resets widget_reads widget_writes "
        "adapter_reads adapter_writes dropped verified_writes dispatched send_unknown "
        "before_session initial_tray initial_panel_key send_attempts after_save after_paste").split()
MAC_FIELDS = ("sample ready_us window_us quit_request_us total_us onscreen "
              "quit_accepted exit_status stderr_bytes").split() + READY + KEYS
HEADER = "T08_CSV,index,warmup,kind,open_us,search_us,hide_us,open_frames,search_frames"
THIS = Path(__file__).resolve()
CHECKER = next((d / "scripts/check-desktop-load.py" for d in THIS.parents
                if (d / "scripts/check-desktop-load.py").is_file()), None)


def require(valid, reason):
    if not valid:
        raise ValueError(reason)


def lines(path):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= 1 << 20,
            f"missing, linked or oversized file {path.name}")
    data = path.read_bytes().replace(b"\r\n", b"\n")
    require(data.endswith(b"\n") and re.fullmatch(rb"[ -~\n]+", data),
            f"non-ASCII or incomplete line in {path.name}")
    return data[:-1].decode("ascii").split("\n")


def numbers(line, pattern):
    """Only literal syntax and bounded unsigned decimals are eligible for the archive."""
    match = re.fullmatch(re.escape(pattern).replace("@", r"(0|[1-9][0-9]{0,19})"), line)
    require(match, f"expected format {pattern[:55]}")
    values = tuple(map(int, match.groups()))
    require(all(v < 1 << 64 for v in values), "numeric overflow")
    return values


def stats(values, target=0):
    ordered = sorted(values)
    n = len(ordered)
    require(n and ordered[0] > 0, "missing or nonpositive duration")
    return {"n": n, "median_us": (ordered[(n-1)//2] + ordered[n//2]) // 2,
            "p95_us": ordered[(95*n + 99)//100 - 1], "max_us": ordered[-1],
            "target_us": target, "over": sum(0 < target < v for v in ordered)}


def verify_counters(data):
    require(all(data[k] == 1 for k in READY + ["initial_tray", "initial_panel_key"]),
            "registration, recording state or initial entrance mismatch")
    require(data["transitions"] in (1, 2) and data["ui_passes"] > 0, "missing window layout")
    for key in KEYS:
        if key not in ("transitions", "ui_passes", "resets", "initial_tray", "initial_panel_key"):
            require(data[key] == 0, f"expected zero {key}")


def mac_cold(csv, log, count=20):
    require(len(csv) == count+1 and csv[0] == ",".join(MAC_FIELDS), "bad Mac CSV header or count")
    require(len(log) == count+1 and log[-1] == f"PASS samples={count}", "missing Mac sample receipt")
    samples = []
    for i in range(1, count+1):
        values = numbers(csv[i], ",".join("@" for _ in MAC_FIELDS))
        row = dict(zip(MAC_FIELDS, values))
        verify_counters(row)
        ready, window, quit_at, total = values[1:5]
        require(row["sample"] == i and (ready, total) == numbers(
            log[i-1], f"sample={i} ready_us=@ total_us=@"), "Mac CSV and stdout disagree")
        require(0 < ready <= 15_000_000 and ready <= window <= ready+6_000_000
                and window+200_000 <= quit_at <= total <= quit_at+16_100_000,
                "Mac startup, window, dwell or exit time invalid")
        require(row["onscreen"] == 1 and row["exit_status"] == 0 and row["quit_accepted"] in (0, 1)
                and row["stderr_bytes"] <= 1 << 20, "Mac window or normal exit not verified")
        samples.append(row)
    return samples


def win_cold(log, n):
    count = 20 if n else 1
    label = f"round={n}" if n else "probe"
    require(len(log) == 4*count + (2 if n else 1), "wrong Windows cold record count")
    samples = []
    for i in range(1, count+1):
        timing, ready, metrics, exit_line = log[4*(i-1):4*i]
        ident = f"{label} sample={i:02d}"
        match = re.fullmatch(fr"COLD {ident} ready_us=([1-9][0-9]{{0,7}}) ready_ms=([0-9]{{1,5}}\.[0-9]{{3}})", timing)
        require(match, "bad Windows cold index or time")
        us = int(match[1])
        require(us <= 15_000_000 and match[2] == f"{us//1000}.{us%1000:03d}", "Windows time mismatch")
        require(ready == "M0_READY tray=1 panel_key=1 recording_off=1", "Windows not registered or not off")
        values = numbers(metrics, "M0 " + " ".join(key + "=@" for key in KEYS))
        row = {"sample": i, "ready_us": us, **dict.fromkeys(READY, 1), **dict(zip(KEYS, values))}
        verify_counters(row)
        require(exit_line == f"OK cold {ident} exit=0 stderr_bytes=0", "missing Windows sample exit")
        row.update(exit_status=0, stderr_bytes=0)
        samples.append(row)
    if n:
        ordered = sorted(v["ready_us"] for v in samples)
        rank = numbers(log[-2], f"SUMMARY cold {label} count=20 nearest_rank_p50_us=@ nearest_rank_p95_us=@ max_us=@")
        require(rank == (ordered[9], ordered[18], ordered[-1]), "Windows nearest-rank rollup mismatch")
    require(log[-1] == f"PASS cold {label} count={count}", "missing Windows cold process receipt")
    return samples


def opening(block, system, n, mode):
    require(len(block) == 3, "missing first-open fields")
    spec = f"mode={mode} round={n}"
    require(block[0] == f"T08_BEGIN {spec} os={system} arch=aarch64 native=1 input=synthetic board=memory library=memory hotkey=0 physical_scanout=0",
            "unexpected architecture, round or workload")
    preload, = numbers(block[1], f"T08_READY {spec} records=1000 texts=900 images=100 bytes=251397 preload_us=@")
    w, h, duration, frame, missed = numbers(block[2], "T08_FIRST native=@x@ first_us=@ frame=@ missed=@")
    require(min(preload, w, h, duration, frame) > 0, "empty first frame")
    return dict(size=f"{w}x{h}", preload_us=preload, first_us=duration, frame=frame, missed=missed)


def firsts(data, system, n, count=19):
    require(len(data) == 4*count, "wrong number of independent opens")
    points = []
    for i in range(0, len(data), 4):
        points.append(opening(data[i:i+3], system, n, "first"))
        require(data[i+3] == f"PASS desktop_load mode=first round={n} exit=1",
                "missing first-mode completion")
    return points


def warmup_and_load(data, system, n):
    """Full allowlist for the exact records, plus checks outside the core script."""
    require(len(data) == 122, "incorrect load log size")
    opening_sample = opening(data[:3], system, n, "round")
    require(data[3] == "T08_IDLE_BEGIN seconds=600", "not a formal idle window")
    if system == "macos":
        memory = numbers(data[4], "T08_MEMORY platform=macos footprint_start=@ footprint_end=@ interrupt_wakeups=@ package_wakeups=@")
        require(min(memory[:2]) > 0, "missing Mac memory samples")
    else:
        memory = numbers(data[4], "T08_MEMORY platform=windows private_ws_start=@ private_ws_end=@ private_commit_start=@ private_commit_end=@ process_wakeups=unavailable")
        require(min(memory) > 0, "missing Windows memory samples")
    idle = re.fullmatch(r"T08_IDLE active_us=([0-9]+) wall_us=([0-9]+) cpu_ns=([0-9]+) single_core_pct=([0-9]+\.[0-9]{5}) updates=([0-9]+) hidden_frames=0 hidden_passes=0", data[5])
    require(idle and all(len(v) <= 20 for v in idle.groups()), "invalid idle counters or hidden redraw")
    active, wall, cpu = map(int, idle.groups()[:3])
    require(active >= 600_000_000 and abs(active-wall) < 3_000_000, "insufficient idle or clock discontinuity")
    require(abs(cpu / (active * 10) - float(idle[4])) <= 0.0000051, "inconsistent one-core CPU")
    restore, count = numbers(data[6], "T08_RESTORE restore_us=@ frames=@ same_window=1")
    require(min(restore, count) > 0, "missing same-window recovery")
    for i, kind in enumerate(("selected", "search", "cancel"), 7):
        require(numbers(data[i], f"T08_STRESS {kind}_us=@")[0] > 0, "missing stress response")
    timeout, returned = numbers(data[10], "T08_SLOW timeout_us=@ returned_us=@ late_saved=0")
    require(0 < timeout < returned and returned >= 2_000_000, "invalid delayed provider")
    require(data[11] == HEADER, "wrong load header")
    rows = []
    for i, line in enumerate(data[12:117], 1):
        kind = KINDS[i % 3]
        values = numbers(line, f"T08_ROW,{i},{int(i<=5)},{kind},@,@,@,@,@")
        require(min(values) > 0, "missing timing or frame count")
        if i > 5:
            rows.append(dict(zip(("open", "search", "hide", "open_frames", "search_frames"), values), kind=kind))
    for i, (phase, target) in enumerate(PHASES.items(), 117):
        expected = stats((x[phase] for x in rows), target)
        rollup = numbers(data[i], f"T08_TIME phase={phase} n=100 median_us=@ p95_us=@ max_us=@ target_us={target} over=@")
        require(rollup == tuple(expected[k] for k in ("median_us","p95_us","max_us","over")),
                f"{phase} rollup mismatch")
    frames, missed = numbers(data[120], f"T08_DONE mode=round round={n} warmup=5 completed=100 frames=@ missed=@ same_window=1 after_save=1001 synthetic_reads=1002 writes=0 sends=0 undo=checked old_nodes=rejected")
    require(frames >= opening_sample["frame"] + sum(v["open_frames"] + v["search_frames"] for v in rows)
            and missed >= opening_sample["missed"], "inconsistent frame totals")
    require(data[121] == f"PASS desktop_load mode=round round={n} exit=1", "missing round completion")
    return opening_sample, rows, frames


def rollup(rows):
    return {**{phase: stats((r[phase] for r in rows), limit) for phase, limit in PHASES.items()},
            "kinds": {k: stats((x["search"] for x in rows if x["kind"] == k), 30000) for k in KINDS}}


def files(key, legacy=False):
    names = ["summary.txt"]
    for n in ROUNDS:
        names.append(f"load-{n}.log")
        if not legacy:
            names.extend([f"cold-{n}.log", f"first-{n}.log"])
            if key == "mac":
                names.append(f"cold-{n}.csv")
    return names


def statuses(legacy=False):
    return [x for n in ROUNDS for x in ([f"load-{n} PASS"] if legacy else
            [f"cold-{n} PASS 20", f"first-{n} PASS 19", f"load-{n} PASS"])]


def official(directory):
    require(CHECKER, "missing scripts/check-desktop-load.py")
    result = subprocess.run([sys.executable, "-IB", str(CHECKER), str(directory)],
                            capture_output=True, check=False, timeout=30)
    require(result.returncode == 0, "repository desktop_load verification failed")
    return json.loads(result.stdout)


def audit(directory, key, legacy=False):
    require(directory.is_dir() and not directory.is_symlink(), "missing evidence folder")
    names = files(key, legacy)
    require({x.name for x in directory.iterdir()} == set(names), f"{key} missing or extra evidence files")
    require(lines(directory / "summary.txt") == statuses(legacy), "incomplete, repeated or out-of-order process status")
    runs, hot, cold, first = [], [], [], []
    for n in ROUNDS:
        sample, rows, frames = warmup_and_load(lines(directory/f"load-{n}.log"), SYSTEMS[key], n)
        hot.extend(rows)
        item = dict(rollup(rows), round=n, size=sample["size"], frames=frames, round_first=sample)
        if not legacy:
            log = lines(directory / f"cold-{n}.log")
            current = mac_cold(lines(directory / f"cold-{n}.csv"), log) if key == "mac" else win_cold(log, n)
            opens = firsts(lines(directory / f"first-{n}.log"), SYSTEMS[key], n) + [sample]
            require(all(o["size"] == sample["size"] for o in opens), "mixed first-open geometry")
            cold.extend(current)
            first.extend(opens)
            item["cold"] = stats(x["ready_us"] for x in current)
            item["first"] = stats(x["first_us"] for x in opens)
            item["samples"] = current
            item["openings"] = opens
        runs.append(item)
    records = official(directory)
    require(len(records) == 3, "checker returned wrong number of rounds")
    for run, verified in zip(runs, records):
        require(verified["os"] == SYSTEMS[key] and verified["arch"] == "aarch64", "platform mismatch")
        require(all(run[k] == verified[k] for k in ("round", "size", *PHASES)), "checker and raw results differ")
        run.update(verified)
    pooled = rollup(hot)
    require([pooled["kinds"][v]["n"] for v in KINDS] == [102,99,99], "incorrect query rotation")
    if not legacy:
        require(len(first) == len(cold) == 60, "expected 60 cold opens and 60 first frames")
        pooled["cold"] = stats(row["ready_us"] for row in cold)
        pooled["first"] = stats(row["first_us"] for row in first)
        pooled["ui_passes"] = [min(row["ui_passes"] for row in cold), max(row["ui_passes"] for row in cold)]
        pooled["stderr_bytes"] = sum(row["stderr_bytes"] for row in cold)
        if key == "mac":
            for name in ("window","quit_request","total"):
                pooled[name] = stats(x[name+"_us"] for x in cold)
            pooled["quit_accepted"] = sum(row["quit_accepted"] for row in cold)
    return dict(rounds=runs, pooled=pooled,
                sha256={name:hashlib.sha256((directory/name).read_bytes()).hexdigest() for name in names})


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("root", type=Path, help="performance directory containing mac/ and windows/")
    ap.add_argument("--b30", action="store_true", help="verify archived B30 load logs without cold data")
    args = ap.parse_args()
    for key in SYSTEMS:
        result = audit(args.root / key, key, args.b30)
        print(key, json.dumps(result["pooled"], ensure_ascii=False, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.SubprocessError) as e:
        sys.exit(f"FAILED {e}")
