/**
 * The text in the top bar's search field. The field writes it; the search
 * panel and the full results page read it, so typing updates whichever is
 * showing without a submit step.
 */

import { useSyncExternalStore } from 'react';

let query = '';
let focusRequests = 0;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

export function setSearchQuery(next: string) {
  if (next === query) return;
  query = next;
  emit();
}

/** Asks the top bar's field to take focus (the search page does on arrival). */
export function focusSearchField() {
  focusRequests++;
  emit();
}

export function useSearchQuery(): string {
  return useSyncExternalStore(subscribe, () => query, () => query);
}

export function useFocusRequests(): number {
  return useSyncExternalStore(subscribe, () => focusRequests, () => focusRequests);
}
