import { createApp } from 'vue';
import { isTauri } from '@tauri-apps/api/core';

import App from './App.vue';
import ShellMissing from './components/ShellMissing.vue';
import { createTauriClient } from './api/tauriClient';
import { attach, boot } from './state/session';
import './styles/index.css';

// 只有 Tauri 外壳里才有 ClientApi。浏览器里没有后端，界面如实说清楚，不摆一个假的聊天列表。
if (isTauri()) {
  attach(createTauriClient());
  createApp(App).mount('#app');
  void boot();
} else {
  createApp(ShellMissing).mount('#app');
}
