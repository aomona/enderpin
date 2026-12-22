"""In-memory host operations for the real Ansible deployment control-flow tests."""
import base64
import hashlib
import json
from pathlib import Path

from ansible.plugins.action import ActionBase
from ansible.template import trust_as_template


class ActionModule(ActionBase):
    def _copied_tree(self, state, src):
        """Modelled content entries under a directory copy source, relative to it."""
        prefix = src.rstrip("/") + "/"
        return {key[len(prefix):]: value for key, value in state["files"].items()
                if key.startswith(prefix)}

    def _model_copy(self, state, src, dest, result):
        src_raw, dest_raw = src, dest
        src, dest = src.rstrip("/"), dest.rstrip("/")
        if src_raw.endswith("/") or dest_raw.endswith("/"):
            items = self._copied_tree(state, src)
            if not items:
                path = Path(src)
                if path.is_dir():
                    items = {str(item.relative_to(path)): hashlib.sha256(item.read_bytes()).hexdigest()
                             for item in sorted(path.rglob("*")) if item.is_file()}
            for relative, content in items.items():
                key = dest + "/" + relative
                result["changed"] = result["changed"] or state["files"].get(key) != content
                state["files"][key] = content
            return
        if src in state["files"]:
            content = state["files"][src]
        else:
            path = Path(src)
            if path.name in ("enderpin.toml", "enderpin.lock") and path.is_file():
                content = path.read_text()
            else:
                content = hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else "copied fixture"
        result["changed"] = state["files"].get(dest) != content
        state["files"][dest] = content

    def _diff_tree(self, state, prefix):
        prefix = prefix.rstrip("/")
        return {key[len(prefix):].lstrip("/"): value for key, value in state["files"].items()
                if key == prefix or key.startswith(prefix + "/")}

    def run(self, tmp=None, task_vars=None):
        params = self._task.args
        module, args = params["module"], params["args"]
        path = Path(task_vars["model_path"])
        state = json.loads(path.read_text())
        task = self._task.get_name()
        instance = self._templar.template(trust_as_template("{{ instance.name | default('') }}"))
        state["events"].append(dict(task=task, module=module, args=args, instance=instance))
        result = dict(changed=False)
        failure = state.get("failure", {})
        if task == failure.get("task") and instance == failure.get("instance", instance):
            result.update(failed=True, msg="injected host failure")
        elif module == "setup":
            result["ansible_facts"] = dict(os_family="Debian", distribution="Debian")
        elif module == "stat":
            result["stat"] = dict(exists=args["path"] in state["files"])
            if args.get("checksum_algorithm") == "sha256":
                content = (Path(args["path"]).read_bytes() if args["path"] == task_vars["enderpin_inspector"]
                           else state["files"][args["path"]].encode())
                result["stat"].update(exists=True, checksum=hashlib.sha256(content).hexdigest())
        elif module == "slurp":
            if args["src"] in state["files"]:
                result["content"] = base64.b64encode(state["files"][args["src"]].encode()).decode()
        elif module == "service_facts":
            result["ansible_facts"] = dict(services={
                name + ".service": dict(state="running" if service["active"] else "stopped",
                                        status="enabled" if service["enabled"] else "disabled")
                for name, service in state["services"].items()})
        elif module == "tempfile":
            result.update(path=args["path"] + "/stage-test", changed=True)
        elif module in ["copy", "template"]:
            if module == "template":
                template = Path(task_vars["template_root"]) / args["src"]
                content = self._templar.template(trust_as_template(template.read_text()))
                result["changed"] = state["files"].get(args["dest"]) != content
                state["files"][args["dest"]] = content
            elif "content" in args:
                content = args["content"]
                result["changed"] = state["files"].get(args["dest"]) != content
                state["files"][args["dest"]] = content
            else:
                self._model_copy(state, args.get("src", ""), args["dest"], result)
        elif module == "file" and args.get("state") == "absent":
            target = args["path"].rstrip("/")
            for key in list(state["files"]):
                if key == target or key.startswith(target + "/"):
                    del state["files"][key]
        elif module == "systemd_service":
            name = args["name"]
            service = state["services"].setdefault(name, dict(active=False, enabled=False))
            if name != state.get("refuse_stop"):
                service["active"] = args.get("state") != "stopped"
            if "enabled" in args:
                service["enabled"] = args["enabled"]
            if name == "enderpin-firewall":
                state["firewall"] = state["files"]["/etc/enderpin/firewall.nft"]
                state["applied"].append(state["firewall"])
            result["changed"] = True
        elif module == "command":
            argv = args["argv"]
            result.update(rc=0, stdout="", stdout_lines=[])
            if task == "Read installed inputs in one round trip":
                request = json.loads(args["stdin"])
                snapshot = {}
                for item in request["instances"]:
                    name, target = item["name"], item["target"]
                    base = request["root"] + "/" + name
                    root = base + "/workspace/"
                    def digest(path):
                        return hashlib.sha256(state["files"][path].encode()).hexdigest()
                    try:
                        snapshot[name] = {
                            "binary": digest(base + "/bin/enderpin"),
                            "unit": digest("/etc/systemd/system/enderpin-" + name + ".service"),
                            "files": {k[len(root):]: v for k, v in state["files"].items()
                                      if k.startswith((root + target + "/files/", root + "shared/"))},
                            **{key: base64.b64encode(state["files"][root + key].encode()).decode()
                               for key in ("enderpin.toml", "enderpin.lock")}}
                    except KeyError:
                        pass
                result["stdout"] = json.dumps(snapshot)
            elif argv[:2] == ["systemctl", "show"]:
                service = state["services"].get(argv[2].removesuffix(".service"))
                load_state = "loaded" if service else "not-found"
                service = service or dict(active=False, enabled=False)
                lines = ["LoadState=" + load_state,
                         "ActiveState=" + ("active" if service["active"] else "inactive"),
                         "SubState=" + ("running" if service["active"] else "dead"),
                         "MainPID=" + ("123" if service["active"] else "0"),
                         "UnitFileState=" + ("enabled" if service["enabled"] else "disabled")]
                result.update(stdout="\n".join(lines), stdout_lines=lines)
            elif "show" in argv and "--json" in argv:
                result["stdout"] = json.dumps(dict(plan=dict(folders=[]), fingerprint="test"))
            elif task == "Locate bubblewrap executable":
                result["stdout"] = "/usr/bin/bwrap"
            elif task == "Check required bubblewrap isolation option":
                result["stdout"] = "  --disable-userns  Disable nested user namespaces"
            elif argv[0] == "diff":
                # rc 0 identical, 1 different, 2 unreadable/missing on one side.
                source_tree = self._diff_tree(state, argv[-2])
                dest_tree = self._diff_tree(state, argv[-1])
                if not source_tree and not dest_tree:
                    result["rc"] = 0
                elif not source_tree or not dest_tree:
                    result["rc"] = 2
                else:
                    result["rc"] = 0 if source_tree == dest_tree else 1
        path.write_text(json.dumps(state))
        return result
