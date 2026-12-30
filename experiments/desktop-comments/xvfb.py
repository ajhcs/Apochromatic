"""Run a command under a fresh private Xvfb and return its status."""
import os
import subprocess
import sys

screen = '-screen 0 1440x1000x24 -nolisten tcp'
sys.exit(subprocess.call(['xvfb-run', '-a', '-s', screen, sys.argv[1], '-Bu', *sys.argv[2:]], env=os.environ))
