// SPDX-License-Identifier: GPL-3.0-or-later
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

// 产物完全离线可用：不引入远程字体、CDN 脚本或任何网络请求。
export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  build: {
    target: 'es2022',
    sourcemap: false,
    assetsInlineLimit: 0,
    reportCompressedSize: true,
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
