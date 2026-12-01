<script setup lang="ts">
import { computed } from 'vue';

import { session } from '../state/session';

const standIn = computed(() => session.startup?.provenance === 'stand-in');
</script>

<template>
  <div v-if="standIn" class="banner banner--flush">
    <div>
      <strong>替身实现 StandInClientApi</strong>
      <p class="empty__hint">
        这里的数据是替身实现的只读样本，不是真实网络数据。发送消息、加好友、读余额都会明确返回「节点未接线」。
      </p>
    </div>
  </div>
</template>
