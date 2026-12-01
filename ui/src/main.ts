// SPDX-License-Identifier: GPL-3.0-or-later
import { createApp } from 'vue';
import { isTauri } from '@tauri-apps/api/core';

import App from './App.vue';
import ShellMissing from './components/ShellMissing.vue';
import { createTauriClient } from './api/tauriClient';
import { attach, boot, subscribeIncoming } from './state/session';
import './styles/index.css';

// 只有 Tauri 外壳里才有 ClientApi。浏览器里没有后端，界面如实说清楚，不摆一个假的聊天列表。
if (isTauri()) {
  attach(createTauriClient());
  createApp(App).mount('#app');
  void boot();
  // 收到的消息由节点推来（`meshline://message`），这里只订阅，不轮询。
  void subscribeIncoming();
} else {
  createApp(ShellMissing).mount('#app');
}
