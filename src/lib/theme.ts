// Theme: settings.theme is the preference; the root's data-theme is what is drawn.
// index.html applies the cached preference before first paint; keep THEME_CACHE_KEY and its logic in step with it.
import { useEffect, useState } from 'react';
import type { ThemePref } from '../api/types';

export type Theme = 'dark' | 'light';
export const THEME_CACHE_KEY = 'dj.theme';
const QUERY = '(prefers-color-scheme: light)';

export function resolveTheme(pref: ThemePref, systemLight: boolean): Theme {
  if (pref === 'dark' || pref === 'light') return pref;
  return systemLight ? 'light' : 'dark';
}

const systemLight = () => typeof window.matchMedia === 'function' && window.matchMedia(QUERY).matches;

/** The preference index.html saw (so the first React render draws what the first paint drew). */
export function cachedPref(): ThemePref {
  try {
    const v = localStorage.getItem(THEME_CACHE_KEY);
    if (v === 'dark' || v === 'light' || v === 'system') return v;
  } catch { /* no storage */ }
  return 'system';
}

export function cachePref(pref: ThemePref) {
  try { localStorage.setItem(THEME_CACHE_KEY, pref); } catch { /* no storage */ }
}

/** Resolved theme for `pref`; with 'system' it follows the OS live. Also mirrors it on <html> (page background behind the root). */
export function useTheme(pref: ThemePref): Theme {
  const [light, setLight] = useState(systemLight);
  useEffect(() => {
    if (pref !== 'system' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia(QUERY);
    const on = () => setLight(mq.matches);
    on();
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  }, [pref]);
  const theme = resolveTheme(pref, light);
  useEffect(() => { document.documentElement.setAttribute('data-theme', theme); }, [theme]);
  return theme;
}
