"""Invoked as the instance account, never as root. No service control operations."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile


def checksum(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def service_id(name):
    info = subprocess.check_output(["systemctl", "show", "enderpin-" + name + ".service",
                                    "-p", "MainPID,InvocationID,ActiveState"], text=True)
    fields = dict(line.split("=", 1) for line in info.splitlines())
    if fields["ActiveState"] != "active" or int(fields["MainPID"]) <= 0 or not fields["InvocationID"]:
        raise RuntimeError("binary-only upgrade requires a running instance")
    return fields["InvocationID"] + ":" + fields["MainPID"]


def check_candidate(binary, root, target, version):
    if subprocess.check_output([binary, "--version"], text=True).strip() != "enderpin " + version:
        raise RuntimeError("candidate version mismatch")
    # Read-only config inspection does not acquire the running game's lock.
    output = subprocess.check_output([binary, "-C", root / "workspace", "--cache-dir", root / "cache",
                                      "config", "show", "--resolved", "--target", target, "--json"],
                                     stderr=subprocess.DEVNULL)
    config = json.loads(output)["targets"][target]
    if (any(row["severity"] == "error" for row in config["diagnostics"])
            or any(config["lock"][scope]["status"] != "current" for scope in ("packages", "runtime"))):
        raise RuntimeError("installed workspace needs a normal deployment")


def replace_binary(source, dest, expected):
    if checksum(dest) == expected:
        return False
    with tempfile.NamedTemporaryFile(dir=dest.parent, prefix=".upgrade-", delete=False) as out:
        tmp = Path(out.name)
        try:
            with source.open("rb") as stream:
                shutil.copyfileobj(stream, out)
            os.fchmod(out.fileno(), 0o700)
            out.flush()
            os.fsync(out.fileno())
            if checksum(tmp) != expected:
                raise RuntimeError("candidate digest mismatch")
            os.replace(tmp, dest)
        finally:
            tmp.unlink(missing_ok=True)
    return True


def main(root, name, target, candidate, version, expected, previous=None):
    if os.geteuid() == 0:
        raise RuntimeError("run as an instance account")
    instance = Path(root) / name
    dest = instance / "bin/enderpin"
    if not stat.S_ISREG(dest.lstat().st_mode) or dest.resolve() != dest:
        raise RuntimeError("expected a regular installed executable")
    identity = service_id(name)
    if previous is None:
        if checksum(Path(candidate)) != expected:
            raise RuntimeError("candidate digest mismatch")
        check_candidate(candidate, instance, target, version)
        print(identity)
        return
    if identity != previous:
        raise RuntimeError("service changed during validation")
    changed = replace_binary(Path(candidate), dest, expected)
    if checksum(dest) != expected or service_id(name) != identity:
        raise RuntimeError("binary or service changed during upgrade")
    print("updated" if changed else "unchanged")


if __name__ == "__main__":
    main(*sys.argv[1:])
