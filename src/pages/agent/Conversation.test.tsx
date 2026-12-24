import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { changedLines } from '../set/SkillEditor';
import { Conversation, Tally, TurnView } from './Conversation';
import { Markdown } from './markdown';
import { move, turn } from './fixtures';

const props = { source: vi.fn(), stop: vi.fn(), retry: vi.fn(), go: vi.fn() };

describe('Tally', () => {
  it('direct number is big; the Recycle Bin part is its own row with the reminder', () => {
    const g = 1024 ** 3;
    const go = vi.fn();
    render(<Tally go={go} t={{ direct: 30 * g, bin: 10.6 * g, parts: [
      { label: '一键清理', bytes: 30 * g, how: 'clean', note: null },
      { label: '移到回收站', bytes: 10.6 * g, how: 'bin', note: null }] }} />);
    expect(screen.getByLabelText('直接能腾出').textContent).toContain('30.0 GB');
    expect(screen.getByText(/清空后才腾出/)).toBeTruthy();
    expect(screen.getByText('移到回收站')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /CLEAN/ }));
    expect(go).toHaveBeenCalled();
  });
  it('with nothing freed at once the big number is what emptying the Recycle Bin frees', () => {
    const mb = 1024 ** 2;
    render(<Tally go={vi.fn()} t={{ direct: 0, bin: 293 * mb, parts: [{ label: '移到回收站', bytes: 293 * mb, how: 'bin', note: null }] }} />);
    expect(screen.getByLabelText('清空回收站后能腾出').textContent).toBe('约293 MB清空回收站后腾出');
    expect(screen.queryByLabelText('直接能腾出')).toBeNull();
  });
  it('with nothing to free there is no big number', () => {
    const { container } = render(<Tally go={vi.fn()} t={{ direct: 0, bin: 0, parts: [{ label: '提一句', bytes: 0, how: 'note', note: null }] }} />);
    expect(container.querySelector('.dj-ag-big')).toBeNull();
    expect(screen.getByText('提一句')).toBeTruthy();
  });
});

describe('TurnView', () => {
  it('failed with auth: SET KEY, no RETRY; with network: RETRY', () => {
    const { unmount } = render(<TurnView turn={turn({ state: 'failed', error: { code: 'auth', message: 'bad key', raw: '401' } as never })} {...props} />);
    fireEvent.click(screen.getByRole('button', { name: /SET KEY/ }));
    expect(props.go).toHaveBeenCalledWith('set');
    expect(screen.queryByRole('button', { name: /RETRY/ })).toBeNull();
    unmount();
    render(<TurnView turn={turn({ id: 'tx', state: 'failed', error: { code: 'network', message: '连不上', raw: 'x' } as never })} {...props} />);
    fireEvent.click(screen.getByRole('button', { name: /RETRY/ }));
    expect(props.retry).toHaveBeenCalledWith('tx');
  });
  it('running shows STOP', () => {
    render(<TurnView turn={turn({ state: 'running' })} {...props} />);
    fireEvent.click(screen.getByRole('button', { name: /STOP/ }));
    expect(props.stop).toHaveBeenCalled();
  });
});

describe('web search', () => {
  it('shows the search as a step and the cited pages under the answer; a click names the source, not its address', () => {
    const step = { id: 's1', kind: 'web', title: '搜了网页', code: '.wdm folder', detail: '8 条', state: 'ok', ms: 1200 } as const;
    const failed = { ...step, id: 's2', code: 'webdriver', detail: '搜得太频繁，这次没搜成', state: 'failed' } as const;
    const sources = [{ n: 1, title: 'webdriver_manager', url: 'https://www.github.com/x/y' }, { n: 4, title: '<b>PyPI</b>', url: 'https://pypi.org/' }];
    const { container } = render(<TurnView turn={turn({ id: 'tw', state: 'done', steps: [step, failed], answer: '是驱动[1]，会重下[4]。', sources })} {...props} />);
    expect(container.querySelectorAll('[data-step="web"]')).toHaveLength(2);
    expect(container.querySelector('.pk-step--fail')?.textContent).toContain('搜得太频繁');
    expect(screen.getByText('.wdm folder').tagName).toBe('CODE');
    expect(screen.getByText('是驱动[1]，会重下[4]。')).toBeTruthy();
    const rows = screen.getByRole('list', { name: '网页来源' }).querySelectorAll('button');
    expect([...rows].map((r) => r.textContent)).toEqual(['[1]webdriver_managergithub.com', '[4]<b>PyPI</b>pypi.org']);
    fireEvent.click(rows[1]);
    expect(props.source).toHaveBeenCalledWith('tw', 4);
  });
  it('no sources, no list', () => {
    render(<TurnView turn={turn({ state: 'done', answer: 'x' })} {...props} />);
    expect(screen.queryByText('SOURCES')).toBeNull();
  });
});

