// Picks the backend once at load: mock when the URL asks for it (?mock) or when the page is not inside Tauri.
import { mockApi } from './mock';
import { tauriApi } from './tauri';
import type { Api } from './types';

export function wantsMock(search: string, w: object): boolean {
  return new URLSearchParams(search).has('mock') || !('__TAURI_INTERNALS__' in w);
}

export const api: Api = wantsMock(window.location.search, window) ? mockApi : tauriApi;
export type * from './types';
