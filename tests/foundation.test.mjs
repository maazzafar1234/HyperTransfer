import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, access } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const load = path => readFile(join(root, path), 'utf8');

test('the approved UI has all three local assets', async () => {
  const html = await load('frontend/index.html');
  for (const name of ['style.css','app.js']) {
    assert.ok(html.includes(name));
    await access(join(root, 'frontend', name));
  }
  assert.match(html, /Transfer overview/);
  assert.match(html, /Offline streaming/);
assert.match(html, /Online demo/i);
});

test('Tauri config points to the original frontend, and icon assets exist', async () => {
  const config = JSON.parse(await load('src-tauri/tauri.conf.json'));
  assert.equal(config.build.frontendDist, '../frontend');
  assert.equal(config.app.windows[0].label, 'main');
  assert.match(config.app.security.csp, /object-src 'none'/);
  for (const icon of config.bundle.icon) await access(join(root, 'src-tauri', icon));
});

test('the main capability does not grant filesystem or shell plugin permissions', async () => {
  const cap = JSON.parse(await load('src-tauri/capabilities/default.json'));
  assert.deepEqual(cap.windows, ['main']);
  assert.deepEqual(cap.permissions, ['core:default']);
});
