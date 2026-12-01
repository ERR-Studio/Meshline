// SPDX-License-Identifier: GPL-3.0-or-later
//! 本端状态库的锁：界面什么时候该问口令、口令交给谁，以及「文件变了」为什么不是再问一次。
//!
//! 两条纪律写在这里，而不是散在组件里：
//! - 只有节点说「锁着」（`vault-locked`）或「文件变了」（`vault-tampered`）才进解锁屏。机器上有可用的
//!   系统密钥库时节点自己就把库打开了，界面看不到这一屏。
//! - 口令在这条路径上只活一次：作为参数交给 `unlock`，之后不留副本——不进 store、不进
//!   `localStorage`、不进日志、不进错误文案。

import { reactive } from 'vue';

import type { ClientApi } from '../api/client';
import { failureOf, required } from '../api/errors';
import type { ClientApiFailure, Startup } from '../api/types';

export interface VaultState {
  /** 让界面停在解锁屏的那条失败；`null` 表示这件事不存在。 */
  lock: ClientApiFailure | null;
  /**
   * 这次口令会**建**一份状态库（升级上来的目录还没有 `vault.toml`）。
   *
   * 这种目录里，口令是设出来的而不是验出来的：界面要让人输两遍，打错一个字母就把历史锁死了。
   */
  setup: boolean;
}

/** 解锁屏唯一的输入：节点最后给出的那条失败，以及它是不是第一次设口令。 */
export const vault = reactive<VaultState>({ lock: null, setup: false });

/** 这两类失败都是「本端状态库要人开门」，但开门只对其中一类有用。 */
export function isVaultKind(kind: string): boolean {
  return kind === 'vault-locked' || kind === 'vault-tampered';
}

/**
 * 把启动快照里记下的那条失败接过来：是不是锁、以及这次是不是第一次设口令。
 *
 * 节点起不来时快照仍然带着失败的类别（`failureKind`），所以界面按类别分支就够了，不去解析那段文案。
 */
export function noteStartup(startup: Startup): void {
  const kind = startup.node.failureKind;
  if (kind === undefined || !isVaultKind(kind)) {
    vault.lock = null;
    vault.setup = false;
    return;
  }
  vault.lock = {
    kind,
    operation: 'startup',
    detail: startup.node.failure ?? '节点没有说明这条失败的原因',
  };
  vault.setup = kind === 'vault-locked' && startup.node.vaultSetup === true;
}

/**
 * 把一次口令交给节点的 `unlock`。成功返回 `null`，失败返回那条失败并让界面继续停在这一屏。
 *
 * 口令不在这里留任何副本：参数用完即弃，返回的失败值里只有节点给的说明。口令错了（`vault-locked`）
 * 可以重输；文件变了（`vault-tampered`）不行，界面按类别说清楚。
 */
export async function unlockWith(
  client: ClientApi,
  passphrase: string,
): Promise<ClientApiFailure | null> {
  try {
    await required(client.unlock, 'unlock').call(client, passphrase);
    vault.lock = null;
    return null;
  } catch (cause) {
    const failure = failureOf('unlock', cause);
    vault.lock = failure;
    return failure;
  }
}
