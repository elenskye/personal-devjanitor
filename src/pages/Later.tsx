// Stage of a page that a later phase builds (CLEAN 5, ENV 6, AGENT 7). Says so instead of an empty stage.
import './later.css';

export function Later({ label, phase }: { label: string; phase: number }) {
  return (
    <div className="dj-later">
      <section className="pk-mod pk-mod--sunk" aria-label={label}>
        <p className="pk-mod-head"><span className="pk-mod-label">{label}</span></p>
        <p className="dj-later-t t-small"><i className="pk-i pk-i--clock pk-i--12" />这一页在 Phase {phase} 做</p>
      </section>
    </div>
  );
}
