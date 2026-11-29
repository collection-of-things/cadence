import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  base: './',
  plugins: [react()],
  // portless injects PORT; fall back to a port of its own when run directly.
  server: { port: Number(process.env.PORT) || 5183, strictPort: true },
});
