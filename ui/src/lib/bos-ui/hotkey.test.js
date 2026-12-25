import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { eventMatchesShortcut, shortcutParts } from './hotkey.js';

function keyEvent(key, { ctrl = false, meta = false, shift = false, alt = false } = {}) {
  return { key, ctrlKey: ctrl, metaKey: meta, shiftKey: shift, altKey: alt };
}

describe('hotkey', () => {
  it('matches Ctrl/Cmd shortcuts across platforms', () => {
    assert.equal(eventMatchesShortcut(keyEvent('k', { ctrl: true }), 'Ctrl+K'), true);
    assert.equal(eventMatchesShortcut(keyEvent('K', { meta: true }), 'Ctrl+K'), true);
    assert.equal(eventMatchesShortcut(keyEvent('k', { ctrl: true, shift: true }), 'Ctrl+K'), false);
    assert.equal(eventMatchesShortcut(keyEvent('F5'), 'F5'), true);
    assert.equal(eventMatchesShortcut(null, 'Ctrl+K'), false);
    assert.equal(eventMatchesShortcut(keyEvent('k'), ''), false);
  });

  it('splits and trims shortcutParts', () => {
    assert.deepEqual(shortcutParts(' Ctrl + Shift + S '), ['Ctrl', 'Shift', 'S']);
    assert.deepEqual(shortcutParts(''), []);
  });
});
