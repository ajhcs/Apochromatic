"""Run the desktop regression suite. Start it through run.sh, which makes the private display."""
import argparse
import importlib
import json
import os
import pkgutil
import platform
import sys
import time
import traceback
import unittest
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from apocheck import cases, core, outline


def load():
    """Every apocheck.cases module lists CASES = [(name, function), ...]."""
    found = {}
    for info in sorted(pkgutil.iter_modules(cases.__path__), key=lambda m: m.name):
        for name, fn in importlib.import_module(f'apocheck.cases.{info.name}').CASES:
            assert name not in found, name
            found[name] = (info.name, fn)
    return found


def run_case(display, binary, renderer, name, group, fn, out):
    tag = f'{renderer}-{name}'
    row = dict(case=name, group=group, renderer=renderer, evidence=tag)
    start = time.monotonic()
    case = None
    try:
        with core.scratch_dir(os.environ.get('APOCHECK_SCRATCH')) as scratch:
            case = core.Case(display, binary, renderer, scratch, out / tag)
            try:
                fn(case)
                row['status'] = 'pass'
            finally:
                case.keep()
    except core.AppDefect as e:
        row.update(status='app_defect', message=str(e))
        trace = traceback.format_exc()
    except core.Unsupported as e:
        row.update(status='unsupported', message=str(e))
        trace = traceback.format_exc()
    except Exception as e:
        row.update(status='harness_error', message=f'{type(e).__name__}: {e}')
        trace = traceback.format_exc()
    if row['status'] != 'pass' and case:
        (case.evidence / 'traceback.txt').write_text(trace)
    if case:
        row.update(detected=case.detected, windows=case.windows, facts=case.notes)
    row['seconds'] = round(time.monotonic() - start, 2)
    return row


def main():
    everything = load()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('binary', type=Path)
    p.add_argument('--out', type=Path, required=True, help='new directory for results and evidence')
    p.add_argument('--renderers', default='cpu,wgpu')
    p.add_argument('--only', help='comma-separated case or group names')
    a = p.parse_args()
    binary = a.binary.resolve(strict=True)
    renderers = a.renderers.split(',')
    if set(renderers) - {'cpu', 'wgpu'} or len(renderers) != len(set(renderers)):
        p.error('Choose cpu, wgpu or cpu,wgpu')
    if not binary.is_file() or not os.access(binary, os.X_OK):
        p.error(f'{binary} is not executable')
    wanted = set(a.only.split(',')) if a.only else None
    if wanted and (unknown := wanted - set(everything) - {g for g, _ in everything.values()}):
        p.error(f'Unknown cases: {sorted(unknown)}. Known: {sorted(everything)}')
    a.out.mkdir(parents=True)
    out = a.out.resolve()
    before = core.sha256(binary)
    result = dict(schema='apocheck-result-v1', started=datetime.now(timezone.utc).isoformat(timespec='seconds'),
                  binary=str(binary), sha256=before, host=platform.platform(), window=core.SIZE,
                  partial=bool(wanted) or len(renderers) < 2, cases=[])
    # The detectors must reject the known bad evidence before they judge a build.
    log = open(out / 'selftest.txt', 'w')
    own = unittest.TextTestRunner(stream=log, verbosity=2).run(
        unittest.defaultTestLoader.discover(str(HERE / 'tests'), top_level_dir=str(HERE)))
    log.close()
    result['selftest'] = dict(run=own.testsRun, failed=len(own.failures) + len(own.errors), skipped=len(own.skipped))
    print('Self-test:', result['selftest'], flush=True)
    if not own.testsRun or not own.wasSuccessful() or own.skipped:
        (out / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print('The detectors failed their own controls. See', out / 'selftest.txt')
        return 2
    display = core.Display()
    for renderer in renderers:
        for name, (group, fn) in everything.items():
            if wanted and not wanted & {name, group}:
                continue
            row = run_case(display, binary, renderer, name, group, fn, out)
            result['cases'].append(row)
            print(f"{row['status']:<14}{renderer:<5}{name:<28}{row['seconds']:>7.1f}s  {row.get('message', '')[:200]}", flush=True)
            totals = {s: sum(r['status'] == s for r in result['cases'])
                      for s in ('pass', 'app_defect', 'harness_error', 'unsupported')}
            result.update(totals=totals, renderer_agreement=outline.compare_renderers(result['cases']), binary_unchanged=core.sha256(binary) == before)
            (out / 'result.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    pairs = result.get('renderer_agreement', [])
    split = [f"{r['case']}/{r['stage']}" for r in pairs if r['ok'] is False]
    if len(renderers) > 1:
        print(f"CPU and WGPU geometry agree at {sum(r['ok'] is True for r in pairs)}/{len(pairs)} stages"
              f" (agreement is not correctness){'; differ: ' + ', '.join(split) if split else ''}")
    print('Totals:', result.get('totals'), 'sha256', before)
    print('Result:', out / 'result.json')
    totals = result.get('totals') or {}
    if not totals or totals['harness_error'] or totals['unsupported'] or not result['binary_unchanged']:
        return 2
    return 1 if totals['app_defect'] or split else 0


if __name__ == '__main__':
    try:
        code = main()
    except Exception:      # 1 is reserved for app defects
        traceback.print_exc()
        code = 2
    sys.exit(code)
