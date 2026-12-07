import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './vendor/peck/tokens.css';
import './vendor/peck/components/bundle.css';
import './styles/fonts.css';
import './styles/dj.css';
import { App } from './App';

createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>);
