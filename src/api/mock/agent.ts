// The mock's Agent: a scripted, deterministic stand-in for the model over the mock drives (loaded on first use).
// It matches the question against a few scenarios, streams steps and answer with timers, and proposes cards;
// approving a TRASH card really moves the nodes out of the fake tree (the backend's recycle), so the map and tree update.
//   「C 盘还能腾出多少」 → 4 steps (R1-Agent) → tally → TRASH card (ubuntu iso + old-experiments) → approve → done → a fromCard turn
//   「这是什么」 + a folder context → 2 steps + a short answer; on `.wdm` (the one ENV doesn't recognise) also a web search, a page, SOURCES
//   「docker」 → COMMAND card      「管理员」/「压缩」 → admin COMMAND card (RUN, then CONFIRM)
//   「搬」             → MOVE card (old-experiments to D:; with「程序」an admin one); it really leaves the fake tree
//   「规则」           → RULE card       「问我」/「拿不准」 → ASK card       anything else → one step and a short answer
// URL switches: ?mock&agent=nokey (no Key) · error (the next ask fails with 'network') · cards (one card of every kind, waiting) · done (the R1-Agent conversation)
import type {
  AgentApi, AgentCard, AgentContext, AgentKeys, AgentRule, AgentSkill, AgentState, AgentStep, AgentTally, AgentTurn, AskCard, CmdError, CommandCard,
  MoveCard, Provider, RuleCard, TrashCard, TrashItem, CardAction, WebSource,
} from '../types';
import { formatSize } from '../../lib/size';
import { providerOf } from '../../lib/models';
import { mockSettings } from '../mock';
import type { MockBackend } from './backend';

const fail = (code: string, message: string): CmdError => ({ code, message });
const clone = <T,>(x: T): T => JSON.parse(JSON.stringify(x)) as T;
const DAY = 864e5;
const GiB = 1024 ** 3;

export const SKILL_DEFAULT = `---
name: devjanitor
description: 帮我看清 C 盘被什么占了，提议能清的。
---

# 你是谁
你是 DevJanitor 里的 Agent。只能提议，我点了才执行。
看准了就直接出卡片，别问我要不要出。

# 怎么查
1. 先看扫描结果里最大的几个文件夹，再往里看。
2. 认不出来的文件夹，用 dir 看一层，再说它是什么。
3. 只凭名字、路径、大小、时间下结论，不猜文件内容。

# 怎么提议
- 一张卡片一件事，写清能腾出多少、删了会怎样。
- 项目的依赖和构建产物：很久没动的才提。
- 下载文件夹里的安装包：问我还要不要。
- Docker、WSL 的虚拟磁盘：给命令卡片，不直接删。
- 很大、还在用、删不得的：别的盘有空就提议搬过去。
- 同一类东西常出现，提议加一条一键清理的规则。

# 说话
中文，短句。大小写成 6.1 GB 这样。
`;
export const SKILL_FIXED = ['工具和四种卡片', '受保护的地方', '隐私文件夹', '只读命令清单', '不读文件内容', '联网搜索'];

const ME = 'C:\\Users\\me';
const ISO_PATH = `${ME}\\Downloads\\ubuntu-26.04-desktop-amd64.iso`;
const OLD_PATH = `${ME}\\Projects\\old-experiments`;
const PKG_PATH = 'C:\\ProgramData\\Package Cache';
const DOCKER_CMD = 'docker system prune --all --volumes --force';
const VHDX_PATH = `${ME}\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx`;
const OUT_LINES = ['Deleted Images:', 'untagged: node:20-bookworm', 'deleted: sha256:7d1e0c4a9b62f1…', 'untagged: python:3.12-slim', 'deleted: sha256:a03f88e2c51d97…',
  'deleted: sha256:5be14c09d7a3e8…', 'Deleted build cache objects: 214', 'Total reclaimed space: 12.31GB'];

export interface MockAgentOpts { /** Timer speed factor: 50 = fifty times faster (tests). */ speed?: number; flag?: string }

type Ev = { kind: 'turn'; data: AgentTurn } | { kind: 'card'; data: AgentCard };

interface Looked { driveId: string; nodeId: number; path: string; bytes: number; modified: number; files: number }

export class MockAgent implements AgentApi {
  private keys: AgentKeys;
  private failNext: boolean;
  private turns: AgentTurn[] = [];
  private cards: AgentCard[] = [];
  private busy = false;
  private listeners = new Set<(e: Ev) => void>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private skill = SKILL_DEFAULT;
  private ruleList: AgentRule[] = [];
  private n = 0;
  private runningTurn: string | null = null;
  private readonly speed: number;
  /** Real bytes the card items had when proposed (the tree changes under them). */
  private looked = new Map<string, Looked>();

