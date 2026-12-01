//! ClientApi：UI 与外壳之间唯一的接缝。
//!
//! 这个接口是规格约束的落点，不是实现细节：
//! - 没有「发送」以外的写入口，也没有已读回执、撤回、删除对端的入口（C-MSG-4、C-MSG-5、B6、B7）。
//! - 读路径返回 [`Startup`] / [`Conversation`] / [`Message`]，写路径返回 `ClientApiFailure`，
//!   所以「需要真实节点」与「成功」在类型上不可能混淆。

import type {
  ClientApiFailure,
  CoinBalance,
  Contact,
  ContactExchange,
  Conversation,
  Message,
  Startup,
} from './types';

/** UI 需要的全部后端能力。 */
export interface ClientApi {
  /** 角色、能力与版本。角色由外壳从配置文件读取，UI 只显示。 */
  startup(): Promise<Startup>;

  /** 会话列表。空数组是合法结果，界面显示空状态而不是占位数据。 */
  conversations(): Promise<readonly Conversation[]>;

  /** 一个会话的消息，按时间升序。 */
  messages(conversationId: string): Promise<readonly Message[]>;

  /** 发一条消息。真实节点接线之前一律返回 `node-not-wired`。 */
  sendMessage(conversationId: string, body: string): Promise<Message>;

  /** 保存一个换来的公钥。真实节点接线之前一律返回 `node-not-wired`。 */
  addContact(exchange: ContactExchange): Promise<Contact>;

  /** Coin 余额。真实节点接线之前一律返回 `node-not-wired`，不显示编造的数字。 */
  coinBalance(): Promise<CoinBalance>;
}

/** 判断一次调用是否失败，并收窄成 `ClientApiFailure`。 */
export function isFailure(value: unknown): value is ClientApiFailure {
  return typeof value === 'object' && value !== null && 'kind' in value && 'operation' in value;
}

export type { ClientApiFailure } from './types';
