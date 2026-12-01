<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { ClientApiFailure } from '../api/types';

defineProps<{ title: string; failure: ClientApiFailure }>();
</script>

<template>
  <div class="centered">
    <div class="card" style="max-width: 600px">
      <h3>{{ title }}</h3>
      <dl class="kv">
        <dt>操作</dt>
        <dd class="mono">{{ failure.operation }}</dd>
        <dt>失败类别</dt>
        <dd class="mono">{{ failure.kind }}</dd>
      </dl>
      <p class="empty__hint">{{ failure.detail }}</p>
      <p class="empty__hint">
        角色只来自配置文件（<span class="mono">MESHLINE_CONFIG</span> 或平台默认路径）。读不出来时界面不会退回一个猜出来的角色。
      </p>
    </div>
  </div>
</template>