  constructor(private b: MockBackend, opts: MockAgentOpts = {}) {
    const flag = opts.flag ?? '';
    this.speed = opts.speed ?? 1;
    this.keys = { deepseek: flag !== 'nokey', anthropic: false };
    this.failNext = flag === 'error';
  }

  /** Called once by the factory for ?agent=cards / done (needs the scan, so it waits for it). */
  async preload(flag: string) {
    if (flag === 'done') await this.preloadDone();
    else if (flag === 'cards') await this.preloadCards();
  }

  // ---------------------------------------------------------------- plumbing
  private id(p: string) { return `${p}${++this.n}`; }
  private emit(e: Ev) { const c = clone(e); for (const l of [...this.listeners]) l(c); }
  private later(ms: number, fn: () => void) {
    const t = setTimeout(() => { this.timers.delete(t); fn(); }, Math.max(0, ms / this.speed));
    this.timers.add(t);
  }
  private turn(id: string) { return this.turns.find((t) => t.id === id)!; }
  private findCard(id: string) { return this.cards.find((c) => c.id === id); }
  private pushTurn(t: AgentTurn) { this.turns.push(t); this.emit({ kind: 'turn', data: t }); }
  private touchTurn(t: AgentTurn) { this.emit({ kind: 'turn', data: t }); }
  private putCard(c: AgentCard) {
    const i = this.cards.findIndex((x) => x.id === c.id);
    if (i < 0) this.cards.push(c); else this.cards[i] = c;
    this.emit({ kind: 'card', data: c });
    return c;
  }
  private newTurn(ask: string | null, context: AgentContext | null, fromCard: string | null = null): AgentTurn {
    return { id: this.id('t'), ask, context, fromCard, at: Date.now(), steps: [], answer: '', sources: [], tally: null, cardIds: [], state: 'running', error: null, tookMs: 0 };
  }

  // ---------------------------------------------------------------- the scanned tree
  private tree() { try { return this.b.scanned('C:'); } catch { return null; } }
  private look(path: string): Looked | null {
    const t = this.tree();
    if (!t) return null;
    const id = t.lookup(path);
    if (id < 0 || !t.exists(id)) return null;
    return { driveId: 'C:', nodeId: id, path, bytes: t.alloc[id], modified: t.modified[id], files: t.files[id] };
  }
  private async autoBytes() {
    try { return (await this.b.clean.items('C:')).reduce((s, i) => s + i.bytes, 0); } catch { return 0; }
  }

  // ---------------------------------------------------------------- AgentApi
  async state(): Promise<AgentState> {
    return clone({ keySet: this.hasKey(), keys: this.keys, model: mockSettings().agentModel, turns: this.turns, cards: this.cards, busy: this.busy });
  }

  async ask(text: string, context: AgentContext | null): Promise<AgentTurn> {
    if (!this.hasKey()) throw fail('noKey', 'no key for the chosen model');
    if (this.busy) throw fail('busy', 'a turn is running');
    const t = this.newTurn(text, context);
    this.pushTurn(t);
    this.run(t, text, context);
    return clone(t);
  }

  async stop() {
    const id = this.runningTurn;
    if (!id) return;
    this.clearTimers();
    const t = this.turn(id);
    for (const s of t.steps) if (s.state === 'running') s.state = 'failed';
    t.state = 'stopped';
    this.finish(t);
  }

  async retry(turnId: string): Promise<AgentTurn> {
    if (this.busy) throw fail('busy', 'a turn is running');
    const old = this.turns.find((t) => t.id === turnId);
    if (!old || (old.state !== 'failed' && old.state !== 'stopped')) throw fail('io', 'nothing to retry');
    Object.assign(old, { steps: [], answer: '', sources: [], tally: null, cardIds: [], state: 'running', error: null, tookMs: 0, at: Date.now() } satisfies Partial<AgentTurn>);
    this.touchTurn(old);
    this.run(old, old.ask ?? '', old.context);
    return clone(old);
  }

  async fresh(): Promise<AgentState> {
    if (this.cards.some((c) => c.kind === 'move' && c.state === 'running')) throw fail('busy', 'a folder is being moved');
    this.clearTimers();
    this.turns = []; this.cards = []; this.busy = false; this.runningTurn = null;
    return this.state();
  }

  async card(cardId: string, action: CardAction): Promise<AgentCard> {
    const c = this.findCard(cardId);
    if (!c) throw fail('gone', 'no such card');
    const running = c.state === 'running';
    if (running && action.act !== 'stop') throw fail('busy', 'the card is running');
    switch (c.kind) {
      case 'trash': return this.trashAct(c, action);
      case 'command': return this.cmdAct(c, action);
      case 'move': return this.moveAct(c, action);
      case 'rule': return this.ruleAct(c, action);
      case 'ask': return this.askAct(c, action);
    }
  }

