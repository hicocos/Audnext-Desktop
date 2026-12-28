"""Use a synthetic fresh cache to exercise the native update UI without a network request."""
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from offline_fixture import save_previews


def run(app):
    manifest = Path("Cargo.toml").read_text(encoding="utf8")
    major, minor, patch = map(int, re.search(r'^version = "(\d+)\.(\d+)\.(\d+)"', manifest, re.M).groups())
    tag = f"v{major}.{minor}.{patch + 1}"
    now = int(time.time())
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        mac = sys.platform == "darwin"
        directory = (root / "Library/Application Support" if mac else root) / "Audnext/Desktop/updates"
        directory.mkdir(parents=True)
        state = directory / "state.json"
        sizes = {"portable": 53505268, "setup": 36438352, "mac": 14042329}
        fixture = {
            "checked": now, "attempted": now,
            "release": {
                "tag": tag,
                "notes": "优化书架和迷你播放器的使用体验。\n• 更快地打开最近听过的专辑。\n• 修复切换章节后进度显示不准确的问题。",
                "packages": [{"kind": k, "tag": tag, "sha256": "ba" * 32, "size": size} for k, size in sizes.items()],
            }
        }
        state.write_text(json.dumps(fixture), encoding="utf8")
        env = dict(os.environ, AUDNEXT_TEST_RENDER=str(root), AUDNEXT_SMOKE_PORT="0")
        env["AUDNEXT_FIXTURE_HOME" if mac else "LOCALAPPDATA"] = str(root)
        if not mac:
            setup = Path("build/packages") / f"Audnext-Desktop-{major}.{minor}{'.'+str(patch) if patch else ''}-Windows-x64-Setup.exe"
            assert setup.exists()
            env["AUDNEXT_TEST_SETUP"] = str(setup.resolve())
        subprocess.run([app, "--update-smoke"], env=env, timeout=40, check=True)
        saved = json.loads(state.read_text(encoding="utf8"))
        assert saved["later_tag"] == tag and saved["later_at"] >= now
        assert saved["checked"] == now and saved["attempted"] == now
        assert not saved["disabled"]
        installed = Path(app).with_name("Audnext.install").exists()
        names = ("update-installed",) if installed else ("update-notice", "update")
        save_previews(root, Path("build/previews"), ("update",) if mac else names)
        print("Fresh cached update displayed and snoozed without login or download")


if __name__ == "__main__":
    run(sys.argv[1])
