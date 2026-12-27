"""Analyze Kestrel Native Lab session receipts and logs. No launching, uploads or game I/O."""
from collections import Counter
from datetime import datetime
from pathlib import Path
import argparse
import csv
import io
import json
import math
import os
import re
import statistics
import sys

PROFILE = '0.40.0-native.1'
ANSI = re.compile(r'\x1b\[[\d;]*m')
KV = re.compile(r'(\w+)=([^\s]+)')
PACING = re.compile(r'times between presents over (\d+) frames: .*?median ([\d.]+), 95th percentile ([\d.]+), 99th ([\d.]+), longest ([\d.]+);')
FG = re.compile(r"frame generation FSR 2x: per second ([\d.]+) of the title's frames, ([\d.]+) presented by it \(([\d.]+) generated\)")
FAULT = re.compile(r'0x887a000[56]|0x887a0007|host GPU failure|device (?:was )?(?:lost|removed):|device removed after|the game cannot start:|panicked at',re.I)
START = re.compile(r'^\d{4}-\d{2}-\d{2}T[\d:.]+Z')
MIN_RUN=12
MIN_DRAWS=2000
WARM_WINDOWS=2


def seconds(s):
    m=START.match(s)
    if not m:return None
    return datetime.fromisoformat(m[0].replace('Z','+00:00')).timestamp()


def num(keys,n):
    v=float(keys[n])
    if not math.isfinite(v) or v<0:raise ValueError(n)
    return v


def parse(text,side):
    if side not in ('A','B'):raise ValueError(side)
    rows=[]
    faults=[]
    pending=None
    previous=None
    fg=[]
    rt=False
    size=False
    traced=False
    marker=None
    unexpected=0
    for no,line in enumerate(text.splitlines(),1):
        s=ANSI.sub('',line)
        if not s or not s[0].isdigit():continue
        if FAULT.search(s) and not faults:faults.append(no)
        if 'DRED partial progress' in s or 'last command at' in s:marker=no
        try:
            if side=='B':
                if 'KN_NATIVE_SAMPLE ' not in s:continue
                data=dict(KV.findall(s))
                if data.get('rev')!='1':raise ValueError('telemetry revision')
                n=int(data['frames']);sec=num(data,'seconds')
                if n<1 or sec<=0:raise ValueError('frames')
                if abs(num(data,'fps')-n/sec)>0.15:raise ValueError('inconsistent fps')
                rows.append(dict(line=no,n=n,s=sec,real=n/sec,output=num(data,'shown_fps'),p95=num(data,'p95_ms'),
                  p99=num(data,'p99_ms'),longest=num(data,'max_ms'),draws=num(data,'draws'),late=num(data,'late'),
                  calls=num(data,'execute_calls')/n,lists=num(data,'command_lists')/n,
                  wait_us=num(data,'pso_wait_us_frame'),generated=num(data,'generated')/sec,
                  settings=data['rt']=='true' and data['output']=='3840x2160' and data['render']=='2224x1248' and data['up']=='FSR'))
                continue
            if 'Kestrel-Next drive requests' in s:traced='pacing_trace=true' in s and 'execute=true' in s and 'version="0.30.2"' in s
            if 'host ray tracing: on' in s:rt=True
            if 'host ray tracing: off' in s:rt=False
            if "the title made its FidelityFX context" in s or "the title's upscaler context made" in s:
                size='max_render=2224x1248' in s and 'max_upscale=3840x2160' in s and ('FSR:' in s or 'upscaler="FSR"' in s)
            if 'adaptive_lod: active' in s:traced=False
            if (gen:=FG.search(s)):
                when=seconds(s)
                if when is not None:fg.append((when,*map(float,gen.groups())))
            if (pace:=PACING.search(s)):
                pending=None
                previous=(seconds(s),*map(float,pace.groups()))
            if 'submission window' in s and 'game_fps='in s:
                when=seconds(s);data=dict(KV.findall(s))
                n=int(data['frames']);sec=num(data,'elapsed_us')/1e6
                if previous is None or when is None or previous[0] is None or abs(when-previous[0])>1 or abs(previous[1]-n)>1 or n<1 or sec<=0:
                    previous=pending=None
                    unexpected+=1
                    continue
                if abs(num(data,'game_fps')-n/sec)>0.15:raise ValueError('inconsistent fps')
                pending=dict(line=no,n=n,s=sec,real=n/sec,output=None,p95=previous[3],p99=previous[4],
                    longest=previous[5],draws=num(data,'draws_per_frame'),late=None,calls=None,lists=None,
                    wait_us=None,generated=None,settings=rt and size and traced,at=when)
                rows.append(pending)
                previous=None
            if pending and 'main graphics/compute submissions' in s:
                data=dict(KV.findall(s));when=seconds(s)
                if when is not None and 0<=when-pending['at']<=1 and int(data['frames'])==pending['n']:
                    pending.update(calls=num(data,'execute_calls')/pending['n'],lists=num(data,'command_lists')/pending['n'])
                pending=None
        except (ValueError,KeyError,ZeroDivisionError,OverflowError):
            unexpected+=1
            pending=previous=None
    if side=='A':
        for row in rows:
            when=row.pop('at')
            if fg:
                nearest=min(fg,key=lambda x:abs(x[0]-when))
                if abs(nearest[0]-when)<3.25:
                    row.update(output=nearest[2],generated=nearest[3])
    return rows,dict(fault_line=faults[0] if faults else None,dred_line=marker,malformed=unexpected)


