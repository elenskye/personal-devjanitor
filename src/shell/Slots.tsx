// Two places in the shell a page may fill: the right end of the top bar and the left of the strip.
// The shell renders empty targets; a page renders <Slot name=…> anywhere in its tree and the content is portalled there.
import { createContext, useContext, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

export type SlotName = 'topRight' | 'stripLeft';
export type SlotTargets = Partial<Record<SlotName, HTMLElement | null>>;

export const SlotContext = createContext<SlotTargets>({});

export function Slot({ name, children }: { name: SlotName; children: ReactNode }) {
  const el = useContext(SlotContext)[name];
  return el ? createPortal(children, el) : null;
}
