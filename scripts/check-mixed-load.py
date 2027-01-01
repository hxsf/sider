#!/usr/bin/env python3
"""Recompute feedback and actual disk overlap from desktop_load --mixed logs."""
import argparse
import json
from pathlib import Path
import re

N = 20
PHASES = (("preedit", "mark", "marked"), ("search", "commit", "found"),
          ("cancel", "cancel", "cleared"))


def require(condition, problem):
    if not condition:
        raise ValueError(problem)


def fields(line):
    pairs = [token.split("=", 1) for token in line.split()[1:]]
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate field")
    return result


def verify(path):
    lines = path.read_text(encoding="utf-8").splitlines()

    def records(prefix):
        return [fields(line) for line in lines if line.startswith(prefix + " ")]

    def one(prefix):
        matches = records(prefix)
        require(len(matches) == 1, f"expected one {prefix}")
        return matches[0]

    begin, setup = one("T08_BEGIN"), one("T24_BEGIN")
    require(begin["os"] in ("macos", "windows") and begin["mode"] == "mixed"
            and begin["round"] == begin["native"] == "1" and begin["input"] == "synthetic"
            and begin["board"] == begin["library"] == "memory"
            and begin["hotkey"] == begin["physical_scanout"] == "0", "wrong fixture")
    require(setup == dict(attempts="20", seed="41", images="20", slow_ms="900",
                          input="cpui_preedit_commit", key="synthetic_escape", effect="clear_search",
                          library="memory_favorite", disk="independent_sync_data",
                          pulse_bytes="65536", times="us_from_read_start"), "wrong workload")
    window = one("T24_WINDOW")
    require(window["same_window"] == "1"
            and re.fullmatch(r"[1-9]\d*(?:\.\d+)?x[1-9]\d*(?:\.\d+)?", window["native"]),
            "no visible window")
    require(lines[-1] == "PASS desktop_load mode=mixed round=1 exit=1"
            and not any(s.startswith(("T24_FAILED", "T24_INCOMPLETE")) for s in lines),
            "missing exit receipt or incomplete result")
    sequence = [f"T24_{event} index={i}" for i in range(1, N + 1)
                for event in ("ATTEMPT", "ROW")]
    require([" ".join(s.split()[:2]) for s in lines
             if s.startswith(("T24_ATTEMPT ", "T24_ROW "))] == sequence, "missing or extra attempts")
    samples = {p: [] for p, _, _ in PHASES}
    concurrent = {p: 0 for p in samples}
    pending = 0
    all_three = 0
    for row in records("T24_ROW"):
        disk = [tuple(map(int, row.pop(f"disk{i}").split("-"))) for i in range(3)]
        v = {k: int(x) for k, x in row.items()}
        mark, commit, cancel = v["mark"], v["commit"], v["cancel"]
        require(0 <= mark < v["marked"] <= commit < v["found"] <= cancel
                < v["cleared"] <= v["read_end"] and v["read_end"] >= 900000,
                f"invalid read or feedback window in row {v['index']}")
        require(all(mark < v[k] <= commit for k in ("image_ready", "star_ready"))
                and v["overlap"] == 1, "image or favorite not ready during composition")
        require(all(a < b for a, b in disk) and mark <= disk[0][0] < disk[0][1] <= commit
                <= disk[1][0] and max(cancel, disk[1][1]) <= disk[2][0], "invalid disk intervals")
        pending += disk[0][0] < min(v["image_ready"], v["star_ready"])
        overlap = []
        for phase, start, end in PHASES:
            samples[phase].append(v[end] - v[start])
            intersects = any(max(a, v[start]) < min(b, v[end]) for a, b in disk)
            concurrent[phase] += intersects
            overlap.append(intersects)
        all_three += all(overlap)

    result = dict(os=begin["os"], arch=begin["arch"], window=window["native"])
    times = records("T24_TIME")
    require(len(times) == len(samples), "missing timing group")
    for phase, record in zip(samples, times):
        ordered = sorted(samples[phase])
        stats = dict(n=N, median_us=(ordered[9] + ordered[10]) // 2, p95_us=ordered[18],
                     max_us=ordered[19], target_us=100000, disk_overlap=concurrent[phase])
        require(record.pop("phase") == phase and concurrent[phase] > 0
                and {k: int(x) for k, x in record.items()} == stats, f"bad {phase} rollup")
        result[phase] = stats
    passes = all(result[p]["p95_us"] <= result[p]["target_us"] for p in samples)
    done = {k: int(x) for k, x in one("T24_DONE").items()}
    require(pending > 0 and done["frames"] > 0 and done["missed"] >= 0 and done == dict(
        attempts=N, completed=N, overlap=N, sync_before_both_receipts=pending, disk_syncs=N*3,
        frames=done["frames"], missed=done["missed"], within_target=int(passes),
        board_writes=0, sends=0), "invalid coverage or completion")
    return dict(result, disk_overlap_all_three=all_three, **done)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path, nargs="+")
    try:
        print(json.dumps([verify(p) for p in parser.parse_args().log], indent=2))
    except (OSError, KeyError, ValueError) as exc:
        parser.error(str(exc))
