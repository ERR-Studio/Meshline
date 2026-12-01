<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { computed } from 'vue';

import { ROLE_HINT, ROLE_LABEL, roleSummary } from '../domain/labels';
import { session } from '../state/session';

const role = computed(() => session.startup?.role ?? null);
</script>

<template>
  <div v-if="role" class="role-badge">
    <div class="role-badge__head">
      <span>当前角色</span>
      <span class="mono">{{ role.profileName ?? (role.origin === 'file' ? '来自配置文件' : '默认值') }}</span>
    </div>
    <p class="role-badge__value">{{ roleSummary(role.roles) }}</p>
    <ul class="role-list">
      <li v-for="name in role.roles" :key="name" class="chip" :title="ROLE_HINT[name]">
        {{ ROLE_LABEL[name] }}
      </li>
    </ul>
    <p class="role-badge__source mono" :title="role.source">{{ role.source }}</p>
  </div>
</template>
