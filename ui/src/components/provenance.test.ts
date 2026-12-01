// SPDX-License-Identifier: GPL-3.0-or-later
// @vitest-environment jsdom
//
// 来源横幅的三条性质：真节点时**没有**横幅；替身时横幅说出替身的名字；节点没起来时横幅给出原因。
// 这三种状态之间没有第四种，界面不存在「样本数据配一个看起来像实时」的组合。

import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it } from 'vitest';

import type { Startup } from '../api/types';
import { session } from '../state/session';
import ProvenanceNotice from './ProvenanceNotice.vue';

function startup(overrides: Partial<Startup>): Startup {
  return {
    role: {
      roles: ['client'],
      publicAddress: null,
      profileName: null,
      source: '/tmp/config.toml',
      origin: 'file',
    },
    capabilities: ['messaging'],
    nodeVersion: '0.0.0',
    provenance: 'node',
    node: { running: true, identity: 'MHL1-AAAA', nodeId: 'ab' },
    standIns: ['IncentiveClientStandIn'],
    ...overrides,
  };
}

beforeEach(() => {
  session.startup = null;
});

describe('来源横幅', () => {
  it('真节点时没有任何横幅', () => {
    session.startup = startup({});
    const wrapper = mount(ProvenanceNotice);
    expect(wrapper.findAll('.banner')).toHaveLength(0);
    expect(wrapper.text()).not.toContain('替身');
  });

  it('替身后端时横幅说出替身的名字', () => {
    session.startup = startup({
      provenance: 'stand-in',
      node: { running: false, failure: '替身不启动节点' },
      standIns: ['StandInClientApi'],
    });
    const wrapper = mount(ProvenanceNotice);
    expect(wrapper.text()).toContain('StandInClientApi');
    expect(wrapper.text()).toContain('不是真实网络数据');
  });

  it('节点没起来时横幅给出节点自己的原因', () => {
    session.startup = startup({
      provenance: 'unavailable',
      node: { running: false, failure: 'keystore is missing (run init-keystore)' },
    });
    const wrapper = mount(ProvenanceNotice);
    expect(wrapper.text()).toContain('节点没有启动');
    expect(wrapper.text()).toContain('init-keystore');
  });
});
