import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // 与 tauri.conf.json 的 devUrl 一致。端口被占用时直接报错，不换到别的端口。
  server: { host: 'localhost', port: 1420, strictPort: true },
  // 机器繁忙时也要能跑完，正常情况下用不了这么久。
  test: { environment: 'jsdom', setupFiles: './src/test/setup.ts', testTimeout: 30_000 },
})
