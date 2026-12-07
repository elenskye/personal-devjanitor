// RTL only auto-cleans when vitest globals are on; we keep them off and clean here.
import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

afterEach(cleanup);
