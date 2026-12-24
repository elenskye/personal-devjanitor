// COPY / COPY PATH: the async clipboard where allowed, else the old textarea + execCommand('copy').
export async function copyText(text: string): Promise<void> {
  try {
    if (navigator.clipboard?.writeText) { await navigator.clipboard.writeText(text); return; }
  } catch { /* not allowed here: fall through */ }
  const t = document.createElement('textarea');
  t.value = text;
  t.setAttribute('readonly', '');
  t.style.position = 'fixed';
  t.style.opacity = '0';
  document.body.appendChild(t);
  t.select();
  const ok = document.execCommand?.('copy') ?? false;
  t.remove();
  if (!ok) throw new Error('copy failed');
}
