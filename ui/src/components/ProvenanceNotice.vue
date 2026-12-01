<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed } from 'vue';

import { session } from '../state/session';

// 只有三种来源，界面各说各的，绝不把样本当实时数据：
// - `stand-in`：整个后端是替身样本，横幅说出它的名字；
// - `unavailable`：节点没起来，横幅给出起不来的原因；
// - `node`：背后是真节点，这里**没有**横幅。仍在替身上的那一小段（Coin 余额）在设置页里按名字列出。
const provenance = computed(() => session.startup?.provenance ?? null);
const standIns = computed(() => session.startup?.standIns ?? []);
const failure = computed(() => session.startup?.node.failure ?? null);
</script>

<template>
  <div v-if="provenance === 'stand-in'" class="banner banner--flush">
    <div>
      <strong>替身实现 {{ standIns[0] ?? 'StandInClientApi' }}</strong>
      <p class="empty__hint">
        这里的数据是替身实现的只读样本，不是真实网络数据。发送消息、加好友、读余额都会明确返回「节点未接线」。
      </p>
    </div>
  </div>
  <div v-else-if="provenance === 'unavailable'" class="banner banner--flush">
    <div>
      <strong>节点没有启动</strong>
      <p class="empty__hint">{{ failure ?? '原因没有写下来，见设置页。' }}</p>
    </div>
  </div>
</template>