  private hasKey() { return this.keys[providerOf(mockSettings().agentModel)]; }
  async keySet(provider: Provider, key: string) {
    if (!key.trim()) throw fail('bad', 'empty key');
    this.keys[provider] = true; // the Key itself is dropped right here
  }
  async keyClear(provider: Provider) { this.keys[provider] = false; }
  async skillGet(): Promise<AgentSkill> { return this.skillOf(); }
  async skillSet(text: string | null): Promise<AgentSkill> { this.skill = text === null ? SKILL_DEFAULT : text; return this.skillOf(); }
  private skillOf(): AgentSkill { return { text: this.skill, isDefault: this.skill === SKILL_DEFAULT, defaultText: SKILL_DEFAULT, fixed: [...SKILL_FIXED] }; }
  async rules() { return clone(this.ruleList); }
  async ruleRemove(id: string) { this.ruleList = this.ruleList.filter((r) => r.id !== id); return clone(this.ruleList); }
  async openSource(turnId: string, n: number) {
    // a browser preview opens nothing by itself; it only checks what Rust checks
    if (!this.turns.find((t) => t.id === turnId)?.sources.some((s) => s.n === n)) throw fail('refused', 'no such source');
  }
  async openBin() { /* no Explorer in a browser */ }
  async onEvent(cb: (e: Ev) => void) { this.listeners.add(cb); return () => { this.listeners.delete(cb); }; }

  private clearTimers() { for (const t of this.timers) clearTimeout(t); this.timers.clear(); }

  // ---------------------------------------------------------------- a turn
  /** Streams steps (each 'running' then 'ok'), then the answer in chunks, then the cards. */
  private run(t: AgentTurn, text: string, context: AgentContext | null) {
    this.busy = true;
    this.runningTurn = t.id;
    const t0 = Date.now();
    void this.plan(text, context).then((p) => {
      if (this.runningTurn !== t.id) return;
      const steps = p.steps;
      const next = (i: number) => {
        if (i >= steps.length) { this.later(120, () => this.stream(t, p, 0)); return; }
        const s: AgentStep = { ...steps[i], state: 'running' };
        t.steps.push(s);
        this.touchTurn(t);
        this.later(300, () => {
          s.state = 'ok';
          t.tookMs = Date.now() - t0;
          this.touchTurn(t);
          if (this.failNext && i === 0) { this.failNext = false; this.fail(t); return; }
          next(i + 1);
        });
      };
      if (this.failNext && !steps.length) { this.failNext = false; this.fail(t); return; }
      next(0);
    });
  }

  private fail(t: AgentTurn) {
    t.state = 'failed';
    t.error = { code: 'network', status: null, message: '连不上 DeepSeek', detail: 'error sending request for url (https://api.deepseek.com/chat/completions): connection closed before message completed', retryAfterSec: null };
    t.steps.push({ id: this.id('s'), kind: 'scan', title: '连不上 DeepSeek', code: null, detail: '网络断了，问题和上面这步都留着', state: 'failed', ms: 30_000 });
    this.finish(t);
  }

  private stream(t: AgentTurn, p: Plan, pos: number) {
    if (this.runningTurn !== t.id) return;
    if (pos < p.answer.length) {
      t.answer = p.answer.slice(0, pos + 6);
      this.touchTurn(t);
      this.later(25, () => this.stream(t, p, pos + 6));
      return;
    }
    t.answer = p.answer;
    t.sources = p.sources ?? [];
    t.tally = p.tally ?? null;
    for (const mk of p.cards ?? []) { const c = this.putCard(mk(t.id)); t.cardIds.push(c.id); }
    t.state = 'done';
    t.tookMs = Math.max(t.tookMs, p.tookMs ?? 0);
    this.finish(t);
  }

  private finish(t: AgentTurn) {
    this.busy = false;
    this.runningTurn = null;
    this.touchTurn(t);
  }

  // ---------------------------------------------------------------- scenarios
  private async plan(text: string, context: AgentContext | null): Promise<Plan> {
    const q = text.toLowerCase();
    if (/管理员|压缩|vhd|optimize/.test(q)) return this.planAdmin();
    if (/docker|prune/.test(q)) return this.planDocker();
    if (/搬/.test(q)) return this.planMove(/程序/.test(q));
    if (/规则/.test(q)) return this.planRule();
    if (/问我|拿不准|ml-playground/.test(q)) return this.planAsk();
    if (/这是什么|是什么|what/.test(q) && context) return this.planWhat(context);
    if (/腾出|还能|清|空间|多少|c 盘|c盘/.test(q)) return this.planFree();
    return { steps: [{ id: this.id('s'), kind: 'scan', title: '看了扫描结果', code: null, detail: '我只看得到名字、路径、大小和时间', state: 'ok', ms: 800 }],
      answer: '我只能看名字、路径、大小和时间。可以问我「C 盘还能腾出多少」，或者选中一个文件夹问「这是什么」。', tookMs: 800, failable: true };
  }

