// SPDX-License-Identifier: GPL-3.0-or-later
//! 真实 OS 绑定欠账清单（规格「传输层」：本地链路要接入蓝牙、Wi-Fi Direct 与 LoRa）。
//!
//! 本 PR 只到模拟器：[`crate::sim`] 是 CI 用的确定性测试传输。真实绑定要做的事逐条写在这里，
//! 由特性开关决定是否编译对应驱动模块；未接线时通道返回的错误指向本文件里的那一条欠账。
//!
//! 三条链路在三个平台上的调用面：
//!
//! | 链路 | Android | iOS | Windows |
//! | --- | --- | --- | --- |
//! | 蓝牙 | `BluetoothGatt` + `BluetoothLeAdvertiser` | `CoreBluetooth`（`CBPeripheralManager` / `CBCentralManager`） | WinRT `Windows.Devices.Bluetooth.GenericAttributeProfile` |
//! | Wi-Fi Direct | `WifiP2pManager`（`discoverPeers` / `connect` / `requestNetwork`） | `MultipeerConnectivity`（`MCNearbyServiceAdvertiser`） | WinRT `Windows.Devices.WiFiDirect` |
//! | LoRa | USB/串口 `SX126x` 驱动（AT 或 SPI） | 外接 `SX126x`（`ExternalAccessory`） | 串口 `SX126x`（`SerialDevice`） |

/// 一条链路还没接上的原因。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PendingBinding {
    /// 该链路在 Android 上要调用的 API。
    pub android: &'static str,
    /// 该链路在 iOS 上要调用的 API。
    pub ios: &'static str,
    /// 该链路在 Windows 上要调用的 API。
    pub windows: &'static str,
    /// 接上它需要的后续工作。
    pub next_step: &'static str,
}

/// 蓝牙驱动（特性 `bluetooth`）。
#[cfg(feature = "bluetooth")]
pub mod bluetooth {
    /// 打开一个蓝牙 LE 通道。
    ///
    /// # Errors
    ///
    /// 绑定尚未实现，总是返回 `Unavailable` 并指向欠账清单。
    pub fn open() -> Result<(), &'static str> {
        Err(super::pending(crate::LinkKind::Bluetooth).next_step)
    }
}

/// Wi-Fi Direct 驱动（特性 `wifi-direct`）。
#[cfg(feature = "wifi-direct")]
pub mod wifi_direct {
    /// 打开一个 Wi-Fi Direct 组。
    ///
    /// # Errors
    ///
    /// 绑定尚未实现，总是返回 `Unavailable` 并指向欠账清单。
    pub fn open() -> Result<(), &'static str> {
        Err(super::pending(crate::LinkKind::WifiDirect).next_step)
    }
}

/// LoRa 驱动（特性 `lora`）。
#[cfg(feature = "lora")]
pub mod lora {
    /// 打开一个 LoRa 收发器。
    ///
    /// # Errors
    ///
    /// 绑定尚未实现，总是返回 `Unavailable` 并指向欠账清单。
    pub fn open() -> Result<(), &'static str> {
        Err(super::pending(crate::LinkKind::Lora).next_step)
    }
}

const BLUETOOTH: PendingBinding = PendingBinding {
    android: "android.bluetooth.BluetoothGatt / BluetoothLeAdvertiser",
    ios: "CoreBluetooth CBPeripheralManager / CBCentralManager",
    windows: "Windows.Devices.Bluetooth.GenericAttributeProfile",
    next_step: "follow-up: BLE GATT driver (Android BluetoothGatt, iOS CoreBluetooth, WinRT GATT)",
};

const WIFI_DIRECT: PendingBinding = PendingBinding {
    android: "android.net.wifi.p2p.WifiP2pManager",
    ios: "MultipeerConnectivity MCNearbyServiceAdvertiser",
    windows: "Windows.Devices.WiFiDirect.WiFiDirectAdvertisementPublisher",
    next_step: "follow-up: Wi-Fi Direct driver (Android WifiP2pManager, iOS MultipeerConnectivity, WinRT WiFiDirect)",
};

const LORA: PendingBinding = PendingBinding {
    android: "SX126x over USB-serial (CDC-ACM)",
    ios: "SX126x over ExternalAccessory",
    windows: "SX126x over SerialDevice",
    next_step: "follow-up: SX126x serial driver per platform (Android USB serial, iOS ExternalAccessory, WinRT SerialDevice)",
};

/// 该链路待接的平台 API。
#[must_use]
pub const fn pending(kind: crate::LinkKind) -> &'static PendingBinding {
    match kind {
        crate::LinkKind::Bluetooth => &BLUETOOTH,
        crate::LinkKind::WifiDirect => &WIFI_DIRECT,
        crate::LinkKind::Lora => &LORA,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LinkKind;

    #[test]
    fn every_link_names_all_three_platforms_and_a_follow_up() {
        for kind in LinkKind::ALL {
            let binding = pending(kind);
            assert!(!binding.android.is_empty(), "{kind:?}");
            assert!(!binding.ios.is_empty(), "{kind:?}");
            assert!(!binding.windows.is_empty(), "{kind:?}");
            assert!(binding.next_step.starts_with("follow-up"), "{kind:?}");
        }
    }

    #[cfg(feature = "bluetooth")]
    #[test]
    fn a_disabled_driver_reports_the_binding_it_owes() {
        let owed = bluetooth::open().expect_err("not implemented");
        assert_eq!(owed, pending(LinkKind::Bluetooth).next_step);
    }
}
