import test from 'node:test';
import assert from 'node:assert/strict';
import { auditCapsule } from './capsule-audit.mjs';

test('capsule audit: accessible buttons, hover, bounded hints, symmetric layout and clean terminal states',
  { skip: process.platform !== 'darwin' }, async () => {
    const results = await auditCapsule();
    assert.equal(results.length, 54);
    assert.ok(results.filter((state) => state.name.endsWith('mode-next-session') || state.name.endsWith('stage-under-3s')).every((state) => state.labelCount === 0 && state.mode === '' && state.stage === ''));
    assert.ok(results.filter((state) => state.name.endsWith('stage-after-3s')).every((state) => state.stage === '翻譯中…' && state.text === '翻譯中…' && state.width >= 150));
    assert.ok(results.every((state) => !state.panelVisible && state.centerError === 0));
    assert.ok(results.filter((state) => state.name.includes('cancel-')).every((state) => state.width === 150 && state.labelCount === 0));
  });
