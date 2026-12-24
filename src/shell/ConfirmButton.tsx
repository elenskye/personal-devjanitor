// A button that asks once in place: the first click turns it into CONFIRM (red fill, Peck's「真要删的那一下」) for 3 s,
// the second click does it (for RECYCLE and CLEAN). While the action runs it is disabled.
import { useEffect, useRef, useState, type MouseEvent } from 'react';

export const CONFIRM_MS = 3000;

interface ConfirmButtonProps {
  label: string;
  busyLabel: string;
  /** Peck look while idle: primary (CLEAN) or danger (RECYCLE). */
  tone: 'primary' | 'danger';
  sm?: boolean;
  /** Peck icon while idle. */
  icon?: string;
  title?: string;
  disabled?: boolean;
  /** Busy from outside (a run that started elsewhere). */
  busy?: boolean;
  onConfirm: () => Promise<void>;
}

export function ConfirmButton({ label, busyLabel, tone, sm, icon = 'trash', title, disabled, busy: busyOut, onConfirm }: ConfirmButtonProps) {
  const [step, setStep] = useState<'idle' | 'confirm' | 'busy'>('idle');
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; clearTimeout(timer.current); }; }, []);
  useEffect(() => { if (disabled && step === 'confirm') { clearTimeout(timer.current); setStep('idle'); } }, [disabled, step]);
  const busy = step === 'busy' || !!busyOut;
  const off = busy || !!disabled;
  const click = (e: MouseEvent) => {
    if (off) return;
    if (step === 'idle') {
      setStep('confirm');
      timer.current = setTimeout(() => setStep('idle'), CONFIRM_MS);
    } else if (step === 'confirm' && e.detail < 2) { // not the second half of a double click
      clearTimeout(timer.current);
      setStep('busy');
      onConfirm().catch(() => {}).finally(() => { if (live.current) setStep('idle'); });
    }
  };
  const confirm = step === 'confirm' && !busy;
  return (
    <button type="button" className={`pk-btn${sm ? ' pk-btn--sm' : ''} ${confirm ? 'pk-btn--fill' : `pk-btn--${tone}`}${off ? ' is-off' : ''}`}
      title={title} aria-disabled={off} aria-busy={busy} onClick={click}>
      <i className={`pk-i pk-i--${confirm ? 'check' : icon}`} />{busy ? busyLabel : confirm ? 'CONFIRM' : label}
    </button>
  );
}
