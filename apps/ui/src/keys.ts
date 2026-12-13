/** Native inputs where Space types a character or changes the selection. */
const SPACE_INPUT_TYPES = new Set(['text', 'search', 'email', 'password', 'url', 'tel', 'number', 'checkbox', 'radio']);

/** Let native editors and pickers handle Space before the transport. */
export function ownsSpace(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || typeof el.tagName !== 'string') return false;
  if (el.isContentEditable || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') return true;
  return el.tagName === 'INPUT' && SPACE_INPUT_TYPES.has((el as HTMLInputElement).type || 'text');
}
