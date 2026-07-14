import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const capabilityUrl = new URL('../src-tauri/capabilities/default.json', import.meta.url);

test('custom titlebar can minimize, maximize, and close the main window', () => {
  const capability = JSON.parse(readFileSync(capabilityUrl, 'utf8')) as {
    permissions?: string[];
  };

  const permissions = new Set(capability.permissions ?? []);
  for (const permission of [
    'core:window:allow-minimize',
    'core:window:allow-toggle-maximize',
    'core:window:allow-close',
  ]) {
    assert.ok(permissions.has(permission), `missing Tauri permission: ${permission}`);
  }
});
