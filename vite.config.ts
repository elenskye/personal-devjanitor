/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { readFileSync } from 'node:fs';

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8')) as { version: string };

// Port 1420 is fixed: tauri.conf.json devUrl points here (strictPort so a busy port fails instead of moving).
export default defineConfig({
  plugins: [react()],
  // Only the mock reads it (real/sandbox get the version from Rust); package.json is one of the three places the version lives.
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**', '**/design/**', '**/crates/**'] } },
  preview: { port: 1420, strictPort: true },
  // WebView2 is evergreen Chromium; no need to transpile for old engines.
  // assetsInlineLimit 0: fonts stay files, so a strict CSP (font-src 'self') never meets a data: URL.
  build: { target: 'es2022', outDir: 'dist', emptyOutDir: true, assetsInlineLimit: 0 },
  test: { environment: 'jsdom', include: ['src/**/*.test.{ts,tsx}'], setupFiles: ['src/test-setup.ts'], css: false },
});
