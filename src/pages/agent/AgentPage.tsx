// AGENT (R1-Agent, -NoKey): the conversation is the stage; the strip's prompt stays the one input. Right: MAP (what the cards
// touch, outlined amber) and CARDS (this conversation's cards). Without a Key: one card, SET KEY. Steps stream in; a running
// turn shows STOP; failed turns show why and RETRY.
import { useContext, useEffect, useRef } from 'react';
import type { AgentCard } from '../../api/types';
import { Slot } from '../../shell/Slots';
import { ScanMeta } from '../disk/ScanMeta';
import { useDisk, type DiskStore } from '../disk/store';
import { AgentMap } from './AgentMap';
import { cardRow } from './Cards';
import { useClear } from './Clear';
import { Conversation, Question } from './Conversation';
import { selectPending, useAgent, type AgentStore } from './store';
import './agent.css';
import { PROVIDERS, providerOf } from '../../lib/models';
import { ModelContext, Who } from './Who';

const EXAMPLES = ['C 盘还能腾出多少', 'docker 的空间能清吗'];

export function NoKey({ go }: { go: () => void }) {
  const who = PROVIDERS[providerOf(useContext(ModelContext))].name;
  return (
    <div className="dj-ak">
      <section className="pk-mod pk-mod--wait dj-cd dj-ak-card" aria-label="还没配 Key">
        <span className="pk-card-edge" aria-hidden="true"><i /><i /><i /><i /></span>
        <p className="dj-cd-head"><span className="dj-cd-ico dj-cd-ico--wait"><i className="pk-i pk-i--lock" /></span><span className="dj-cd-title">还没配 {who} 的 Key</span></p>
        <p className="dj-cd-hint"><i className="pk-i pk-i--shield" />只发名字、路径、大小、时间</p>
        <div className="dj-cd-foot">
          <span className="dj-cd-hint"><i className="pk-i pk-i--lock" />存进凭据管理器</span><span className="dj-sp" />
          <button type="button" className="pk-btn pk-btn--primary" onClick={go}><i className="pk-i pk-i--gear" />SET KEY</button>
        </div>
      </section>
    </div>
  );
}

function CardsModule({ cards }: { cards: readonly AgentCard[] }) {
  const rows = cards.map((c) => ({ id: c.id, ...cardRow(c) }));
  const jump = (id: string) => document.getElementById(`dj-card-${id}`)?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' });
  return (
    <section className="pk-mod dj-ag-cards" aria-label="这个对话的卡片">
      <p className="pk-mod-head"><span className="pk-mod-label">CARDS</span><span className="pk-mod-note" /><span className="pk-mod-count">{rows.length}</span></p>
      <div className="pk-tree">
        {rows.map((r) => (
          <button key={r.id} type="button" className="pk-row" onClick={() => jump(r.id)}>
            <i className={`pk-i pk-i--${r.icon} pk-i--12`} /><span className="dj-name">{r.name}</span><span className="dj-code">{r.n}</span><em className={`pk-tag ${r.tag.cls}`}>{r.tag.text}</em>
          </button>))}
        {!rows.length && <p className="dj-ag-nocards t-small">它提议了什么，会列在这里</p>}
      </div>
    </section>
  );
}

export function AgentPage({ agent, disk, theme, go }: { agent: AgentStore; disk: DiskStore; theme: string; go: (p: 'clean' | 'set') => void }) {
  const loaded = useAgent(agent, (s) => s.loaded);
  const keySet = useAgent(agent, (s) => s.keySet);
  const turns = useAgent(agent, (s) => s.turns);
  const cards = useAgent(agent, (s) => s.cards);
  const notice = useAgent(agent, (s) => s.notice);
  const pending = useAgent(agent, selectPending);
  const toast = useDisk(disk, (s) => s.toast);
  const current = useDisk(disk, (s) => s.current);
  const clear = useClear(agent);
  const end = useRef<HTMLDivElement>(null);
  const tail = turns.length ? `${turns.length}:${turns[turns.length - 1].answer.length}:${turns[turns.length - 1].steps.length}:${cards.length}` : '';
  useEffect(() => { end.current?.scrollIntoView?.({ block: 'end' }); }, [tail]);

  if (!loaded) return null;
  if (!keySet) {
    return (
      <>
        <NoKey go={() => go('set')} />
        <Slot name="stripLeft"><span className="dj-ag-meta"><Who /></span></Slot>
      </>
    );
  }
  const act = (id: string, a: Parameters<AgentStore['card']>[1]) => void agent.card(id, a);
  return (
    <div className="dj-ag">
      <div className="dj-ag-scroll">
        <div className="dj-ag-conv">
          {turns.length === 0 && (
            <section className="pk-mod pk-mod--sunk dj-ag-empty" aria-label="Agent">
              <p className="pk-mod-head"><span className="pk-mod-label">AGENT</span><Who /></p>
              <p className="t-small dj-ag-hint"><i className="pk-i pk-i--chat pk-i--12" />在底下问；先选中一个文件夹，问「这是什么」。</p>
              <div className="dj-ag-ex">{EXAMPLES.map((q) => <button key={q} type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => void agent.ask(q, { context: null })}><i className="pk-i pk-i--send pk-i--12" />{q}</button>)}</div>
            </section>)}
          <Conversation turns={turns} cards={cards} act={act} bin={() => agent.openBin()} source={(id, n) => agent.openSource(id, n)} stop={() => agent.stop()} retry={(id) => void agent.retry(id)} go={go}
            asked={(t) => <Question t={t} />} />
          <div ref={end} />
        </div>
      </div>
      <div className="dj-ag-side">
        <AgentMap disk={disk} cards={cards} theme={theme} />
        <CardsModule cards={cards} />
      </div>
      <Slot name="stripLeft">
        <span className="dj-ag-meta">
          <Who />
          <span className="dj-ag-priv"><i className="pk-i pk-i--shield" />只发名字、路径、大小、时间</span>
          {clear.row ?? <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" title="清空对话" disabled={!turns.length} onClick={clear.ask}><i className="pk-i pk-i--trash" />CLEAR</button>}
          {pending > 0 && <span className="dj-code dj-ag-pend">{pending} 张等你</span>}
        </span>
      </Slot>
      <ScanMeta store={disk} drives={current ? [current] : []} />
      {(notice || toast) && <div className="dj-toast" role="status" key={notice ?? toast?.id}><p className="pk-toast"><i className={`pk-i pk-i--${notice || toast?.tone === 'bad' ? 'bang' : 'check'}`} />{notice ?? toast?.text}</p></div>}
    </div>
  );
}
