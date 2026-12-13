// Who answers: DEEPSEEK or CLAUDE, or MOCK when the backend runs the scripted model (sandbox: AgentState.model === 'mock').
import { createContext, useContext } from 'react';
import { PROVIDERS, providerOf } from '../../lib/models';

export const ModelContext = createContext('');

export function Who() {
  const model = useContext(ModelContext), mock = model === 'mock';
  return <span className="pk-who"><i className={mock ? 'pk-dot' : 'pk-dot pk-dot--api'} />{mock ? 'MOCK' : PROVIDERS[providerOf(model)].name.toUpperCase()}</span>;
}
