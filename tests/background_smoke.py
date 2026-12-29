"""Exercise native close, reopen and explicit Quit in a fresh OS user-data directory."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def windows(binary, env, enabled):
    import ctypes as c
    from ctypes import wintypes as w

    user = c.WinDLL("user32", use_last_error=True)
    enum = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes = (enum, w.LPARAM)
    user.GetWindowThreadProcessId.argtypes = (w.HWND, c.POINTER(w.DWORD))
    user.GetWindowTextW.argtypes = (w.HWND, w.LPWSTR, c.c_int)
    user.IsWindowVisible.argtypes = (w.HWND,)
    user.IsIconic.argtypes = (w.HWND,)
    user.PostMessageW.argtypes = (w.HWND, w.UINT, w.WPARAM, w.LPARAM)
    user.GetPropW.argtypes = (w.HWND, w.LPCWSTR)
    user.GetPropW.restype = w.HANDLE
    started = time.perf_counter()
    proc = subprocess.Popen([binary, "--background-smoke"], env=env)
    main = None

    @enum
    def find(hwnd, _):
        nonlocal main
        pid = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
        if pid.value == proc.pid and user.IsWindowVisible(hwnd):
            title = c.create_unicode_buffer(128)
            user.GetWindowTextW(hwnd, title, len(title))
            if title.value == "Audnext":
                main = hwnd
                return False
        return True

    def wait(predicate, description):
        for _ in range(240):
            assert proc.poll() is None, (description, proc.returncode)
            if predicate():
                return
            time.sleep(.05)
        raise AssertionError(description)

    def post(message, wp, lp=0):
        assert user.PostMessageW(main, message, wp, lp), c.get_last_error()

    def hidden():
        return not user.IsWindowVisible(main) or user.IsIconic(main)

    try:
        wait(lambda: (user.EnumWindows(find, 0), main)[1], "missing window")
        print(f"process_to_visible_window_ms={(time.perf_counter() - started) * 1000:.1f}", flush=True)
        post(0x0112, 0xF060)  # WM_SYSCOMMAND / SC_CLOSE
        if enabled:
            wait(hidden, "X did not hide the window")
            if user.GetPropW(main, "Audnext.Desktop.Background.1"):
                # A second normal launch should hand off to the existing process.
                subprocess.run([binary], env=env, check=True, timeout=15)
                wait(lambda: not hidden(), "second launch did not restore the original window")
                post(0x0112, 0xF060)
                wait(hidden, "second close failed")
                post(0x8000 + 0x428, 0, (1 << 16) | 0x0400)  # NIN_SELECT
                wait(lambda: not hidden(), "notification icon did not reopen the window")
                print("Tray restore and relaunch passed")
            else:
                # A virtual desktop may lack Explorer. Never strand the app.
                assert user.IsIconic(main)
                print("Shell unavailable, verified taskbar fallback")
            post(0x0112, 0xE320)  # explicit system-menu Quit
        assert proc.wait(timeout=15) == 0
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def main(binary):
    with tempfile.TemporaryDirectory() as root:
        env = dict(os.environ)
        env["LOCALAPPDATA" if os.name == "nt" else "HOME"] = root
        base = Path(root) if os.name == "nt" else Path(root) / "Library/Application Support"
        settings = base / "Audnext/Desktop/background"
        for enabled in (True, False):
            if not enabled:
                settings.parent.mkdir(parents=True, exist_ok=True)
                settings.write_bytes(b"0")
            env["AUDNEXT_EXPECT_BACKGROUND"] = str(int(enabled))
            if os.name == "nt":
                windows(binary, env, enabled)
            else:
                subprocess.run([binary, "--background-smoke"], env=env, check=True, timeout=20)
            print("Native close test passed, background =", enabled, flush=True)


if __name__ == "__main__":
    main(str(Path(sys.argv[1]).resolve()))