  private step(kind: AgentStep['kind'], title: string, code: string | null, detail: string, ms: number): AgentStep {
    return { id: this.id('s'), kind, title, code, detail, state: 'ok', ms };
  }

  private async planFree(): Promise<Plan> {
    const drive = this.b.drives().find((d) => d.id === 'C:')!;
    const auto = await this.autoBytes();
    const iso = this.look(ISO_PATH), old = this.look(OLD_PATH);
    const packs = this.look(`${ME}\\Downloads`);
    const items = [iso, old].filter((x): x is Looked => !!x);
    const bin = items.reduce((s, x) => s + x.bytes, 0);
    const months = old ? Math.max(1, Math.round((Date.now() - old.modified) / (30 * DAY))) : 4;
    const steps = [
      this.step('scan', '看了扫描结果', null, `C: 已用 ${formatSize(drive.usedBytes)}，一键能清 ${formatSize(auto)}`, 1000),
      this.step('folder', '看了', 'Downloads', packs ? `${iso ? `最大的是 ${iso.path.split('\\').pop()} ${formatSize(iso.bytes)}` : '没有大的安装包了'}` : '没扫到', 2000),
      this.step('folder', '看了', 'Projects\\old-experiments', old ? `${months} 个月没动，里面没有 .git` : '已经不在了', 2000),
      this.step('command', '跑了', 'docker system df', '镜像和构建缓存里约 12.3 GB 能回收', 4000),
    ];
    const tally: AgentTally = {
      direct: auto, bin,
      parts: [
        { label: '缓存和构建产物', bytes: auto, how: 'clean', note: null },
        ...(items.length ? [{ label: items.length === 2 ? '两样像是用不上了' : '一样像是用不上了', bytes: bin, how: 'bin' as const, note: '下面的卡片' }] : []),
        { label: 'Docker 的虚拟磁盘里', bytes: Math.round(12.3 * GiB), how: 'note' as const, note: '点卡片跑' },
      ],
    };
    const answer = items.length
      ? `**直接能腾出的**是一键清理里的缓存和构建产物。另外 ${items.length} 样像是用不上了，我放进了下面的卡片。`
      : '**直接能腾出的**是一键清理里的缓存和构建产物。';
    return {
      steps, answer, tally, tookMs: 9000,
      cards: items.length ? [(turnId) => this.trashCard(turnId, items.map((x) => ({ ...x, why: x.path === ISO_PATH ? `系统镜像 · ${new Date(x.modified).toISOString().slice(0, 10)} 下的` : `${months} 个月没动 · 没有 .git`, protectedWhy: null })))] : [],
      failable: true,
    };
  }

  private async planWhat(ctx: AgentContext): Promise<Plan> {
    const path = ctx.path ?? ctx.label;
    const name = path.split('\\').pop() || ctx.label;
    const l = ctx.path ? this.look(ctx.path) : null;
    const sz = l ? formatSize(l.bytes) : '不小';
    if (name.toLowerCase() === '.wdm') {
      return {
        steps: [
          this.step('folder', '看了', name, l ? `${l.files.toLocaleString('en-US')} 个文件，${sz}` : '看不到它的大小', 200),
          this.step('web', '搜了网页', '.wdm folder', '2 条', 1300),
          this.step('web', '看了网页', 'github.com', 'webdriver_manager · 38 字', 900),
        ],
        answer: `**${name}**：${sz}。\n\nPython 的 webdriver_manager 下的浏览器驱动，跑 Selenium 测试时下的[1]。里面按版本分文件夹，和盘上看到的对得上：删了，下次跑测试会自己再下[1][2]。`,
        sources: [
          { n: 1, title: 'webdriver_manager: manage browser drivers for Selenium', url: 'https://github.com/SergeyPirogov/webdriver_manager' },
          { n: 2, title: 'webdriver-manager · PyPI', url: 'https://pypi.org/project/webdriver-manager/' },
        ],
        tookMs: 2400,
      };
    }
    return {
      steps: [
        this.step('folder', '看了', name, l ? `${l.files.toLocaleString('en-US')} 个文件，${sz}` : '看不到它的大小', 200),
        this.step('command', '跑了只读命令', `dir /s ${path}`, `${sz}，最新一份在 ${l ? new Date(l.modified).toISOString().slice(0, 10) : '不久前'}`, 600),
        this.step('find', '按名字找', name, '在 ml-playground\\.venv 里', 1100),
      ],
      answer: `**${name}** 像是某个工具的下载缓存，${sz}。\n\n每次升级它会多下一份，旧的不删。\n\n删了不影响你的项目，下次运行再下一份。`,
      tookMs: 1900,
    };
  }

