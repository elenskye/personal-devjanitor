// Current page lives in the URL hash (#/disk …) so a reload or a screenshot lands on it. No router library: six flat pages.
import { useCallback, useEffect, useState } from 'react';

export const PAGES = ['disk', 'clean', 'apps', 'env', 'agent', 'set'] as const;
export type Page = (typeof PAGES)[number];
export const DEFAULT_PAGE: Page = 'disk';

export function pageFromHash(hash: string): Page {
  const id = hash.replace(/^#\/?/, '').split(/[/?]/)[0].toLowerCase();
  return (PAGES as readonly string[]).includes(id) ? (id as Page) : DEFAULT_PAGE;
}

export const hashOf = (p: Page) => `#/${p}`;

/** Ctrl+1…6 → page, else null. Ignores Alt / Meta / Shift combos so system and IME shortcuts pass. */
export function pageForKey(e: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey'>): Page | null {
  if (!e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return null;
  const n = Number(e.key);
  return Number.isInteger(n) && n >= 1 && n <= PAGES.length ? PAGES[n - 1] : null;
}

export function useHashPage(): [Page, (p: Page) => void] {
  const [page, setPage] = useState<Page>(() => pageFromHash(window.location.hash));
  useEffect(() => {
    const on = () => setPage(pageFromHash(window.location.hash));
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);
  const go = useCallback((p: Page) => {
    if (window.location.hash !== hashOf(p)) window.location.hash = hashOf(p);
    setPage(p);
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const p = pageForKey(e);
      if (p) { e.preventDefault(); go(p); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [go]);
  return [page, go];
}
