"""Print compact, read-only diagnostics for a player's latest local runs, including in-progress A."""
import argparse
from datetime import datetime
import json
from pathlib import Path
import re
import statistics

import Report


def running_log(logs, marker):
    """A assigns its file before the application starts but only reports the name at exit."""
    if marker["status"] != "running" or marker["side"] != "A" or marker.get("log"):
        return None
    t = datetime.strptime(marker["stamp"], "%Y%m%d-%H%M%S-%f")
    candidates = []
    for path in logs.glob("play-*.log"):
        m = re.fullmatch(r"play-(\d{8}-\d{6})\.log", path.name)
        if m:
            start = datetime.strptime(m[1], "%Y%m%d-%H%M%S")
            if -1 < (start-t).total_seconds() <= 120:
                candidates.append(path)
    # No guessing which is which if multiple attempts were made close together.
    return candidates[0] if len(candidates) == 1 else None


def extra(body, side, rows):
    lines = body.splitlines()
    by_line = {r["line"]: r for r in rows if not r.get("exclude")}
    marker = "execute=true" if side == "A" else "everything is in place; the game begins"
    info = {
        "entry_marker": any(marker in s for s in lines),
        "error_lines": [n for n, s in enumerate(lines, 1)
                        if " ERROR " in s or Report.FAULT.search(s) or "EXCEPTION_ACCESS_VIOLATION" in s][:12],
    }
    if rows:
        last = rows[-1]
        info["last_window"] = {k: last.get(k) for k in
                               ("line","n","s","real","output","draws","calls","p95","p99","settings","exclude")}
    if side == "B":
        memory = [tuple(map(int, m)) for m in re.findall(
            r"(\d+) of (\d+) MiB on the card, (\d+) beside it",body)]
        if memory:
            info["peak_local_mib"] = max(m[0] for m in memory)
            info["peak_nonlocal_mib"] = max(m[2] for m in memory)
            info["worst_budget_headroom_mib"] = min(m[1]-m[0] for m in memory)
    if not by_line:
        return info
    # Windows are non-overlapping. Thread wait times may overlap one another.
    detail = [(row,dict(Report.KV.findall(lines[i-1]))) for i,row in by_line.items()]
    info["native_weighted_fps"] = round(sum(r["n"] for r,_ in detail)/sum(r["s"] for r,_ in detail),2)
    required = (["submit_us_frame","fence_wait_us_frame","pso_wait_us_frame"] if side == "B"
                else ["recording_ms","submit_prep_ms","submit_fence_wait_ms","present_ms"])
    for metric in required:
        values = [Report.num(d,metric) for _,d in detail if metric in d]
        if len(values) == len(detail):
            info["median_"+metric] = round(statistics.median(values),3)
    if side == "A":
        mem = [Report.num(d,"process_private_mib") for _,d in detail if "process_private_mib" in d]
        if mem:
            info["peak_private_mib"] = max(mem)
    elif all(all(k in d for k in ("gt50","late","calls_by_queue","lists_by_queue")) for _,d in detail):
        info["over_50ms_intervals"] = sum(int(d["gt50"]) for _,d in detail)
        info["late_draws"] = sum(int(d["late"]) for _,d in detail)
        all_frames = sum(row["n"] for row,_ in detail)
        for field,total in [("calls_by_queue","execute_calls"),("lists_by_queue","command_lists")]:
            counts = [tuple(map(int,d[field].split(","))) for _,d in detail]
            if any(len(q) != 5 or min(q)<0 or sum(q)!=int(d[total]) for q,(_,d) in zip(counts,detail)):
                info["queue_mismatch"] = True
                break
            info[field+"_per_frame"] = [round(sum(q)/all_frames,3) for q in zip(*counts)]
    return info


def read_latest(root, side):
    logs = Report.inside(root,root/("A-Control" if side == "A" else "B-Native")/"logs")
    files = sorted(logs.glob("session-*.json"))
    if not files:
        return {"side":side,"status":"no_session"}
    path = Report.inside(root,files[-1])
    m = json.loads(path.read_text("utf-8-sig"))
    if m["side"] != side or m["version"] != Report.PROFILE or m["fg"] not in ("2x","off"):
        raise ValueError("Session header mismatch")
    if not re.fullmatch(r"\d{8}-\d{6}-\d{3}",m["stamp"]) or path.stem != "session-"+m["stamp"]:
        raise ValueError("Invalid receipt name")
    info = dict(side=side, fg=m["fg"], stamp=m["stamp"], status=m["status"],
                exit_code=m["exitCode"], settings_initial=m["initialSettings"], changed=m["settingsChanged"])
    log = m.get("log")
    if log:
        if not re.fullmatch(r"play-\d{8}-\d{6}(?:-\d{3}-(?:off|2x))?\.log", log):
            raise ValueError("Unknown log layout")
        candidate = logs/log
    else:
        candidate = running_log(logs,m)
    if not candidate:
        return info
    file = Report.inside(root,candidate)
    if not file.is_file():
        return info
    contents = file.read_text("utf-8-sig",errors="replace")
    # A partial final line can still be in the writer's buffer.
    if m["status"] == "running" and not contents.endswith("\n"):
        contents = contents.rpartition("\n")[0]
    rows, meta = Report.parse(contents,side)
    info.update(log=file.name, windows_seen=len(rows), **meta)
    info.update(Report.summarize(rows,m["fg"]))
    info.update(extra(contents,side,rows))
    return info


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lab",type=Path,required=True)
    root = parser.parse_args().lab.absolute()
    if root.resolve()!=root or not (root/"profiles.json").is_file():
        parser.error("Provide the local comparison directory")
    for group in "BA":
        try:
            print(json.dumps(read_latest(root,group),ensure_ascii=False,allow_nan=False))
        except (ValueError,TypeError,KeyError,OSError,OverflowError) as e:
            print(group, "Read error:", type(e).__name__)