  private planDocker(): Plan {
    return {
      steps: [this.step('command', '跑了', 'docker system df', '镜像和构建缓存里约 12.3 GB 能回收', 1200)],
      answer: '镜像和构建缓存里约 **12.3 GB** 能回收。下面是命令，你点了才跑。',
      tookMs: 1200,
      cards: [(turnId) => this.commandCard(turnId, false)],
      failable: true,
    };
  }
  private planAdmin(): Plan {
    return {
      steps: [this.step('folder', '看了', 'AppData\\Local\\Docker', `ext4.vhdx ${formatSize(this.look(VHDX_PATH)?.bytes ?? 38.6 * GiB)}`, 800)],
      answer: '压缩虚拟磁盘要管理员权限，你点了再确认一次才跑。先退出 Docker。',
      tookMs: 800,
      cards: [(turnId) => this.commandCard(turnId, true)],
    };
  }
  private planMove(admin: boolean): Plan {
    const path = admin ? 'C:\\Program Files\\Go' : OLD_PATH;
    const l = this.look(path);
    if (!l) return { steps: [], answer: `\`${path}\` 已经不在那里了。` };
    return {
      steps: [this.step('folder', '看了', admin ? path : 'Projects\\old-experiments', `${l.files.toLocaleString('en-US')} 个文件，${formatSize(l.bytes)}`, 600)],
      answer: admin ? '程序搬走后老位置留一个联接，照旧能打开。先退出它。' : '很久没动，放 D: 就行。卡片上能换盘，点了才搬。',
      tookMs: 600,
      cards: [(turnId) => this.moveCard(turnId, l, admin)],
    };
  }
  private planRule(): Plan {
    return {
      steps: [this.step('folder', '看了', '.wdm', '23 个文件，712 MB，多个版本的浏览器驱动', 700)],
      answer: '`.wdm` 里是跑浏览器测试时下的驱动，每升一次级多一份，旧的没人删。我建议加一条一键清理的规则。',
      tookMs: 700,
      cards: [(turnId) => this.ruleCard(turnId)],
    };
  }
  private planAsk(): Plan {
    return {
      steps: [this.step('folder', '看了', 'Projects\\ml-playground\\data', '9.9 GB，全是数据文件', 500)],
      answer: '我拿不准，问你一下。',
      tookMs: 500,
      cards: [(turnId) => this.askCard(turnId)],
    };
  }

  // ---------------------------------------------------------------- card makers
  private trashCard(turnId: string, items: (Looked & { why: string; protectedWhy: string | null })[]): TrashCard {
    const card: TrashCard = {
      id: this.id('c'), turnId, kind: 'trash', state: 'waiting', at: Date.now(),
      items: items.map((x): TrashItem => {
        const id = `${x.driveId}:${x.nodeId}`;
        this.looked.set(id, x);
        return { id, path: x.path, driveId: x.driveId, nodeId: x.nodeId, bytes: x.bytes, why: x.why, protectedWhy: x.protectedWhy, checked: !x.protectedWhy, state: 'waiting', detail: null };
      }),
    };
    return card;
  }
  private commandCard(turnId: string, admin: boolean): CommandCard {
    return {
      id: this.id('c'), turnId, kind: 'command', state: 'waiting', at: Date.now(),
      command: admin ? `Optimize-VHD -Path "${VHDX_PATH}" -Mode Full` : DOCKER_CMD,
      what: admin ? '压缩 Docker 的虚拟磁盘，把空出来的还给 C 盘。先退出 Docker。' : '删停掉的容器、没在用的镜像、卷和构建缓存。',
      frees: admin ? '12.3 GB' : '12.3 GB · 在 Docker 的虚拟磁盘里', undo: admin ? null : '不能，卷里的数据回不来',
      risk: admin ? 'medium' : 'high', admin, exitCode: null, output: '', startedAt: null, tookMs: null,
    };
  }
  private moveCard(turnId: string, l: Looked, admin: boolean): MoveCard {
    const name = l.path.split('\\').pop()!;
    const drives = this.b.drives().filter((d) => d.fast && d.id !== l.driveId).map((d) => ({ id: d.id, label: d.label, free: d.totalBytes - d.usedBytes, to: `${d.id}\\Moved\\${name}` }));
    return {
      id: this.id('c'), turnId, kind: 'move', state: 'waiting', at: Date.now(), from: l.path, to: drives[0].to, nodeId: l.nodeId, what: admin ? 'app' : 'folder', link: admin, admin,
      files: l.files, bytes: l.bytes, why: admin ? '不常用的程序' : '很久没动的项目', drives, back: false, proposedBack: false, resume: false, phase: null, doneBytes: 0, totalBytes: 0, detail: null,
    };
  }
  private ruleCard(turnId: string): RuleCard {
    return {
      id: this.id('c'), turnId, kind: 'rule', state: 'waiting', at: Date.now(), name: 'WebDriverManager 下的驱动', pattern: '.wdm\\*',
      rebuild: '下次跑浏览器测试自己再下', defaultOn: false, matches: 23, bytes: Math.round(712 * 1024 ** 2), ruleId: null,
    };
  }
  private askCard(turnId: string): AskCard {
    return {
      id: this.id('c'), turnId, kind: 'ask', state: 'waiting', at: Date.now(), question: 'ml-playground\\data 能重新下吗',
      detail: '9.9 GB，我只看得到文件名，分不清是下载的还是你做的。', answer: null,
      options: [
        { id: 'keep', label: '留着', hint: '以后不再提它', isDefault: true },
        { id: 'redownload', label: '能重新下', hint: '出一张移到回收站的卡片', isDefault: false },
        { id: 'myself', label: '我自己看看', hint: '在资源管理器里打开', isDefault: false },
      ],
    };
  }

