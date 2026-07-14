import assert from 'node:assert/strict';
import test from 'node:test';
import {
  APP_IDENTIFIER,
  PRODUCT_NAME,
  PRODUCT_NAME_ZH,
  PRODUCT_TAGLINE,
} from './config.ts';

test('public product identity is DiskLens / 盘鉴', () => {
  assert.equal(PRODUCT_NAME, 'DiskLens');
  assert.equal(PRODUCT_NAME_ZH, '盘鉴');
  assert.equal(PRODUCT_TAGLINE, '看清占用，安心清理');
  assert.equal(APP_IDENTIFIER, 'io.github.qinshu1109.disklens');
});
