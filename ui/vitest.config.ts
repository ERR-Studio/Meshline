// SPDX-License-Identifier: GPL-3.0-or-later
import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vitest/config';

// 单元测试覆盖纯逻辑、组件树的结构性约束，以及 Channel 视图的渲染结果（jsdom）。
export default defineConfig({
  plugins: [vue()],
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});