  // ---------------------------------------------------------------- card actions
  private setCard<T extends AgentCard>(c: T, patch: Partial<T>): T { Object.assign(c, patch); this.emit({ kind: 'card', data: c }); return c; }

  /** A finished card's result goes back to the model: a turn with `fromCard` and the model's one-line remark. */
  private remark(c: AgentCard, answer: string) {
    const t = this.newTurn(null, null, c.id);
    this.pushTurn(t);
    this.runningTurn = t.id; this.busy = true;
    const p: Plan = { steps: [], answer, tookMs: 0 };
    this.later(200, () => this.stream(t, p, 0));
  }

  private trashAct(c: TrashCard, a: CardAction): AgentCard {
    switch (a.act) {
      case 'approve': {
        if (c.state !== 'waiting') throw fail('busy', 'not waiting');
        const want = new Set(a.items ?? c.items.filter((i) => i.checked).map((i) => i.id));
        for (const i of c.items) i.checked = want.has(i.id);
        const chosen = c.items.filter((i) => i.checked);
        if (!chosen.length) throw fail('bad', 'nothing checked');
        if (chosen.some((i) => i.protectedWhy)) return this.setCard(c, { state: 'confirm' });
        return this.trashRun(c);
      }
      case 'confirm': if (c.state !== 'confirm') throw fail('busy', 'not asking'); return this.trashRun(c);
      case 'back': return this.setCard(c, { state: 'waiting' });
      case 'skip':
        for (const i of c.items) if (i.state === 'waiting') i.state = 'skipped';
        return this.setCard(c, { state: 'skipped' });
      case 'retry': {
        for (const i of c.items) if (i.state === 'failed') { i.state = 'waiting'; i.detail = null; i.checked = true; }
        return this.trashRun(c);
      }
      default: throw fail('bad', `not for a trash card: ${a.act}`);
    }
  }

  private trashRun(c: TrashCard): AgentCard {
    const todo = c.items.filter((i) => i.checked && i.state === 'waiting');
    for (const i of c.items) if (!i.checked && i.state === 'waiting') i.state = 'skipped';
    this.setCard(c, { state: 'running' });
    const step = (k: number) => {
      if (k >= todo.length) {
        const bad = c.items.filter((i) => i.state === 'failed').length, ok = c.items.filter((i) => i.state === 'done').length;
        this.setCard(c, { state: bad ? (ok ? 'partial' : 'failed') : 'done' });
        const moved = c.items.filter((i) => i.state === 'done').reduce((s, i) => s + i.bytes, 0);
        if (!bad) this.remark(c, `移好了，清空回收站后才腾出 ${formatSize(moved)}。`);
        else this.remark(c, ok ? `移了 ${ok} 项，有 ${bad} 项没移成：${c.items.find((i) => i.state === 'failed')?.detail ?? ''}。` : `一项都没移成：${c.items.find((i) => i.state === 'failed')?.detail ?? ''}。`);
        return;
      }
      const it = todo[k];
      it.state = 'moving'; it.detail = `正在移 · ${(this.looked.get(it.id)?.files ?? 1).toLocaleString('en-US')} 个文件`;
      this.emit({ kind: 'card', data: c });
      this.later(500, () => {
        const nodeId = it.nodeId ?? -1;
        this.b.recycle(it.driveId ?? 'C:', nodeId).then(() => {
          it.state = 'done'; it.detail = null;
        }, (e: CmdError) => {
          it.state = 'failed';
          it.detail = e.code === 'protected' ? '受保护的地方，不能移' : e.code === 'gone' ? '已经不在盘上了' : e.message;
        }).then(() => { this.emit({ kind: 'card', data: c }); step(k + 1); });
      });
    };
    step(0);
    return c;
  }

