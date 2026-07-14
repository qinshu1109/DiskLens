import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';

const assetUrl = (name: string) => new URL(`./assets/${name}`, import.meta.url);

test('disk summary uses a dedicated flat volume asset', () => {
  const asset = assetUrl('volume-drive.svg');
  assert.ok(existsSync(asset), 'volume-drive.svg is missing');
  assert.match(readFileSync(asset, 'utf8'), /viewBox="0 0 40 40"/);
  assert.match(readFileSync(new URL('./App.tsx', import.meta.url), 'utf8'), /volume-drive\.svg/);
});

test('cleanup selection uses a dedicated scope asset', () => {
  const asset = assetUrl('selection-scope.svg');
  assert.ok(existsSync(asset), 'selection-scope.svg is missing');
  assert.match(readFileSync(asset, 'utf8'), /viewBox="0 0 40 40"/);
  assert.match(readFileSync(new URL('./components/CleanupBar.tsx', import.meta.url), 'utf8'), /selection-scope\.svg/);
});