describe('Conversation', () => {
  it('a card proposed in a remark on another card is shown, under that remark', () => {
    const turns = [turn({ id: 't1', ask: '搬' }), turn({ id: 't2', ask: null, fromCard: 'c1', answer: '换一个办法' })];
    const cards = [move({ id: 'c1', turnId: 't1', state: 'failed' }), move({ id: 'c2', turnId: 't2', from: 'C:\\other' })];
    render(<Conversation {...props} turns={turns} cards={cards} act={vi.fn()} bin={vi.fn()} asked={() => null} />);
    expect(screen.getByText('换一个办法')).toBeTruthy();
    expect(document.getElementById('dj-card-c1')?.contains(document.getElementById('dj-card-c2'))).toBe(true);
    expect(screen.getByText('C:\\other')).toBeTruthy();
  });
});

describe('markdown subset', () => {
  it('paragraphs, lists, bold and code; no HTML injection', () => {
    render(<Markdown text={'hello **bold** `c:\\x`\n\n- a\n- b\n\n1. one\n2. two\n\n<script>x</script>'} />);
    expect(screen.getByText('bold').tagName).toBe('B');
    expect(screen.getByText('c:\\x').tagName).toBe('CODE');
    expect(document.querySelectorAll('ul li')).toHaveLength(2);
    expect(document.querySelectorAll('ol li')).toHaveLength(2);
    expect(document.querySelector('script')).toBeNull();
  });
  const cells = (row: Element) => [...row.children].map((c) => c.textContent);
  it('a GFM table: head, rows, inline marks in cells, alignment; short columns stay on one line', () => {
    const { container } = render(<Markdown text={'看看：\n| 游戏 | 大小 | 最后改动 |\n|:---|---:|:-:|\n| **Cyberpunk** 2077 的整个文件夹 | 70 GB | `昨天` |\n| a \\| b | 6 GB |\n\n就这些'} />);
    expect(cells(container.querySelector('thead tr')!)).toEqual(['游戏', '大小', '最后改动']);
    const rows = [...container.querySelectorAll('tbody tr')];
    expect(rows.map(cells)).toEqual([['Cyberpunk 2077 的整个文件夹', '70 GB', '昨天'], ['a | b', '6 GB', '']]);
    expect(rows[0].querySelector('b')?.textContent).toBe('Cyberpunk');
    expect(rows[0].querySelector('code')?.textContent).toBe('昨天');
    expect([...rows[0].children].map((c) => c.className)).toEqual(['', 'is-right is-tight', 'is-center is-tight']);
    expect([...container.querySelectorAll('p')].map((p) => p.textContent)).toEqual(['看看：', '就这些']);
  });
  it('extra cells stay in the last one', () => {
    const { container } = render(<Markdown text={'| a | b |\n|---|---|\n| 1 | 2 | 3 |'} />);
    expect(cells(container.querySelector('tbody tr')!)).toEqual(['1', '2 | 3']);
  });
  it('a table still streaming stays readable: text until every column has its separator, then a table that grows', () => {
    const full = '| 游戏 | 大小 |\n|---|---|\n| Steam | 210 GB |';
    for (let n = 1; n <= full.length; n++) {
      const { container, unmount } = render(<Markdown text={full.slice(0, n)} />);
      for (const word of ['游戏', '大小', 'Steam', '210 GB']) if (full.slice(0, n).includes(word)) expect(container.textContent).toContain(word);
      expect(!!container.querySelector('table')).toBe(n >= full.indexOf('|---|-') + '|---|-'.length); // a dash in every column
      unmount();
    }
  });
  it('a pipe or a rule of dashes alone makes no table', () => {
    const { container } = render(<Markdown text={'a | b\nc\n\ntitle\n---\n| x | y |\n|---|'} />);
    expect(container.querySelector('table')).toBeNull();
  });
});

describe('changedLines', () => {
  it('marks only edited and added lines', () => {
    expect([...changedLines('a\nX\nc\nd', 'a\nb\nc')]).toEqual([1, 3]);
    expect(changedLines('a\nb', 'a\nb').size).toBe(0);
  });
});
