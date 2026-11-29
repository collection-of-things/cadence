import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  base: './',
  plugins: [react()],
  build: {
    rolldownOptions: {
      input: {
        main: 'index.html',
        demo: 'demo.html',
      },
    },
  },
  // portless injects PORT; fall back to a port of its own when run directly.
  // Bind IPv4 loopback: Node resolves localhost to ::1 first, which leaves the
  // server unreachable for browsers that try 127.0.0.1.
  server: { host: '127.0.0.1', port: Number(process.env.PORT) || 5183, strictPort: true },
});
