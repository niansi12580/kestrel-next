"""Verify a completed private lab; only --open-for-player enables the two Play entries."""
from datetime import datetime
import argparse
import json
import os
from pathlib import Path
import re

from stage import TAG, TID, STABLE, guard, hashfile, install, layout, name, real, snapshot, text


def verify(lab, daily, build):
    a, b, native = layout(lab)
    cfg = json.loads(real(lab / 'profiles.json').read_bytes())
    index = real(lab / 'lab-files.json')
    manifest = json.loads(index.read_bytes())
    seal = hashfile(index)
    guard(cfg['version'] == manifest['version'] == TAG and cfg['private_local_only'], 'Unexpected lab')
    guard(not os.path.lexists(lab / '.ready'), 'This lab has already been opened to the player')
    guard(not lab.is_relative_to(daily) and not daily.is_relative_to(lab), 'Daily and test profiles overlap')
    for relative, sha in manifest['hashes'].items():
        path = real(lab / name(relative))
        guard(hashfile(path) == sha and path.stat().st_nlink == 1, f'File mismatch: {relative}')
    for target in [a / 'bin/kestrel-next.exe', daily / 'bin/kestrel-next.exe']:
        guard(hashfile(target) == STABLE, 'Not the pinned control')
    game = real(Path(text(daily / 'game_dir.txt').strip()), True)
    guard(hashfile(game / 'game_scarlett_master.exe') == cfg['game_sha'], 'Player source mismatch')
    guard(snapshot(daily) == cfg['initial'], 'Daily profile has changed')
    for side, directory in [('A', a), ('B', b)]:
        copy = snapshot(directory)
        guard(copy.keys() == cfg['initial'].keys(), 'Unexpected profile contents')
        for rel, digest in copy.items():
            expected = manifest['settings'][side] if rel == f'data/{TID}/settings.ini' else cfg['initial'][rel]
            guard(digest == expected and (directory / rel).stat().st_nlink == 1
                  and not (directory / rel).samefile(daily / rel), f'{side} is not isolated: {rel}')
        logs = real(directory / 'logs', True)
        guard(not list(logs.glob('play-*')) and not list(logs.glob('session-*')), 'Play in progress')
    # Each of these log types comes from a different process. No fake sessions.
    controls = sorted((a / 'logs').glob('dryrun-*.log'))
    preflights = sorted((b / 'logs').glob('check-*.log'))
    guard(len(controls) >= 3 and len(preflights) >= 4, 'Check all four launchers and 00 first')
    for f in controls[-3:]:
        raw = f.read_bytes()
        log = raw.decode('utf-16' if raw.startswith(b'\xff\xfe') else 'utf-8-sig')
        guard(all(s in log for s in ('execute=false', 'pacing_trace=true', 'not executing', 'version="0.30.2"'))
              and 'execute=true' not in log, 'Control did not perform a dry run')
    for f in preflights[-4:]:
        log = text(f)
        guard(all(s in log for s in ('KN_NATIVE_CHECK ', 'ready=true', 'title_started=false',
              f"programs={cfg['inventory']['standard']} pipelines={cfg['inventory']['pipeline_rows']}"))
              and 'the game begins' not in log, 'Isolated check failed')
    guard({f.stem.rsplit('-', 1)[-1] for f in preflights} == {'2x', 'off'}, 'Check both FG choices')
    checks = real(build / 'checks', True)
    log = text(sorted(checks.glob('native-prepare-*.log'))[-1])
    match = re.search(r'every pipeline is compiled.*?: (\d+) of (\d+) compiled in ([\d.]+) minutes, 100 %.*?'
                      r' 0 cannot be; (\d+) kept on disk;.*?0 refused by the driver, 0 damaged.*?, 0 not', log)
    guard(match and int(match[1]) > 0 and match[1] == match[2] == match[4]
          and 'KN_NATIVE_PREPARED ready=true title_started=false' in log and 'the game begins' not in log,
          'No complete, error-free precompile proof')
    guard(hashfile(native / 'darner_native.dll') ==
          hashfile(build / 'native-build/x86_64-pc-windows-msvc/release/darner_native.dll'), 'Stale native DLL')
    guard(hashfile(index) == seal, 'File list changed while checking')
    return dict(time=datetime.now().astimezone().isoformat(timespec='seconds'), version=TAG, local_only=True,
                seal=seal, pins=len(manifest['hashes']), copies=2, progress_per_copy=cfg['progress_count'],
                adapter=cfg['adapter'], programs=cfg['inventory']['entries'], pipelines=cfg['inventory']['pipeline_rows'],
                pso_compiled=int(match[1]), pso_minutes=float(match[3]), pso_not_kept=0, pso_failed=0,
                warm_check=True, title_started=False, gameplay_sessions=0)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ['lab', 'daily', 'build']:
        parser.add_argument('--' + key, required=True, type=Path)
    parser.add_argument('--open-for-player', action='store_true')
    opt = parser.parse_args()
    lab, daily, build = (real(p.absolute(), True) for p in [opt.lab, opt.daily, opt.build])
    report = verify(lab, daily, build)
    receipt = (json.dumps(report, ensure_ascii=False, indent=2) + '\n').encode('utf-8')
    print(receipt.decode('utf-8'))
    if opt.open_for_player:
        install(build, 'checks/acceptance.json', receipt)
        install(lab, '.ready', (report['seal'] + '\n').encode('ascii'))
        guard(text(lab / '.ready').strip() == hashfile(lab / 'lab-files.json'), 'Bad seal')
        print('Local checks complete. No title was launched.')
