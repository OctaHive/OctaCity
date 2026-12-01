"""Opt-in qualification of the delivered network policy using the shipped Codex."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


_PROBE = """
const assert = require('node:assert/strict');
const net = require('node:net');
const { spawn } = require('node:child_process');

async function inside(port) {
  const { execFileSync, spawnSync } = require('node:child_process');
  const child = spawnSync('python3', ['-c',
    'import sys; print("out"); print("err", file=sys.stderr); sys.exit(7)'], { encoding: 'utf8' });
  assert.equal(child.error, undefined);
  assert.equal(child.status, 7);
  assert.equal(child.stdout.trim(), 'out');
  assert.equal(child.stderr.trim(), 'err');
  assert.equal(process.env.CODEX_NETWORK_PROXY_ACTIVE, '1');
  const status = execFileSync('python3', ['-c', `
import urllib.error, urllib.request
try:
    urllib.request.urlopen('http://example.com', timeout=5)
except urllib.error.HTTPError as error:
    print(error.code)
`], { encoding: 'utf8' });
  assert.equal(status.trim(), '403');
  const peer = net.connect(port, '127.0.0.2');
  peer.on('connect', () => { throw new Error('Reached the enclosing container peer'); });
  peer.setTimeout(2000, () => { throw new Error('No rejection from the sandbox'); });
  peer.on('error', error => {
    assert.ok(['ECONNREFUSED', 'EPERM', 'EACCES', 'ENETUNREACH'].includes(error.code), error.code);
  });
  const http = require('node:http');
  const server = http.createServer((request, response) => response.end('local check'));
  server.listen(0, '127.0.0.1', async () => {
    const result = await fetch(`http://127.0.0.1:${server.address().port}`);
    assert.equal(await result.text(), 'local check');
    server.close();
  });
}

const peer = net.createServer(socket => socket.end('reachable'));
peer.listen(0, '127.0.0.2', () => {
  const { address, port } = peer.address();
  const control = net.connect(port, address);
  let received = '';
  control.on('data', chunk => received += chunk);
  control.on('end', () => {
    assert.equal(received, 'reachable');
    const script = `const assert = require('node:assert/strict');
      const net = require('node:net');
      (${inside})(${port}).catch(error => { console.error(error); process.exit(1); });`;
    const child = spawn('/usr/local/bin/codex', [
      '--ask-for-approval=never', 'sandbox', '--config=sandbox_mode="workspace-write"',
      '--', 'node', '-e', script,
    ], { stdio: 'inherit' });
    child.on('exit', code => { peer.close(); process.exitCode = code ?? 1; });
  });
});
"""


class FactoryCodexNetworkTests(unittest.TestCase):
    def test_delivery_agent_can_read_managed_requirements_as_non_root(self):
        image = os.getenv("OCTACITY_TEST_CODEX_IMAGE")
        if not image:
            self.skipTest("requires the local Delivery image")
        result = subprocess.run([
            "docker", "run", "--rm", "--pull=never", "--network", "none", "--read-only",
            "--user", "65534:65534", "--entrypoint", "/bin/sh", image, "-ec",
            "test \"$(id -u)\" -ne 0; cat /etc/codex/requirements.toml; "
            "test ! -w /etc/codex; test ! -w /etc/codex/requirements.toml",
        ], capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("managed_allowed_domains_only = true", result.stdout)

    def test_managed_guest_ignores_a_system_domain_allow_and_preserves_local_checks(self):
        image = os.getenv("OCTACITY_TEST_CODEX_IMAGE")
        executable = os.getenv("OCTACITY_TEST_CODEX_EXECUTABLE")
        if not image or not executable:
            self.skipTest("requires local Delivery image and shipped Linux Codex executable")
        with tempfile.TemporaryDirectory() as temporary:
            system = Path(temporary).resolve() / "config.toml"
            system.write_text('[features.network_proxy.domains]\n"example.com" = "allow"\n')
            # Only the enclosing test container relaxes seccomp so Codex can
            # apply its own namespace. It never has external network access.
            result = subprocess.run([
                "docker", "run", "--rm", "--network", "none", "--read-only",
                "--security-opt", "seccomp=unconfined", "--tmpfs", "/tmp:rw,nosuid,nodev,size=64m",
                "--env", "HOME=/tmp", "--workdir", "/tmp",
                "--mount", f"type=bind,source={Path(executable).resolve()},target=/usr/local/bin/codex,readonly",
                "--mount", f"type=bind,source={system},target=/etc/codex/config.toml,readonly",
                "--entrypoint", "node", image, "-e", _PROBE,
            ], capture_output=True, text=True, timeout=45)
        self.assertEqual(result.returncode, 0, result.stderr)
