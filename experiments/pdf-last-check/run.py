"""Run the late-save experiment without changing the regular desktop suite."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('--out', type=Path, required=True, help='new evidence directory')
    parser.add_argument('--renderers', default='cpu,wgpu')
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    source = here.parent / 'desktop-comments'
    with tempfile.TemporaryDirectory(dir=os.environ.get('APOCHECK_SCRATCH')) as scratch:
        driver = Path(scratch) / 'desktop-comments'
        shutil.copytree(source, driver, ignore=shutil.ignore_patterns('runs', '__pycache__'))
        package = driver / 'apocheck'
        shutil.copyfile(here / 'timing.py', package / 'cases' / 'timing.py')
        with (package / 'slowdisk.c').open('ab') as hook:
            hook.write((here / 'rename.c').read_bytes())
        return subprocess.call([driver / 'run.sh', args.binary, '--out', args.out,
                                '--only', 'timing', '--renderers', args.renderers])


if __name__ == '__main__':
    raise SystemExit(main())
