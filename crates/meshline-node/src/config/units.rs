// SPDX-License-Identifier: GPL-3.0-or-later
//! 配置里的时长与容量写法（`"6h"`、`"64KiB"`）。
//!
//! 配置文件给人读，所以时长与容量写成带单位的字符串而不是裸数字；解析失败一律报错，不做
//! 「猜一个默认值」这种静默补救。

use std::time::Duration;

use crate::config::ConfigError;

/// 解析时长：`ms` / `s` / `m` / `h` / `d`，可以带小数，例如 `1.5h`。
///
/// # Errors
///
/// 缺少单位、单位不认识或数字无法解析时返回错误。
pub fn duration(text: &str) -> Result<Duration, ConfigError> {
    let trimmed = text.trim();
    let (number, unit) = split_unit(trimmed)?;
    let scale_ms: f64 = match unit {
        "ms" => 1.0,
        "s" => 1_000.0,
        "m" => 60_000.0,
        "h" => 3_600_000.0,
        "d" => 86_400_000.0,
        other => return Err(unknown_unit("duration", other)),
    };
    let millis = number * scale_ms;
    if !millis.is_finite() || millis < 0.0 || millis > u64::MAX as f64 {
        return Err(ConfigError::invalid(
            "duration out of range",
            format!("`{text}` is not a usable duration"),
        ));
    }
    Ok(Duration::from_millis(millis as u64))
}

/// 解析容量：`B` / `KiB` / `MiB` / `GiB`，可以带小数。
///
/// # Errors
///
/// 缺少单位、单位不认识或数字无法解析时返回错误。
pub fn bytes(text: &str) -> Result<u64, ConfigError> {
    let trimmed = text.trim();
    let (number, unit) = split_unit(trimmed)?;
    let scale: f64 = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        other => return Err(unknown_unit("size", other)),
    };
    let total = number * scale;
    if !total.is_finite() || total < 0.0 || total > u64::MAX as f64 {
        return Err(ConfigError::invalid(
            "size out of range",
            format!("`{text}` is not a usable size"),
        ));
    }
    Ok(total as u64)
}

fn split_unit(text: &str) -> Result<(f64, &str), ConfigError> {
    let split = text
        .find(|ch: char| ch.is_ascii_alphabetic())
        .ok_or_else(|| {
            ConfigError::invalid(
                "unit is missing",
                format!("`{text}` needs a unit suffix such as `s` or `MiB`"),
            )
        })?;
    let (number, unit) = text.split_at(split);
    let value: f64 = number.trim().parse().map_err(|_| {
        ConfigError::invalid("number is invalid", format!("`{number}` is not a number"))
    })?;
    Ok((value, unit.trim()))
}

fn unknown_unit(kind: &'static str, unit: &str) -> ConfigError {
    ConfigError::invalid(
        "unknown unit",
        format!("`{unit}` is not a known {kind} unit"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_accept_every_adr_unit() {
        assert_eq!(duration("30s").expect("seconds"), Duration::from_secs(30));
        assert_eq!(duration("10m").expect("minutes"), Duration::from_secs(600));
        assert_eq!(duration("6h").expect("hours"), Duration::from_secs(21_600));
        assert_eq!(duration("1d").expect("days"), Duration::from_secs(86_400));
        assert_eq!(
            duration("250ms").expect("millis"),
            Duration::from_millis(250)
        );
        assert_eq!(
            duration("1.5h").expect("fraction"),
            Duration::from_secs(5_400)
        );
    }

    #[test]
    fn sizes_accept_every_adr_unit() {
        assert_eq!(bytes("64KiB").expect("kib"), 65_536);
        assert_eq!(bytes("16MiB").expect("mib"), 16 * 1024 * 1024);
        assert_eq!(bytes("1GiB").expect("gib"), 1024 * 1024 * 1024);
        assert_eq!(bytes("512B").expect("bytes"), 512);
    }

    #[test]
    fn a_bare_number_or_a_bogus_unit_is_refused() {
        assert!(duration("30").is_err());
        assert!(duration("30 fortnights").is_err());
        assert!(bytes("64").is_err());
        assert!(bytes("64 Kb").is_err());
        assert!(duration("h").is_err());
    }
}
