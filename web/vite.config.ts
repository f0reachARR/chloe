import { fileURLToPath } from 'node:url';

import { tanstackRouter } from '@tanstack/router-plugin/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';
import { VitePWA } from 'vite-plugin-pwa';

import { appPaths } from './src/app/paths';

// 開発では Vite が画面を出し、ゲートウェイのパス (`/api` など) をゲートウェイへ中継する。ゲートウェイの `[api] public_url` を
// Vite の URL (http://localhost:5173) にすると、GitHub のログインのコールバックも Vite を通って届き、
// cookie と Origin の確認もそのまま働く。
const gateway = process.env.CHLOE_API ?? 'http://127.0.0.1:8080';

export default defineConfig({
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  plugins: [
    // ルートは src/routes のファイルから作る (routeTree.gen.ts)。react() より前に置く。
    tanstackRouter({ target: 'react', autoCodeSplitting: true }),
    react(),
    // ゲートウェイが画面の index.html を返すパスの一覧。ほかの知らないパスには 404 を返す。
    {
      name: 'chloe-app-paths',
      apply: 'build',
      generateBundle() {
        this.emitFile({
          type: 'asset',
          fileName: 'app-paths.json',
          source: `${JSON.stringify(appPaths)}\n`,
        });
      },
    },
    VitePWA({
      // あとでプッシュ通知を足せるよう、Service Worker は自分で書く (src/sw.ts)。
      strategies: 'injectManifest',
      srcDir: 'src',
      filename: 'sw.ts',
      registerType: 'autoUpdate',
      injectRegister: false,
      manifest: {
        name: 'chloe',
        short_name: 'chloe',
        description: 'Answer your agents and watch your workspaces',
        start_url: '/',
        scope: '/',
        display: 'standalone',
        background_color: '#ffffff',
        theme_color: '#0ca678',
        icons: [
          { src: '/icons/icon-192.png', sizes: '192x192', type: 'image/png' },
          { src: '/icons/icon-512.png', sizes: '512x512', type: 'image/png' },
          {
            src: '/icons/maskable-512.png',
            sizes: '512x512',
            type: 'image/png',
            purpose: 'maskable',
          },
        ],
      },
      injectManifest: {
        globPatterns: ['**/*.{js,css,html,svg,png,woff2}'],
      },
    }),
  ],
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    css: false,
  },
  server: {
    // ゲートウェイが答えるパス (web/src/sw.ts の denylist と同じ)。MCP の `/mcp` と、OAuth の
    // `/oauth` (チャット AI がブラウザーを送る `/oauth/authorize` を含む) と `/.well-known` も中継する。
    proxy: {
      '/api': { target: gateway },
      '/mcp': { target: gateway },
      '/oauth': { target: gateway },
      '/.well-known': { target: gateway },
    },
  },
});