def valid(sample,fg):
    if not sample["settings"]:return "画质或遥测不匹配"
    if sample['draws']<MIN_DRAWS:return "低绘制量"
    if sample['s']<4 or sample['s']>8.5:return "时长异常"
    if sample['calls'] is None or sample['calls']<=0:return "缺少提交数据"
    if fg=='2x' and (not sample["generated"] or not sample["output"] or sample["output"]<1.3*sample["real"]):return "帧生成未实测生效"
    if fg=='off' and sample["generated"]:return "出现了生成帧"
    if sample['p95']>sample['p99'] or sample['p99']>sample['longest']:return "帧时异常"
    return ""


def summarize(rows,expected):
    count=Counter()
    valid_rows=[]
    warm=0
    for r in rows:
        why=valid(r,expected)
        if not why and warm<WARM_WINDOWS:
            warm+=1
            why="进场预热"
        if not why:
            if expected=='off':r['output']=r['real']
            valid_rows.append(r)
        r['exclude']=why
        if why:count[why]+=1
    med=lambda k: round(statistics.median(r[k] for r in valid_rows if r[k] is not None),3) if any(r[k] is not None for r in valid_rows) else None
    return dict(windows=len(valid_rows),lost=dict(count),seconds=round(sum(r['s'] for r in valid_rows),1),
                medians={k:med(k) for k in ('real','output','draws','p95','p99','calls','lists','wait_us')},
                longest_ms=max((r['longest']for r in valid_rows),default=None))


def inside(root,item):
    if not item.is_relative_to(root) or item.resolve()!=item or item.is_symlink():
        raise ValueError("Outside this lab")
    return item


def inspect(root,side,marker):
    logs=marker.parent
    m=json.loads(inside(root,marker).read_text('utf-8-sig'))
    fg=m['fg']
    if m['side']!=side or fg not in ('off','2x') or m['version']!=PROFILE:raise ValueError('wrong lab or mode')
    name=m.get("log") or ''
    if name and not re.fullmatch(r'play-[0-9-]+(?:-(?:off|2x))?\.log',name):raise ValueError("unknown log name")
    record=dict(id=marker.stem,side=side,fg=fg,stamp=m['stamp'],status=m['status'],changed=m['settingsChanged'],log=name)
    f=inside(root,logs/name) if name else None
    if not f or not f.is_file():
        return dict(record,issue="等待游戏日志" if m['status'] in ('running','opening') else "没有产生游戏日志"),[]
    body=f.read_text('utf8',errors='replace')
    rows,meta=parse(body,side)
    summary=summarize(rows,fg)
    issue=''
    if meta['fault_line']:issue='运行故障'
    elif m['status']!='ended' or m['exitCode']!=0:issue='运行中' if m['status']=='running' else '异常退出'
    elif not m.get('initialSettings') or m['settingsChanged']:issue='配置有改动'
    elif meta['malformed']:issue='采样不完整'
    elif summary['windows']<MIN_RUN:issue='有效时长不足'
    for row in rows:row.update(side=side,fg=fg,id=marker.stem)
    return dict(record,issue=issue,**meta,**summary),rows


