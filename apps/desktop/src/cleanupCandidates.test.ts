import assert from 'node:assert/strict';
import test from 'node:test';
import { candidatesFromAdvice } from './cleanupCandidates.ts';

test('AI advice can only become explicitly selected descendant candidates', () => {
  const candidates = candidatesFromAdvice(
    'C:\\fixture\\unknown',
    ['.', '..\\escape', 'cache\\a.tmp', 'cache\\b.tmp'],
    new Set(['.', '..\\escape', 'cache\\b.tmp']),
  );

  assert.deepEqual(candidates, [{
    path: 'C:\\fixture\\unknown\\cache\\b.tmp',
    basis: 'user_selected',
    selection_root: 'C:\\fixture\\unknown',
  }]);
});
