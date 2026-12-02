# SPDX-License-Identifier: GPL-3.0-or-later
"""Host-clipboard pyclip for Waydroid's clipboard manager.

The session process runs with WAYLAND_DISPLAY pointing at the per-instance
compositor, so Waydroid's own pyclip would copy between Android and the guest's
private selection. bdroidd puts this module first on PYTHONPATH and passes the
display it inherited from the desktop; wl-copy and wl-paste then talk to the
real host clipboard.
"""

import os
import shutil
import subprocess
import sys

TIMEOUT_SECONDS = 5


def _host_env():
    env = os.environ.copy()
    display = env.get("BDROID_HOST_WAYLAND_DISPLAY")
    if display:
        env["WAYLAND_DISPLAY"] = display
        runtime = env.get("BDROID_HOST_XDG_RUNTIME_DIR")
        if runtime:
            env["XDG_RUNTIME_DIR"] = runtime
    return env


def _require_tools():
    missing = [tool for tool in ("wl-copy", "wl-paste") if shutil.which(tool) is None]
    if missing:
        print(
            "bdroid: host clipboard disabled: install wl-clipboard (missing "
            + ", ".join(missing)
            + ")",
            file=sys.stderr,
        )
        raise ImportError("wl-clipboard is not installed")


_require_tools()


def copy(text):
    subprocess.run(
        ["wl-copy", "--type", "text/plain;charset=utf-8"],
        input=text.encode("utf-8"),
        env=_host_env(),
        check=True,
        timeout=TIMEOUT_SECONDS,
    )


def paste():
    result = subprocess.run(
        ["wl-paste", "--no-newline"],
        env=_host_env(),
        check=True,
        timeout=TIMEOUT_SECONDS,
        capture_output=True,
    )
    return result.stdout.decode("utf-8", "replace")
