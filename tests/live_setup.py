"""Opt-in real TUI setup smoke test (macOS/Linux, Python 3.11+).

python3 tests/live_setup.py --binary target/release/enderpin
Uses disposable directories and the normal download cache. Never launches Minecraft.
"""
import argparse
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import subprocess
import tempfile
import termios
import time
import tomllib


ANSI = re.compile(r'\x1b\[[0-?]*[ -/]*[@-~]')


class Terminal:
    def __init__(self, binary, root, args):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(root)
            os.environ['TERM'] = 'xterm-256color'
            fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack('HHHH', 40, 120, 0, 0))
            os.execv(str(binary), [str(binary), *args])
        self.buffer = ''
        self.transcript = ''
        self.reaped = False

    def expect(self, text, timeout=180):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if text in self.buffer:
                self.buffer = self.buffer.split(text, 1)[1]
                return
            if select.select([self.fd], [], [], .2)[0]:
                try:
                    data = os.read(self.fd, 65536)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    data = b''
                assert data, 'terminal exited before ' + text + '\n' + self.transcript[-6000:]
                decoded = ANSI.sub('', data.decode(errors='replace'))
                self.buffer += decoded
                self.transcript += decoded
        raise AssertionError('timeout waiting for ' + text + '\n' + self.transcript[-6000:])

    def send(self, text):
        os.write(self.fd, text.encode())

    def finish(self, success=True):
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.reaped = True
                assert (os.waitstatus_to_exitcode(status) == 0) == success, self.transcript[-6000:]
                return
            time.sleep(.1)
        raise AssertionError('setup did not exit')

    def close(self):
        if not self.reaped:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        os.close(self.fd)


