<script setup lang="ts">
import { ref } from 'vue';

import type { ClientApiFailure, Contact } from '../api/types';
import FailureBanner from '../components/FailureBanner.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { addContact } from '../state/session';

const mode = ref<'qr' | 'short-code'>('qr');
const code = ref('');
const failure = ref<ClientApiFailure | null>(null);
const saved = ref<Contact | null>(null);

async function submit(): Promise<void> {
  failure.value = null;
  saved.value = null;
  const value = code.value.trim();
  if (value.length === 0) {
    return;
  }
  const result = await addContact({ mode: mode.value, value });
  if ('kind' in result) {
    failure.value = result;
    return;
  }
  saved.value = result;
}
</script>

<template>
  <PaneHeader title="加联系人" subtitle="联系人只保存在本端，交换过程在线下完成（C-ID-1、C-ID-2）" />
  <div class="scroll">
    <div class="card">
      <h3>交换公钥</h3>
      <p class="empty__hint">
        规格只允许两种方式：扫描二维码，或输入短码。没有在线搜索、推荐或中心目录。
      </p>
      <div class="tabs">
        <button class="ghost" :aria-current="mode === 'qr'" @click="mode = 'qr'">扫描二维码</button>
        <button class="ghost" :aria-current="mode === 'short-code'" @click="mode = 'short-code'">
          短码
        </button>
      </div>

      <template v-if="mode === 'qr'">
        <div class="qr-slot">
          二维码占位<br />
          真实二维码要等节点提供身份公钥与相机权限，本期不生成假码。
        </div>
      </template>

      <form v-else class="field" @submit.prevent="submit">
        <label for="short-code">对方的短码</label>
        <input id="short-code" v-model="code" class="mono" autocomplete="off" spellcheck="false" />
        <button class="primary" type="submit" :disabled="code.trim().length === 0">确认公钥</button>
      </form>

      <FailureBanner :failure="failure" title="加好友没有完成" />
      <p v-if="saved" class="empty__hint">已保存联系人 {{ saved.label }}（{{ saved.fingerprint }}）。</p>
    </div>
  </div>
</template>
