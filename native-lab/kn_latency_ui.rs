//! Labels and status follow the actual render device. Never translate option keys.
use super::kn_words::chinese;
use crate::render::kn_latency as ll;
// Hidden provider settings stay intact in the INI but must not migrate into
// a different GPU's favorites, quick advisor, undo or exported profile.
pub(crate) fn editable(key: &str) -> bool {
    match key {
        ll::INTEL_KEY => false,
        ll::AMD_KEY => ll::vendor() == ll::AMD && ll::available(),
        "reflex" => ll::vendor() == ll::NVIDIA,
        _ => true,
    }
}

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if chinese() { zh } else { en }
}

pub(crate) fn about(key: &str) -> Option<&'static str> {
    Some(match key {
        "reflex" if ll::vendor() == ll::NVIDIA && chinese() => {
            "降低键鼠和手柄的输入延迟。增强模式会保持较高的显卡频率，可能增加功耗。"
        }
        "reflex" if ll::vendor() == ll::AMD => tr(
            "Reflex 有关闭、开启和增强三档。当前是 AMD 显卡，请使用 Anti-Lag 2。",
            "NVIDIA cards offer Off, On and On + Boost. Use Anti-Lag 2 on this Radeon.",
        ),
        ll::AMD_KEY => tr(
            "降低鼠标、键盘和手柄的输入延迟。可与 FSR 帧生成同时使用。",
            "Paces the CPU and GPU just before the game reads your mouse, keyboard or controller. Also works with FSR frame generation.",
        ),
        ll::INTEL_KEY => tr(
            "XeLL 随 XeSS 帧生成自动管理输入延迟，不是独立开关。",
            "XeLL manages input latency automatically with XeSS frame generation. There is no separate switch.",
        ),
        _ => return None,
    })
}

pub(crate) fn locked(key: &str) -> Option<&'static str> {
    match key {
        "reflex" if ll::vendor() == ll::AMD => Some(tr(
            "仅限 N 卡 · 已保留原设置。",
            "NVIDIA only · Your saved setting is unchanged.",
        )),
        ll::INTEL_KEY => Some(if ll::xell() {
            tr("XeLL 正在运行。", "XeLL is active.")
        } else {
            tr(
                "XeSS 帧生成当前未启用。",
                "XeSS frame generation is not active.",
            )
        }),
        ll::AMD_KEY if !ll::available() => Some(tr(
            "当前驱动未提供可用的 Anti-Lag 2，已使用普通输入。",
            "Anti-Lag 2 is unavailable on this driver. Using normal input.",
        )),
        _ => None,
    }
}

pub(crate) fn state() -> &'static str {
    if ll::xell() {
        return tr(
            "正在使用 XeLL，Anti-Lag 2 暂停。",
            "XeLL is in control. Anti-Lag 2 is paused.",
        );
    }
    match (ll::requested(), ll::active()) {
        (true, true) => tr("已生效 · 在读取输入前同步", "Active · pacing before input"),
        (true, false) => tr(
            "已开启 · 进入游戏操作后生效",
            "On · waiting for gameplay input",
        ),
        (false, true) => tr(
            "正在关闭 · 下一次读取输入时生效",
            "Turning off at the next input tick",
        ),
        (false, false) => tr("已关闭 · 正常读取输入", "Off · normal input"),
    }
}

pub(crate) fn read_only_value(key: &str) -> &'static str {
    if key == "reflex" {
        return tr("仅限 N 卡", "NVIDIA only");
    }
    if key == ll::INTEL_KEY {
        if ll::xell() {
            tr("自动 · 开", "Auto · On")
        } else {
            tr("自动 · 关", "Auto · Off")
        }
    } else {
        tr("不可用", "Unavailable")
    }
}

/// F9 measures the effective provider. A requested but not yet active feature
/// must not be reported as active. Preserve NVIDIA's boost status.
pub(crate) fn metric(nv: u8) -> Option<(&'static str, &'static str, bool)> {
    if ll::xell() {
        return Some(("INTEL XELL", "ON", true));
    }
    Some(match ll::vendor() {
        ll::AMD if !ll::available() => ("ANTI-LAG 2", tr("不可用", "N/A"), false),
        ll::AMD if ll::active() => ("ANTI-LAG 2", "ON", true),
        ll::AMD if ll::requested() => ("ANTI-LAG 2", tr("等待输入", "WAITING"), false),
        ll::AMD => ("ANTI-LAG 2", "OFF", false),
        ll::INTEL => ("INTEL XELL", "OFF", false),
        ll::NVIDIA => (
            "REFLEX",
            ["OFF", "ON", "ON + BOOST"][usize::from(nv.min(2))],
            nv > 0,
        ),
        // If early telemetry already confirms active Reflex, keep its provider.
        0 if nv > 0 => (
            "REFLEX",
            ["OFF", "ON", "ON + BOOST"][usize::from(nv.min(2))],
            true,
        ),
        _ => return None,
    })
}

pub(crate) fn quick_pair() -> Option<(&'static str, &'static str)> {
    match ll::vendor() {
        ll::NVIDIA => Some(("reflex", "on")),
        ll::AMD if ll::available() => Some((ll::AMD_KEY, "on")),
        _ => None,
    }
}

pub(crate) fn goal() -> &'static str {
    match quick_pair() {
        Some((ll::AMD_KEY, _)) => tr(
            "解除帧率上限，关闭帧生成并开启 AMD Anti-Lag 2。",
            "Remove the cap, disable generated frames and enable AMD Anti-Lag 2.",
        ),
        Some(_) => {
            "Remove the cap and disable generated frames. Reflex requires compatible hardware."
        }
        _ => tr(
            "解除帧率上限并关闭帧生成。",
            "Remove the cap and disable generated frames.",
        ),
    }
}