def comparisons(records):
    pairs=[]
    for mode in ['off','2x']:
        last={s:next((r for r in reversed(records) if r['side']==s and r['fg']==mode),None) for s in 'AB'}
        if not all(last.values()):continue
        a,b=last['A'],last['B']
        c=dict(fg=mode,a=a['id'],b=b['id'])
        if a['issue'] or b['issue']:
            c.update(reason="最近一对尚未通过完整性检查")
        elif abs(b['medians']['draws']/a['medians']['draws']-1)>.20:
            c.update(reason="绘制量差异超过 20%，请先核对路线和画质")
        elif min(a['seconds'],b['seconds'])/max(a['seconds'],b['seconds'])<.7:
            c.update(reason="有效时长差异过大")
        else:
            c.update(percent={k:round(100*(b['medians'][k]/a['medians'][k]-1),2) if a['medians'][k] else None for k in ['real','output','p95','p99','calls']})
        pairs.append(c)
    return pairs


def fmt(x):
    return '—' if x is None else f"{x:.2f}"


def write(root,target,content):
    path=inside(root,root/target)
    scratch=inside(root,path.with_suffix(path.suffix+'.new-'+str(os.getpid())))
    with scratch.open('x',encoding='utf-8-sig',newline='')as stream:stream.write(content)
    scratch.replace(path)


def run(root):
    root=root.absolute()
    if root.resolve()!=root or not (root/'profiles.json').is_file():raise ValueError("Expected a local lab")
    records=[];samples=[]
    for side,sub in [('A','A-Control'),('B','B-Native')]:
        logs=inside(root,root/sub/'logs')
        for file in sorted(logs.glob('session-*.json')):
            try:
                item,rows=inspect(root,side,file)
                records.append(item);samples.extend(rows)
            except (ValueError,TypeError,KeyError,OSError)as e:print(file.name,'not readable:',str(e)[:150])
    records.sort(key=lambda r:r['stamp'])
    pairs=comparisons(records)
    lines=['# Kestrel Native Lab · 本机对照','',datetime.now().astimezone().isoformat(timespec='seconds')+'  |  A：v0.30.2   B：Native','']
    if not records:lines+=['尚无游戏样本。预检、菜单渲染、管线预编译不计入成绩。','']
    else:
        lines+=['| 开始 | 组 | FG | 有效秒 | 原生 FPS | 输出 FPS | P95 ms | P99 ms | 每帧提交 | 每帧绘制 | 状态 |',
                '|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|']
        for r in records:
            d=r.get('medians',{})
            nums=' | '.join(fmt(d.get(k))for k in ('real','output','p95','p99','calls','draws'))
            lines.append(f"| {r['stamp']} | {r['side']} | {r['fg']} | {r.get('seconds',0)} | {nums} | {r['issue'] or '可比较'} |")
        lines.append('')
        for p in pairs:
            if 'reason' in p:lines.append(f"- {p['fg']}：{p['reason']}。")
            else:
                pc=p['percent']
                lines.append(f"- {p['fg']} 最新一对 B 相对 A：原生 FPS {fmt(pc['real'])}%，输出 FPS {fmt(pc['output'])}%，P95 帧时 {fmt(pc['p95'])}%，每帧队列调用 {fmt(pc['calls'])}%。仅同一路线、相同视角与相近光照下有参考价值。")
    lines+=['','## 统计口径','',
        '4K 输出，FSR Balanced（2224×1248），RT 开。帧生成开关分组，不把输出帧当作原生帧。排除前两段符合条件的预热窗口、每帧绘制少于 2,000 的窗口及关键数据缺失样本；每组至少 12 段。请肉眼确认同一路线，绘制量阈值不能完全区分加载、过场和驾驶。',
        '', '取约 5 秒窗口统计值的中位数，不是整场逐帧百分位。A 的输出 FPS 取最近帧生成报告，B 按窗口内实交的画面数计算；菜单和过场可能暂停插帧。提交数只比较主图形/计算队列批次，不含复制、显示与插帧，两个后端的绘制统计范围也有差别。',
        '', '故障、改设置或样本太少时仍保留日志，不会产生胜负结论。没有自动提交到 PortWatch。']
    detail=dict(version=PROFILE,sessions=records,pairs=pairs)
    write(root,'results.json',json.dumps(detail,ensure_ascii=False,indent=2)+'\n')
    data=io.StringIO()
    writer=csv.DictWriter(data,fieldnames=['id','side','fg','line','n','s','real','output','generated','draws','calls','lists','late','wait_us','p95','p99','longest','settings','exclude'])
    writer.writeheader();writer.writerows(samples)
    write(root,'windows.csv',data.getvalue())
    write(root,'results.md','\n'.join(lines)+'\n')
    print('\n'.join(lines[:min(18,len(lines))]))
    return detail


if __name__=='__main__':
    if sys.stdout and hasattr(sys.stdout,'reconfigure'):sys.stdout.reconfigure(encoding='utf8',errors='replace')
    run(Path(__file__).resolve().parent)