  private cmdAct(c: CommandCard, a: CardAction): AgentCard {
    switch (a.act) {
      case 'back': if (c.state !== 'confirm') throw fail('bad', 'not asking'); return this.setCard(c, { state: 'waiting' });
      case 'approve': case 'retry': case 'confirm': {
        if (a.act === 'confirm' ? c.state !== 'confirm' : c.state !== 'waiting' && c.state !== 'failed') throw fail('busy', 'not waiting');
        if (c.admin && a.act !== 'confirm') return this.setCard(c, { state: 'confirm' });
        this.setCard(c, { state: 'running', output: '', exitCode: null, startedAt: Date.now(), tookMs: null });
        let k = 0;
        const tick = () => {
          if (k < OUT_LINES.length) {
            c.output += `${OUT_LINES[k++]}\n`;
            this.emit({ kind: 'card', data: c });
            this.later(350, tick);
            return;
          }
          this.setCard(c, { state: 'done', exitCode: 0, tookMs: 41_000 });
          this.remark(c, '跑完了。空间还在 Docker 的虚拟磁盘里，压缩后才还给 C 盘。');
        };
        this.later(300, tick);
        return c;
      }
      case 'stop': {
        if (c.state !== 'running') throw fail('busy', 'not running');
        this.clearTimers();
        this.busy = false; this.runningTurn = null;
        return this.setCard(c, { state: 'failed', exitCode: null, tookMs: Date.now() - (c.startedAt ?? Date.now()), output: `${c.output}已停止\n` });
      }
      case 'skip': return this.setCard(c, { state: 'skipped' });
      default: throw fail('bad', `not for a command card: ${a.act}`);
    }
  }

  private moveAct(c: MoveCard, a: CardAction): AgentCard {
    switch (a.act) {
      case 'drive': {
        const d = c.drives.find((x) => x.id === a.drive);
        if (!d || c.back || (c.state !== 'waiting' && c.state !== 'failed')) throw fail('refused', 'not now');
        return this.setCard(c, { to: d.to, state: 'waiting', detail: null });
      }
      case 'back': if (c.state !== 'confirm' && !(c.state === 'failed' && c.back)) throw fail('bad', 'not asking'); return this.setCard(c, c.back ? { state: 'done', back: false, detail: null } : { state: 'waiting' });
      case 'skip': return this.setCard(c, { state: 'skipped' });
      case 'approve': case 'retry': case 'moveBack':
        if (a.act === 'moveBack') c.back = true;
        if (c.admin) return this.setCard(c, { state: 'confirm' });
        return this.moveRun(c);
      case 'confirm': if (c.state !== 'confirm') throw fail('busy', 'not asking'); return this.moveRun(c);
      case 'stop':
        if (c.state !== 'running') throw fail('busy', 'not running');
        this.clearTimers();
        return this.setCard(c, { state: 'failed', detail: '停了，没搬：原来的没动' });
      default: throw fail('bad', `not for a move card: ${a.act}`);
    }
  }
  private moveRun(c: MoveCard): AgentCard {
    this.setCard(c, { state: 'running', phase: 'copy', doneBytes: 0, totalBytes: c.bytes, detail: null });
    const tick = () => {
      if (c.phase === 'copy' || c.phase === 'check') {
        const done = c.doneBytes + c.bytes / 12;
        if (done < c.bytes) this.setCard(c, { doneBytes: done });
        else this.setCard(c, c.phase === 'copy' ? { phase: 'check', doneBytes: 0 } : { phase: 'swap', doneBytes: 0, totalBytes: 0 });
        this.later(250, tick);
      } else if (c.phase === 'swap') {
        this.setCard(c, { phase: 'delete' });
        this.later(300, tick);
      } else {
        if (!c.back && c.nodeId !== null) void this.b.recycle(c.from.slice(0, 2), c.nodeId).catch(() => {});
        this.setCard(c, { state: 'done' });
        this.remark(c, c.back ? '搬回来了。' : `搬好了，在 ${c.to}。`);
      }
    };
    this.later(250, tick);
    return c;
  }

