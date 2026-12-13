import { describe, expect, it } from 'vitest';
import { ownsSpace } from '../keys';

const el = (tagName: string, extra: Record<string, unknown> = {}) => ({ tagName, isContentEditable: false, ...extra }) as unknown as EventTarget;

describe('Space belongs to play/pause', () => {
  it('outside editors and pickers', () => {
    expect(ownsSpace(el('P'))).toBe(false); // a clicked lyric line
    expect(ownsSpace(el('BUTTON'))).toBe(false);
    expect(ownsSpace(el('DIV'))).toBe(false); // the lyrics scroller, a queue row
    expect(ownsSpace(el('INPUT', { type: 'range' }))).toBe(false); // seek and volume
    expect(ownsSpace(null)).toBe(false);
  });

  it('lets native switches and radio buttons toggle from the keyboard', () => {
    expect(ownsSpace(el('INPUT', { type: 'checkbox' }))).toBe(true);
    expect(ownsSpace(el('INPUT', { type: 'radio' }))).toBe(true);
  });

  it('is a typed character in text fields', () => {
    expect(ownsSpace(el('INPUT', { type: 'search' }))).toBe(true);
    expect(ownsSpace(el('INPUT', { type: 'text' }))).toBe(true);
    expect(ownsSpace(el('INPUT', { type: '' }))).toBe(true);
    expect(ownsSpace(el('SELECT'))).toBe(true);
    expect(ownsSpace(el('TEXTAREA'))).toBe(true);
    expect(ownsSpace(el('DIV', { isContentEditable: true }))).toBe(true);
  });
});
