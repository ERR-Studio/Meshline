<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { ClientApiFailure } from '../api/types';

const props = defineProps<{ failure: ClientApiFailure | null; title?: string }>();
</script>

<template>
  <div v-if="props.failure" class="banner banner--failure banner--inline" role="alert">
    <div>
      <strong>{{ props.title ?? '调用被拒绝' }}</strong>
      <span class="mono">{{ props.failure.operation }} · {{ props.failure.kind }}</span>
      <p class="empty__hint">{{ props.failure.detail }}</p>
    </div>
  </div>
</template>
