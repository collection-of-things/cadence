import { describe, expect, it } from 'vitest';
import { typesText } from '../keys';

const el = (tagName: string, extra: Record<string, unknown> = {}) => ({ tagName, isContentEditable: false, ...extra }) as unknown as EventTarget;

describe('Space belongs to play/pause', () => {
  it('everywhere but a text field', () => {
    expect(typesText(el('P'))).toBe(false); // a clicked lyric line
    expect(typesText(el('BUTTON'))).toBe(false);
    expect(typesText(el('DIV'))).toBe(false); // the lyrics scroller, a queue row
    expect(typesText(el('INPUT', { type: 'range' }))).toBe(false); // seek and volume
    expect(typesText(el('INPUT', { type: 'checkbox' }))).toBe(false);
    expect(typesText(null)).toBe(false);
  });

  it('is a typed character in text fields', () => {
    expect(typesText(el('INPUT', { type: 'search' }))).toBe(true);
    expect(typesText(el('INPUT', { type: 'text' }))).toBe(true);
    expect(typesText(el('INPUT', { type: '' }))).toBe(true);
    expect(typesText(el('TEXTAREA'))).toBe(true);
    expect(typesText(el('DIV', { isContentEditable: true }))).toBe(true);
  });
});
