// Who answers: DEEPSEEK, or MOCK when the backend runs the scripted model (sandbox: AgentState.model === 'mock').
import { createContext, useContext } from 'react';

export const ModelContext = createContext('');

export function Who() {
  const mock = useContext(ModelContext) === 'mock';
  return <span className="pk-who"><i className={mock ? 'pk-dot' : 'pk-dot pk-dot--api'} />{mock ? 'MOCK' : 'DEEPSEEK'}</span>;
}
