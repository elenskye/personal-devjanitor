// The Agent's models (the same list as AGENT_MODELS in crates/core/src/settings.rs) and whose API each one is.
import type { Provider } from '../api/types';

export const PROVIDERS: Record<Provider, { name: string; keyName: string; keyHint: string }> = {
  deepseek: { name: 'DeepSeek', keyName: 'DeepSeek Key', keyHint: 'sk-…' },
  anthropic: { name: 'Claude', keyName: 'Anthropic Key', keyHint: 'sk-ant-…' },
};

export const providerOf = (model: string): Provider => (model.startsWith('claude') ? 'anthropic' : 'deepseek');

export interface ModelOption { id: string; name: string; note: string; /** Its provider's default. */ isDefault: boolean }
export const MODELS: readonly ModelOption[] = [
  { id: 'deepseek-flash', name: 'deepseek-flash', note: '快、便宜', isDefault: true },
  { id: 'deepseek-v4-pro', name: 'deepseek-v4-pro', note: '更强，更贵', isDefault: false },
  { id: 'claude-sonnet-5-6', name: 'Claude Sonnet 5.6', note: '又快又强', isDefault: true },
  { id: 'claude-opus-5-6', name: 'Claude Opus 5.6', note: '最强，最贵', isDefault: false },
  { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5', note: '最快、最便宜', isDefault: false },
];
export const defaultModel = (who: Provider) => MODELS.find((m) => m.isDefault && providerOf(m.id) === who)!.id;
