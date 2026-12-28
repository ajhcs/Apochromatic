#!/bin/bash
# run.sh BINARY [--out NEW_DIR] [--renderers cpu,wgpu] [--only CASE,...]
# Exit: 0 all passed, 1 app defects, 2 incomplete (harness error or unsupported).
set -euo pipefail
umask 077
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
python=${APOCHECK_PYTHON:-$(command -v python3)}
export APOCHECK_SCRATCH=${APOCHECK_SCRATCH:-${TMPDIR:-/tmp}}
[[ $# -ge 1 ]] || { sed -n 2,3p "$0"; exit 64; }
args=("$@")
[[ " $* " == *" --out "* ]] || args+=(--out "$here/runs/$(date -u +%Y%m%dT%H%M%SZ)-$$")
unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS DISPLAY XAUTHORITY
lvp=$(find /usr/share/vulkan/icd.d -name "lvp_icd*.json" -print -quit 2>/dev/null || true)
export LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=${LP_NUM_THREADS:-4}
# Never silently fall back to a hardware ICD in this software-only runner.
export VK_DRIVER_FILES="${lvp:-/dev/null}"
export APOCHECK_PRIVATE_DISPLAY=1 PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
guard=(); command -v python-job >/dev/null && guard=(python-job --)
exec "${guard[@]}" "$python" -Bu "$here/xvfb.py" "$python" "$here/run.py" "${args[@]}"
