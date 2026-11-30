import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// The server (`scripts/dev.sh`, or PORT=… cargo run) serves the built app
// itself; `npm run dev` is only for working on the pages, with the server's
// own paths passed on to it. Its forms check the Origin, so it's set to the
// server's here.
const server = process.env.HASTECLIP_SERVER ?? 'http://127.0.0.1:8080'
const passOn = { target: server, headers: { origin: server } }

export default defineConfig({
  plugins: [react()],
  build: { outDir: 'dist', assetsDir: 'assets', sourcemap: false },
  server: {
    proxy: {
      '/api': passOn,
      '/static': passOn,
      '/authorize': passOn,
      '/login/email': passOn,
      '/oauth': passOn,
    },
  },
})
