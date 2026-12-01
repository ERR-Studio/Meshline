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
  MessageGapEvent,
  MessageStateEvent,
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

  /** 保存一个换来的公钥。 */
  addContact(exchange: ContactExchange): Promise<Contact>;

  /** 本端的联系人卡片：显示出来，对端拿它加你。 */
  contactCard(): Promise<string>;

  /** Coin 余额。链客户端接通之前返回 `stand-in`，并在 `standIn` 里指名替身。 */
  coinBalance(): Promise<CoinBalance>;

  /**
   * 订阅节点推过来的消息。返回退订函数。
   *
   * 这是「收到的消息不用刷新就出现」的唯一通道：节点收到就推，UI 不轮询。外壳没有这条通道时
   * 实现可省略，但真实节点后端一定提供它。
   */
  onIncomingMessage?(handler: (message: Message) => void): Promise<() => void>;

  /**
   * 订阅本端消息的状态推进（例如接收方的确认把它推到「已投递」）。返回退订函数。
   *
   * 和收到的消息一样是推送，不轮询：状态推进是节点的第三个外部事件之外唯一能改状态的东西。
   */
  onMessageState?(handler: (event: MessageStateEvent) => void): Promise<() => void>;

  /**
   * 订阅「推送被丢掉」的通知。这不是一条消息：它说明本端记录可能缺内容，界面要如实显示。
   */
  onMessageGap?(handler: (event: MessageGapEvent) => void): Promise<() => void>;
}

/** 判断一次调用是否失败，并收窄成 `ClientApiFailure`。 */
export function isFailure(value: unknown): value is ClientApiFailure {
  return typeof value === 'object' && value !== null && 'kind' in value && 'operation' in value;
}

export type { ClientApiFailure } from './types';
