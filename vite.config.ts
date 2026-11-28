import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

// Tauri expects a fixed port; the same dev server is used for browser-only UI work
// (the UI falls back to a mock backend when it is not running inside Tauri).
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**'] },
  },
  build: { target: 'safari16', chunkSizeWarningLimit: 1500 },
  // The website has its own tests, run by bun.
  test: { include: ['src/**/*.test.ts'] },
});
