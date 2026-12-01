<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import type { MessageState } from '../api/types';
import { MESSAGE_STATE_HINT, MESSAGE_STATE_LABEL } from '../domain/labels';

defineProps<{ state: MessageState }>();
</script>

<template>
  <span class="state" :class="`state--${state}`" :title="MESSAGE_STATE_HINT[state]">
    {{ MESSAGE_STATE_LABEL[state] }}
  </span>
</template>
