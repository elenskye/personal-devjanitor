// The line above the strip that says how something went; a new id shows it anew.
export function Toast({ toast }: { toast: { id: number | string; text: string; tone: 'ok' | 'bad' } | null }) {
  return toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>;
}