def check_mod_browser(binary):
    with tempfile.TemporaryDirectory(prefix='enderpin-browser-') as directory:
        root = Path(directory)
        fixture = Path(__file__).parent / "fixtures/empty-workspace.toml"
        (root / "enderpin.toml").write_bytes(fixture.read_bytes())
        terminal = Terminal(binary, root, ['--cache-dir', str(root / "cache"), 'search', 'lithium'])
        try:
            for prompt, keys in [
                ('D Details', 's'), ('Sort by', '\x1b[B\r'),
                ('downloads · all categories', 'c'), ('Category', 'optimization\r'),
                ('downloads · optimization', 'v'), ('choose a build', '\x1b[B\r'),
                ('1 selected', 'd'), ('Esc Back', '\r'),
                ('D Details', '/'), ('empty: back', 'sodium\r'),
                ('[ ] Sodium', ' '), ('2 selected', '\t'),
                ('Selected projects', '\r'), ('[y/N]', 'y\r')
            ]:
                terminal.expect(prompt)
                terminal.send(keys)
            terminal.expect('added/replaced')
            terminal.finish()
            assert 'Changelog' in terminal.transcript
        finally:
            terminal.close()
        packages = tomllib.loads((root / 'enderpin.toml').read_text())['targets']['client']['packages']
        assert packages['lithium']['version']
        assert 'version' not in packages['sodium']
        for name in ('sodium', 'lithium'):
            assert list((root / 'client/run/mods').glob(name + '*.jar'))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=Path('target/release/enderpin'))
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    check_mod_browser(binary)
    with tempfile.TemporaryDirectory(prefix='enderpin-setup-tui-') as directory:
        root = Path(directory)
        terminal = Terminal(binary, root, ['init'])
        try:
            terminal.expect('Minecraft version')
            terminal.send('1.21.1 (release)\r')
            terminal.expect('Mod loader')
            terminal.send('fabric\r')
            terminal.expect('Search Modrinth mods')
            terminal.send('lithium\r')
            terminal.expect('Space Toggle')
            terminal.send(' ')
            terminal.expect('[x] Lithium')
            terminal.send('\t')
            terminal.expect('Selected projects')
            terminal.send(' ')
            terminal.expect('No selections')
            terminal.send('\t')
            terminal.expect('[ ] Lithium')
            terminal.send(' ')
            terminal.expect('[x] Lithium')
            terminal.send('\r')
            terminal.expect('Create workspace and download files?')
            terminal.send('y\r')
            terminal.expect('Setup complete.', timeout=600)
            terminal.finish()
        finally:
            terminal.close()
        manifest = tomllib.loads((root / 'enderpin.toml').read_text())
        lock = tomllib.loads((root / 'enderpin.lock').read_text())
        assert manifest['minecraft'] == '1.21.1', manifest['minecraft']
        assert manifest['targets']['client']['loader'] == 'fabric'
        assert 'lithium' in manifest['targets']['client']['packages']
        assert set(lock['runtimes']) == {'client'}
        assert any(package['name'] == 'lithium' for package in lock['targets']['client']['packages'])
        assert list((root / 'client/run/mods').glob('*.jar'))
        assert not (root / 'client/run/logs/latest.log').exists(), 'setup launched Minecraft'
        assert not (root / '.enderpin/client/permissions.toml').exists(), 'setup auto-approved permissions'
        assert not (root / 'server/run/eula.txt').exists()
    with tempfile.TemporaryDirectory(prefix='enderpin-setup-both-') as directory:
        root = Path(directory)
        result = subprocess.run([str(binary), 'init', '--target', 'all', '--no-interactive',
            '--minecraft', '1.21.1', '--loader', 'fabric', '--loader-version', '0.16.10', '--mods', 'lithium,sodium', '--yes'],
            cwd=root, capture_output=True, text=True, timeout=600)
        assert result.returncode == 0, result.stderr
        lock = tomllib.loads((root / 'enderpin.lock').read_text())
        assert set(lock['runtimes']) == {'client', 'server'}
        assert all(runtime['loader_version'] == '0.16.10' for runtime in lock['runtimes'].values())
        assert not (root / '.enderpin/client/permissions.toml').exists(), '--yes approved permissions'
        assert not (root / '.enderpin/server/permissions.toml').exists(), '--yes approved permissions'
        client_mods = {p['name'] for p in lock['targets']['client']['packages']}
        server_mods = {p['name'] for p in lock['targets']['server']['packages']}
        assert {'lithium', 'sodium'} <= client_mods
        assert 'lithium' in server_mods and 'sodium' not in server_mods
        assert not (root / 'client/run/logs/latest.log').exists()
        assert not (root / 'server/run/eula.txt').exists()
    with tempfile.TemporaryDirectory(prefix='enderpin-setup-server-') as directory:
        root = Path(directory) / 'server with spaces'
        result = subprocess.run([str(binary), 'init', str(root), '--target', 'server',
            '--minecraft', '1.21.1', '--loader', 'vanilla'],
            capture_output=True, text=True, timeout=600)
        assert result.returncode == 0, result.stderr
        lock = tomllib.loads((root / 'enderpin.lock').read_text())
        assert set(lock['runtimes']) == {'server'}
        assert not (root / 'client/run').exists(), 'server setup prepared a client'
        assert not (root / 'server/run/eula.txt').exists(), 'setup accepted EULA'
        assert not (root / '.enderpin/server/permissions.toml').exists(), 'setup auto-approved permissions'
        snapshot = (root / 'enderpin.lock').read_bytes()
        for flags in [[], ['--locked', '--offline']]:
            result = subprocess.run([str(binary), '-C', str(root), 'sync', '--target', 'server', *flags],
                capture_output=True, text=True, timeout=600)
            assert result.returncode == 0, result.stderr
            assert (root / 'enderpin.lock').read_bytes() == snapshot, 'sync changed pinned versions'
        result = subprocess.run([str(binary), '-C', str(root), 'run', '--target', 'server',
            '--no-interactive', '--offline', '--accept-eula'], capture_output=True, text=True, timeout=30)
        assert result.returncode != 0 and 'approval' in result.stderr.lower(), result.stderr
        assert not (root / 'server/run/eula.txt').exists(), 'unapproved run started Minecraft'
        assert not (root / '.enderpin/server/permissions.toml').exists(), 'run auto-approved permissions'
    with tempfile.TemporaryDirectory(prefix='enderpin-setup-velocity-cancel-') as directory:
        root = Path(directory)
        terminal = Terminal(binary, root, ['init', '--target', 'server', '--minecraft', '1.21.1'])
        try:
            terminal.expect('Mod loader')
            terminal.send('velocity\r')
            terminal.expect('Velocity version')
            terminal.send('../bad\r')
            terminal.expect('invalid identifier')
            terminal.send('\x03')
            terminal.finish(success=False)
        finally:
            terminal.close()
        assert not list(root.iterdir()), 'invalid Velocity selection wrote files'
    with tempfile.TemporaryDirectory(prefix='enderpin-setup-cancel-') as directory:
        root = Path(directory)
        terminal = Terminal(binary, root, ['init', '--minecraft', '1.21.1'])
        try:
            terminal.expect('Mod loader')
            terminal.send('\x1b')
            terminal.expect('setup cancelled')
            terminal.finish(success=False)
        finally:
            terminal.close()
        assert not list(root.iterdir()), 'cancelled setup wrote files'
    print(json.dumps({'version_search': True, 'loader_search': True, 'mod_search_and_selection': True,
                      'download_and_lock': True, 'both_targets_and_mod_sides': True,
                      'velocity_version_validation': True, 'positional_server_setup': True, 'sync_preserves_pins': True,
                      'noninteractive_run_requires_approval': True, 'cancel_without_writes': True, 'game_launched': False}, indent=2))


if __name__ == '__main__':
    main()
