"""Read-only inventory for one host. Only managed inputs, never game run/."""
import base64
import hashlib
import json
import os
from pathlib import Path
import stat
import sys


def digest(path):
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ValueError("not a regular file")
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def snapshot(root, name, target, units=Path("/etc/systemd/system")):
    instance = root / name
    workspace = instance / "workspace"
    state = {}
    try:
        for parent in (instance, instance / "bin", workspace, workspace / target):
            if not stat.S_ISDIR(parent.lstat().st_mode):
                return state
        if os.path.lexists(workspace / "run/server"):
            return state
        binary = instance / "bin/enderpin"
        if os.access(binary, os.X_OK):
            state["binary"] = digest(binary)
        state["unit"] = digest(units / ("enderpin-" + name + ".service"))
        for filename in ("enderpin.toml", "enderpin.lock"):
            path = workspace / filename
            info = path.lstat()
            if not stat.S_ISREG(info.st_mode) or info.st_size > 16 * 1024 * 1024:
                return state
            state[filename] = base64.b64encode(path.read_bytes()).decode()
        files = {}
        for directory in (workspace / target / "files", workspace / "shared"):
            if not stat.S_ISDIR(directory.lstat().st_mode):
                return state
            pending = [directory]
            while pending:
                for path in pending.pop().iterdir():
                    if stat.S_ISDIR(path.lstat().st_mode):
                        pending.append(path)
                    else:
                        files[str(path.relative_to(workspace))] = digest(path)
        state["files"] = files
    except (OSError, ValueError):
        pass  # Incomplete evidence always takes the full staging path.
    return state


if __name__ == "__main__":
    request = json.load(sys.stdin)
    print(json.dumps({item["name"]: snapshot(Path(request["root"]), item["name"], item["target"])
                      for item in request["instances"]}))
