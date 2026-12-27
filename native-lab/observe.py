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


def rear_samples(lines):
    """Count observed samples, not whole frames or all full-resolution pixels."""
    totals = dict(samples=0, masks=0, motion_fits=0, rear_changes=0, shade_changes=0,
                  body_but_no_mask=0, missing_stencil=0, kept_paint=0, edge_pass_samples=0, edge_changes=0, malformed=0)
    for line in lines:
        if "KN_NATIVE_CAR_SAMPLE " not in line:
            continue
        fields = dict(Report.KV.findall(line.split("KN_NATIVE_CAR_SAMPLE ",1)[1]))
        try:
            w, h = map(int, fields["box"].split("x"))
            stencil,body,seed,covered,rear,shade,fr,fs,paint = (int(fields[k]) for k in
                ("stencil","body","seed","covered","rear","shade","fixed_rear","fixed_shade","paint_kept"))
            if not (fields["step"]=="8" and 0<=w<=4096 and 0<=h<=4096
                    and 0<=seed<=body<=stencil and 0<=fr<=rear and 0<=fs<=shade
                    and 0<=covered and 0<=paint<=shade):
                raise ValueError("bad counters")
            fit = float(fields["car_px"]) >= 0 and float(fields["road_px"]) >= 0
            edge=int(fields.get("edge_changes","0"))
            if edge<0: raise ValueError("bad edge counter")
        except (KeyError,TypeError,ValueError):
            totals["malformed"]+=1
            continue
        has = w > 0 and h > 0 and covered>0
        totals["samples"]+=1
        totals["masks"]+=int(has)
        totals["missing_stencil"]+=int(not stencil)
        totals["body_but_no_mask"]+=int(body>0 and not has)
        totals["motion_fits"]+=int(has and fit)
        totals["rear_changes"]+=int(fr>0)
        totals["shade_changes"]+=int(fs>0)
        totals["kept_paint"]+=int(paint>0)
        totals["edge_pass_samples"]+=int("edge_changes" in fields)
        totals["edge_changes"]+=int(edge>0)
    return totals


def amd_latency(lines):
    """Differentiate driver initialization, accepted input ticks, and FG marks.

    Values are cumulative in one process. A closed log records active=false,
    not the absence of previously paced ticks. update_us is not click latency.
    """
    state = {"driver": "unknown", "event": "none", "accepted_input": False,
             "fg_markers": False, "malformed": 0}
    counters = ("input_ticks", "render_end", "real", "generated", "errors")
    for line in lines:
        if "KN_NATIVE_AL2 " in line:
            fields = dict(Report.KV.findall(line.split("KN_NATIVE_AL2 ",1)[1]))
            if fields.get("driver") in ("ready", "unavailable"):
                state["driver"] = fields["driver"]
                state["requested"] = fields.get("requested") == "true"
            if "failed" in fields:
                state["failure"] = fields["failed"]
                state["active"] = False
            continue
        if "KN_NATIVE_AL2_SAMPLE " not in line:
            continue
        fields = dict(Report.KV.findall(line.split("KN_NATIVE_AL2_SAMPLE ",1)[1]))
        try:
            values = {k:int(fields[k]) for k in counters}
            if (fields["event"] not in ("enabled","disabled","sample","closed")
                    or any(fields[k] not in ("true","false") for k in ("active","requested"))
                    or any(v<state.get(k,0) for k,v in values.items())):
                raise ValueError("bad latency sample")
        except (KeyError,TypeError,ValueError):
            state["malformed"] += 1
            continue
        state.update(values, event=fields["event"], requested=fields["requested"]=="true",
                     active=fields["active"]=="true" and "failure" not in state,
                     accepted_input=values["input_ticks"]>0,
                     fg_markers=all(values[k]>0 for k in ("render_end","real","generated")))
    return state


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
        if "KN_NATIVE_AL2" in body:
            info["anti_lag2"] = amd_latency(lines)
        if "KN_NATIVE_CAR ready=" in body:
            info["car_layer"] = next((s.split("ready=",1)[1].split()[0] for s in lines
                                      if "KN_NATIVE_CAR ready=chase-" in s), "unknown")
            info["car_samples"] = rear_samples(lines)
        info["hud_after_fg"] = "KN_NATIVE_HUD actual=post_fg" in body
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
