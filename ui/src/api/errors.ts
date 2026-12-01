// SPDX-License-Identifier: GPL-3.0-or-later
//! 失败值的封装。UI 只按 `kind` 分支，不去解析后端文案。

import type { ClientApiErrorKind, ClientApiFailure } from './types';

const KIND_DETAIL: Record<ClientApiErrorKind, string> = {
  'node-not-wired': '这件事需要真实节点，当前外壳里的客户端是明确标注的替身实现',
  'node-unavailable': '节点没有起来：原因见上方，界面不会显示空列表代替它',
  'vault-locked': '本端状态库锁着：这台机器没有可用的系统密钥库，需要一次口令才能打开',
  'vault-tampered':
    '本端状态的密文没能通过校验：文件被改过、被截断，或不是这把钥匙写的。重输口令打不开它',
  'stand-in': '这条路径上仍然是一个有名字的替身实现，不提供真实数值',
  'internal': '外壳内部的一次失败，原因见详情',
  'shell-unavailable': '界面没有运行在 Tauri 外壳里，取不到任何后端',
  'not-found': '所要的会话或消息不在当前数据里',
  'config-invalid': '角色配置文件读不出来，或写的内容不合法',
  'invalid-request': '调用参数不合法',
};

/** 一次 ClientApi 调用的失败，保留 kind 与操作名，便于界面给出确定文案。 */
export class ClientApiFailureError extends Error {
  readonly failure: ClientApiFailure;

  constructor(failure: ClientApiFailure) {
    super(`${failure.operation}: ${failure.detail}`);
    this.name = 'ClientApiFailureError';
    this.failure = failure;
  }
}

/** 把 `invoke` 抛出的任意值收成受检的失败值。无法识别的异常按「没接上节点」处理，不当作成功。 */
export function normalizeFailure(operation: string, cause: unknown): ClientApiFailure {
  if (typeof cause === 'object' && cause !== null) {
    const kind = (cause as { kind?: unknown }).kind;
    if (typeof kind === 'string' && kind in KIND_DETAIL) {
      const detail = (cause as { detail?: unknown }).detail;
      const standIn = (cause as { standIn?: unknown }).standIn;
      return {
        kind: kind as ClientApiErrorKind,
        operation,
        detail: typeof detail === 'string' ? detail : KIND_DETAIL[kind as ClientApiErrorKind],
        ...(typeof standIn === 'string' ? { standIn } : {}),
      };
    }
  }
  return {
    kind: 'node-not-wired',
    operation,
    detail: typeof cause === 'string' ? cause : KIND_DETAIL['node-not-wired'],
  };
}

/** 失败值的用户可读文案。 */
export function describeFailure(failure: ClientApiFailure): string {
  return failure.detail;
}

/** 这条路径在这个后端上不存在：抛成受检的失败值，而不是假装成功。 */
export function notWired(operation: string): ClientApiFailureError {
  return new ClientApiFailureError({
    kind: 'node-not-wired',
    operation,
    detail: KIND_DETAIL['node-not-wired'],
  });
}

/** 取出后端的一个可选能力；没有就是「这条路径需要真实节点」，不是静默跳过。 */
export function required<T>(method: T | undefined, operation: string): T {
  if (method === undefined) {
    throw notWired(operation);
  }
  return method;
}

/** 把任意异常收成失败值。 */
export function failureOf(operation: string, cause: unknown): ClientApiFailure {
  return cause instanceof ClientApiFailureError ? cause.failure : normalizeFailure(operation, cause);
}
