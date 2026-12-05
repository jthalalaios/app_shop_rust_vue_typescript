import { fileURLToPath, URL } from 'node:url'
import { defineConfig, loadEnv } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '')
  const hmrPort = Number(env.VITE_HMR_CLIENT_PORT) || undefined

  return {
    plugins: [vue()],
    resolve: {
      alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
    },
    server: {
      // Same-origin in development too: /api goes to the gateway (nginx in docker compose)
      proxy: {
        // ws: the live chat / support WebSocket (/api/v1/ws) goes through the same proxy
        '/api': { target: env.API_PROXY_TARGET || 'http://localhost:8080', changeOrigin: false, ws: true },
      },
      hmr: hmrPort ? { clientPort: hmrPort } : undefined,
    },
    build: {
      target: 'es2022',
      sourcemap: false,
    },
  }
})
