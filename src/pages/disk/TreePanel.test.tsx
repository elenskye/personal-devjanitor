import { render, screen } from '@testing-library/react';
import { StrictMode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import { DiskStore } from './store';
import { TreePanel } from './TreePanel';

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000 }); });

describe('TreePanel', () => {
  // `pnpm dev` runs under StrictMode, which runs every effect's cleanup once and then sets it up again
  it('fills under StrictMode', async () => {
    const store = new DiskStore(mockApi);
    store.start();
    await vi.waitFor(() => expect(store.get().summaries['C:']).toBeTruthy());
    render(<StrictMode><TreePanel store={store} driveId="C:" /></StrictMode>);
    expect(await screen.findByRole('treeitem', { name: /Users/ })).toBeTruthy();
  });
});
