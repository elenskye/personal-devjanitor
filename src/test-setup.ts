// RTL only auto-cleans when vitest globals are on; we keep them off and clean here.
import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

afterEach(cleanup);

// jsdom has no ResizeObserver (the treemap sizes its canvas with one) and no 2D canvas (getContext → null; the map
// then draws nothing, which component tests don't look at). Silence jsdom's "not implemented" noise for the latter.
if (!('ResizeObserver' in globalThis)) {
  globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
}
HTMLCanvasElement.prototype.getContext = (() => null) as unknown as HTMLCanvasElement['getContext'];
