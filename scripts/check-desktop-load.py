#!/usr/bin/env python3
"""Check formal desktop_load samples without launching a guest or opening a profile."""
import csv
import json
from pathlib import Path
import sys


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def verify(path, n):
    lines = path.read_text(encoding="utf-8").splitlines()

    def fields(name, sub=""):
        hits = [s for s in lines if s.startswith("T08_" + name + " " + sub)]
        require(len(hits) == 1, f"{path}: expected one {name}/{sub} record")
        pairs = [s.split("=", 1) for s in hits[0].split()[1:]]
        v = dict(pairs)
        require(len(v) == len(pairs), f"{path}: duplicate fields in {name}")
        return v

    start, ready, done = (fields(name) for name in ("BEGIN", "READY", "DONE"))
    for s in (start, ready, done):
        require(s["mode"] == "round" and int(s["round"]) == n, "wrong round")
    require(start["os"] in ("macos", "windows") and start["native"] == "1"
            and start["input"] == "synthetic" and start["board"] == "memory"
            and start["hotkey"] == start["physical_scanout"] == "0", "wrong fixture")
    require([int(ready[k]) for k in ("records", "texts", "images", "bytes")]
            == [1000, 900, 100, 251397], "wrong sample data")
    require(lines[-1] == f"PASS desktop_load mode=round round={n} exit=1", "missing return receipt")
    require([int(done[k]) for k in ("warmup", "completed", "same_window", "after_save",
            "synthetic_reads", "writes", "sends")] == [5, 100, 1, 1001, 1002, 0, 0]
            and done["undo"] == "checked" and done["old_nodes"] == "rejected", "bad completion")
    samples = list(csv.reader(s for s in lines if s.startswith("T08_ROW,")))
    require(len(samples) == 105, "missing samples")
    for index, row in enumerate(samples, 1):
        require(len(row) == 9 and int(row[1]) == index and int(row[2]) == int(index <= 5)
                and row[3] == ("zh", "en", "empty")[index % 3]
                and all(int(item) > 0 for item in row[4:]), f"bad sample {index}")
    result = {"os": start["os"], "round": n, "arch": start["arch"],
              "size": fields("FIRST")["native"], "missed": int(done["missed"])}
    for col, phase, target in [(4, "open", 50000), (5, "search", 30000), (6, "hide", 0)]:
        values = sorted(int(row[col]) for row in samples[5:])
        times = fields("TIME", "phase=" + phase + " ")
        calc = dict(n=100, median_us=(values[49]+values[50])//2, p95_us=values[94],
                    max_us=values[-1], target_us=target, over=sum(0 < target < x for x in values))
        require(all(int(times[key]) == value for key, value in calc.items()), f"bad {phase} rollup")
        result[phase] = calc
    idle, restore, slow = fields("IDLE"), fields("RESTORE"), fields("SLOW")
    require(fields("IDLE_BEGIN")["seconds"] == "600" and int(idle["active_us"]) >= 600000000
            and idle["hidden_frames"] == idle["hidden_passes"] == "0"
            and restore["same_window"] == "1", "incomplete idle or restore")
    require(int(slow["returned_us"]) >= 2000000 and int(slow["timeout_us"]) < int(slow["returned_us"])
            and slow["late_saved"] == "0", "unverified delayed provider")
    result.update(idle=idle, memory=fields("MEMORY"), restore=restore, slow=slow,
                  stress_us={k: int(fields("STRESS", k+"=")[k]) for k in
                             ("selected_us", "search_us", "cancel_us")})
    return result


def check(directory):
    records = [verify(directory / f"load-{n}.log", n) for n in (1, 2, 3)]
    require(len({(row["os"], row["arch"], row["size"]) for row in records}) == 1, "mixed runtime")
    summary = (directory / "summary.txt").read_text(encoding="utf-8").splitlines()
    for n in (1, 2, 3):
        require([line for line in summary if line.startswith(f"load-{n} ")] == [f"load-{n} PASS"],
                f"missing successful process status {n}")
    return records


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Expected the directory containing summary.txt and load-1.log through load-3.log")
    print(json.dumps(check(Path(sys.argv[1])), indent=2))
