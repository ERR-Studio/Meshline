<script setup lang="ts">
import { computed, onMounted } from 'vue';

import FailureBanner from '../components/FailureBanner.vue';
import PaneHeader from '../components/PaneHeader.vue';
import { ROLE_HINT, ROLE_LABEL, roleSummary } from '../domain/labels';
import { loadBalance, session } from '../state/session';

const startup = computed(() => session.startup);
const role = computed(() => startup.value?.role ?? null);

onMounted(() => {
  void loadBalance();
});
</script>

<template>
  <PaneHeader title="设置" subtitle="角色只由配置文件决定，没有命令行开关（C-ROLE-3）" />
  <div class="scroll">
    <div class="card">
      <h3>角色</h3>
      <p class="empty__hint">
        同一份二进制具备全部能力；角色只决定启用哪些职责。这份界面不会自行推断角色，只显示外壳读到的值。
      </p>
      <dl class="kv">
        <dt>当前角色</dt>
        <dd>{{ role ? roleSummary(role.roles) : '—' }}</dd>
        <dt>来源</dt>
        <dd class="mono">{{ role?.source }}</dd>
        <dt>来源方式</dt>
        <dd>{{ role?.origin === 'file' ? '配置文件' : '普通用户设备的默认值' }}</dd>
        <dt>配置名</dt>
        <dd>{{ role?.profileName ?? '未命名' }}</dd>
        <dt>公网地址</dt>
        <dd class="mono">{{ role?.publicAddress ?? '未配置（客户端角色）' }}</dd>
        <dt>编译进来的能力</dt>
        <dd>{{ startup?.capabilities.length ?? 0 }} 项：{{ startup?.capabilities.join('、') }}</dd>
      </dl>
      <ul class="role-list">
        <li v-for="name in role?.roles ?? []" :key="name" class="chip" :title="ROLE_HINT[name]">
          {{ ROLE_LABEL[name] }}
        </li>
      </ul>
    </div>

    <div class="card">
      <h3>Coin 余额</h3>
      <p v-if="session.balance" class="value mono">
        {{ session.balance.amount }} {{ session.balance.unit }}
      </p>
      <p v-else class="empty__hint">
        余额由激励链提供。真实节点接线之前这里不显示数字——替身实现不会编一个余额出来。
      </p>
      <FailureBanner :failure="session.balanceFailure" title="读不到余额" />
    </div>

    <div class="card">
      <h3>版本</h3>
      <dl class="kv">
        <dt>节点版本</dt>
        <dd class="mono">{{ startup?.nodeVersion }}</dd>
        <dt>数据来源</dt>
        <dd class="mono">{{ startup?.provenance }}</dd>
      </dl>
    </div>
  </div>
</template>