  private ruleAct(c: RuleCard, a: CardAction): AgentCard {
    if (a.act === 'approve') {
      const rule: AgentRule = { id: this.id('r'), name: c.name, pattern: c.pattern, rebuild: c.rebuild, defaultOn: c.defaultOn, addedAt: Date.now() };
      this.ruleList.push(rule);
      const done = this.setCard(c, { state: 'done', ruleId: rule.id });
      this.remark(c, `加好了，一键清理里会单独一类「Agent 加的」。`);
      return done;
    }
    if (a.act === 'undo') {
      this.ruleList = this.ruleList.filter((r) => r.id !== c.ruleId);
      return this.setCard(c, { state: 'skipped', ruleId: null });
    }
    if (a.act === 'skip') return this.setCard(c, { state: 'skipped' });
    throw fail('bad', `not for a rule card: ${a.act}`);
  }

  private askAct(c: AskCard, a: CardAction): AgentCard {
    if (a.act === 'skip') return this.setCard(c, { state: 'skipped' });
    if (a.act !== 'answer') throw fail('bad', `not for an ask card: ${a.act}`);
    const opt = c.options.find((o) => o.id === a.option);
    if (!opt) throw fail('bad', 'no such option');
    const done = this.setCard(c, { state: 'done', answer: opt.id });
    this.remark(c, opt.id === 'keep' ? '好，留着，以后不再提它。' : opt.id === 'redownload' ? '好，下次我出一张移到回收站的卡片。' : '好，你自己看。');
    return done;
  }

  // ---------------------------------------------------------------- preloads (screenshots)
  private async preloadDone() {
    const turn = this.newTurn('C 盘还能腾出多少', null);
    turn.at = new Date().setHours(14, 2, 0, 0);
    const p = await this.planFree();
    turn.steps = p.steps; turn.answer = p.answer; turn.tally = p.tally ?? null; turn.tookMs = p.tookMs ?? 0; turn.state = 'done';
    this.turns.push(turn);
    for (const mk of p.cards ?? []) { const c = mk(turn.id); this.cards.push(c); turn.cardIds.push(c.id); }
  }
  private async preloadCards() {
    const turn = this.newTurn('给我每种卡片各一张', null);
    turn.answer = '各种卡片，每张都等你点。';
    turn.state = 'done';
    const iso = this.look(ISO_PATH), old = this.look(OLD_PATH), pkg = this.look(PKG_PATH);
    const mk: Looked[] = [iso, old, pkg].filter((x): x is Looked => !!x);
    const trash = this.trashCard(turn.id, mk.map((x) => ({ ...x, why: x === iso ? '系统镜像 · 2026-05-08 下的' : x === old ? '4 个月没动 · 没有 .git' : '安装程序修复、卸载时要用', protectedWhy: x === pkg ? '安装程序修复、卸载时要用' : null })));
    const cards: AgentCard[] = [trash, this.commandCard(turn.id, false), ...(old ? [this.moveCard(turn.id, old, false)] : []), this.ruleCard(turn.id), this.askCard(turn.id)];
    this.turns.push(turn);
    for (const c of cards) { this.cards.push(c); turn.cardIds.push(c.id); }
  }
}

interface Plan {
  steps: AgentStep[];
  answer: string;
  sources?: WebSource[];
  tally?: AgentTally;
  cards?: ((turnId: string) => AgentCard)[];
  tookMs?: number;
  /** The `agent=error` switch may fail this turn after its first step. */
  failable?: boolean;
}

let inst: { b: MockBackend; agent: MockAgent; ready: Promise<void> } | null = null;
function make(b: MockBackend, opts?: MockAgentOpts) {
  const flag = opts?.flag ?? (typeof location === 'undefined' ? '' : new URLSearchParams(location.search).get('agent') ?? '');
  const agent = new MockAgent(b, { speed: opts?.speed ?? b.cfg.speed, flag });
  return (inst = { b, agent, ready: agent.preload(flag) });
}
/** The one mock Agent of this backend (a fresh backend, as tests make with resetMockBackend, gets a fresh Agent). */
export function mockAgent(b: MockBackend, opts?: MockAgentOpts): Promise<MockAgent> {
  const cur = inst && inst.b === b ? inst : make(b, opts);
  return cur.ready.then(() => cur.agent);
}
/** Tests: start the Agent of `b` over with another switch (`flag`: nokey · error · cards · done). */
export function resetMockAgent(b: MockBackend, opts?: MockAgentOpts): Promise<MockAgent> {
  const cur = make(b, opts);
  return cur.ready.then(() => cur.agent);
}
