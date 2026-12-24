// What a rejected command (CmdError from Rust or the mock, or any thrown value) says.
import type { CmdError } from '../api/types';

export const errOf = (e: unknown): CmdError => (e && typeof e === 'object' && 'code' in e ? (e as CmdError) : { code: 'io', message: String((e as Error)?.message ?? e) });
export const errText = (e: unknown) => (e && typeof e === 'object' && 'message' in e ? String((e as CmdError).message) : String(e));
/** The mock backends reject with these, as the commands do. */
export const fail = (code: string, message: string): CmdError => ({ code, message });
