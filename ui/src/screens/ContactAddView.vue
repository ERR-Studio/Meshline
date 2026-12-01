<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<script setup lang="ts">
import { onMounted, ref } from 'vue';

import type { ClientApiFailure, Contact } from '../api/types';
import FailureBanner from '../components/FailureBanner.vue';
import NewSessionForm from '../components/NewSessionForm.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { addContact, loadContactCard, session } from '../state/session';

// 规格只允许两种交换方式：扫码，或短码（C-ID-2）。两种方式交换的是**同一段文本**——节点签发的
// 联系人卡片。二维码把这段文本画成图案，短码是它的另一种编码。摄像头与短码派生还没接线，所以这里
// 先把这段文本本身摆出来：左边是你的，右边让你粘对方的。没有在线搜索、推荐或中心目录。

const pasted = ref('');
const failure = ref<ClientApiFailure | null>(null);
const saved = ref<Contact | null>(null);
const copied = ref(false);

onMounted(() => {
  void loadContactCard();
});

async function submit(): Promise<void> {
  failure.value = null;
  saved.value = null;
  const value = pasted.value.trim();
  if (value.length === 0) {
    return;
  }
  // 两种方式的载荷相同，节点按同一段文本校验；这里用扫码那一档，因为粘贴的就是二维码的内容。
  const result = await addContact({ mode: 'qr', value });
  if ('kind' in result) {
    failure.value = result;
    return;
  }
  saved.value = result;
  pasted.value = '';
}

async function copyCard(): Promise<void> {
  if (session.contactCard === null) {
    return;
  }
  try {
    await navigator.clipboard.writeText(session.contactCard);
    copied.value = true;
  } catch {
    // 剪贴板没有权限时卡片本身就显示在下面，选中复制是同一件事。
    copied.value = false;
  }
}
</script>

<template>
  <PaneHeader title="加联系人" subtitle="联系人只保存在本端，交换过程在线下完成（C-ID-1、C-ID-2）" />
  <div class="scroll">
    <div class="card">
      <h3>我的联系人卡片</h3>
      <p class="empty__hint">
        这段文本由本机节点签发：联系人邀请、通道端点与设备授权。把它当面交给对方（二维码或短码携带的
        就是同一段文本）。
      </p>
      <textarea
        class="mono card__text"
        readonly
        rows="6"
        :value="session.contactCard ?? '正在向节点索取…'"
        aria-label="我的联系人卡片"
      ></textarea>
      <button class="ghost" type="button" :disabled="session.contactCard === null" @click="copyCard">
        {{ copied ? '已复制' : '复制' }}
      </button>
      <FailureBanner :failure="session.contactCardFailure" title="拿不到联系人卡片" />
    </div>

    <div class="card">
      <h3>加入一个联系人</h3>
      <p class="empty__hint">
        二维码与短码携带的是同一段联系人卡片文本，两种方式的派生都还没在本期接线，所以这里直接收这段文本。
        贴错或贴不全时节点会拒绝，并说明哪里不对。
      </p>
      <form class="field" @submit.prevent="submit">
        <label for="contact-card">对方的联系人卡片</label>
        <textarea
          id="contact-card"
          v-model="pasted"
          class="mono card__text"
          rows="6"
          autocomplete="off"
          spellcheck="false"
        ></textarea>
        <button class="primary" type="submit" :disabled="pasted.trim().length === 0">保存联系人</button>
      </form>

      <FailureBanner :failure="failure" title="加好友没有完成" />
      <p v-if="saved" class="empty__hint">已保存联系人 {{ saved.label }}（{{ saved.fingerprint }}）。</p>
    </div>

    <NewSessionForm />
  </div>
</template>
