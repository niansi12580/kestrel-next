//! Only the visible copy. Do not rewrite provider messages, log lines, settings
//! or cached render state. Keep versions, ratios and diagnostic codes intact.
use super::kn_words::word;

#[path = "kn_phrases.rs"]
mod phrases;
pub(super) use phrases::literal;

pub(crate) const DLSS_UNUSED: &str = "DLSS 5: not used, the picture stays as it is: ";
const NO_CORE: &str = "the driver's part of DLSS is not there or was not asked for";

fn number(v: &str) -> Option<&str> {
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).then_some(v)
}

fn driver_reason(v: &str) -> String {
    // NGX diagnostics put a result code last. Do not interpret a path or an
    // arbitrary parenthetical remark as a code.
    let (reason, code) = v
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once(" ("))
        .filter(|(_, code)| {
            let digits = code.strip_prefix("0x").unwrap_or(code);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .map_or((v, String::new()), |(msg, n)| (msg, format!("（{n}）")));
    let s = if let Some(version) = reason
        .strip_prefix("it needs NVIDIA's driver ")
        .and_then(|a| a.strip_suffix(" or a newer one"))
    {
        format!("需要 NVIDIA {version} 或更高版本的驱动")
    } else if let Some(fmt) = reason.strip_prefix("it does not take a picture of format ") {
        format!("不支持当前画面格式（{fmt}）")
    } else if let Some(file) =
        reason.strip_suffix(" is not in the dlss folder or beside the program")
    {
        format!("未在 dlss 文件夹或程序目录找到 {file}")
    } else if let Some(file) = reason
        .strip_prefix("NVIDIA's own ")
        .and_then(|s| s.split_once(" is not in the dlss folder or beside the program; "))
        .map(|p| p.0)
    {
        format!("未找到 NVIDIA 版 {file}，NGX 未接受当前文件")
    } else if let Some(file) =
        reason.strip_prefix("this card or driver does not take it, or not this ")
    {
        format!("当前显卡、驱动或 {file} 版本不兼容")
    } else if let Some(file) = reason
        .strip_prefix("Darner's DLSS 5 file is missing: ")
        .and_then(|v| v.split_once(" of "))
        .map(|p| p.0)
    {
        format!("未找到 DLSS 5 所需的 {file}")
    } else if let Some((path, sizes)) = reason
        .split_once(" has ")
        .filter(|(_, s)| s.contains(" bytes, Darner's DLSS 5 file has "))
    {
        let got = sizes.split_ascii_whitespace().next().unwrap_or("–");
        let want = sizes
            .split("file has ")
            .nth(1)
            .and_then(|v| v.split_once(':'))
            .map_or("–", |p| p.0);
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        format!("{name} 文件大小不符（{got} 字节，应为 {want} 字节）")
    } else if reason.starts_with("0x") {
        format!("图形接口返回错误 {reason}")
    } else {
        reason_text(reason)
    };
    format!("{s}{code}")
}

fn neural(state: &str, radeon: bool) -> String {
    if let Some(why) = state.strip_prefix("not used, the picture stays as it is: ") {
        if why == NO_CORE && radeon {
            return "DLSS 5 未生效：当前使用 AMD 显卡，不支持 NVIDIA DLSS 5。画面保持不变。".into();
        }
        let detail = if let Some((primary, alt)) = why
            .strip_suffix(')')
            .and_then(|v| v.split_once(" (NVIDIA's way: "))
        {
            format!(
                "{}；NVIDIA 组件：{}",
                driver_reason(primary),
                driver_reason(alt)
            )
        } else {
            driver_reason(why)
        };
        return format!("DLSS 5 未生效：{detail}。画面保持不变。");
    }
    if let Some(n) = state.strip_prefix("it works on the picture as shown, ") {
        if let Some((done, asked)) = n
            .strip_suffix(" asked for (no more could be made)")
            .and_then(|n| n.split_once(" passes of the "))
        {
            return format!("DLSS 5 已生效：请求 {asked} 次，实际执行 {done} 次，已达到当前上限。");
        }
        if let Some(count) = n.strip_suffix(" passes") {
            return format!("DLSS 5 已生效：每帧处理 {count} 次。");
        }
    }
    match state {
        "no frame yet" => "DLSS 5 正在等待首帧。".into(),
        "it works on the picture as shown" => "DLSS 5 已生效，正在处理输出画面。".into(),
        "waits for a frame with depth and movements (they come with DLSS or FSR as the upscaler)" => {
            "DLSS 5 正在等待深度和运动矢量数据。请确认已使用 DLSS 或 FSR 超分辨率。".into()
        }
        _ => format!("DLSS 5：{}", driver_reason(state)),
    }
}

fn reason_text(v: &str) -> String {
    let plain = literal(v);
    if plain != v {
        return plain.to_owned();
    }
    if let Some((name, _)) = v
        .split_once(" is missing: ")
        .or_else(|| v.split_once(" is not there ("))
    {
        return format!("缺少 {name}");
    }
    if let Some((name, _)) = v.split_once(" is missing in ") {
        return format!("未在指定目录找到 {name}");
    }
    if let Some(name) = v.strip_suffix(" is not there") {
        return format!("未找到 {name}");
    }
    if let Some(name) = v.strip_suffix(" has no version") {
        return format!("无法读取 {name} 版本");
    }
    if let Some((name, detail)) = v
        .split_once(" does not load: ")
        .or_else(|| v.split_once(" cannot be loaded: "))
    {
        return format!("{name} 加载失败：{detail}");
    }
    if let Some((name, rest)) = v.split_once(" is version ")
        && let Some((actual, want)) = rest
            .strip_suffix(" is known")
            .and_then(|s| s.split_once(", and only "))
    {
        return format!("{name} 当前版本为 {actual}，此版本仅适配 {want}");
    }
    if let Some(name) = v.strip_suffix(" is not signed as it should be") {
        return format!(
            "{} 的数字签名验证未通过",
            name.split(" in ").next().unwrap_or(name)
        );
    }
    if let Some((name, code)) = v.split_once(" is refused (") {
        return format!("图形组件未接受 {name}（{}）", code.trim_end_matches(')'));
    }
    if let Some(least) = v
        .strip_prefix("the driver is too old for it (at least ")
        .and_then(|a| a.strip_suffix(')'))
    {
        return format!("显卡驱动版本过旧，至少需要 {least}");
    }
    if let Some(why) = v.strip_prefix("another driver wanted: ") {
        return format!(
            "需要更新驱动：{}",
            why.replace(", the library's answer: ", "；组件返回：")
        );
    }
    if let Some(details) = v.strip_prefix("the engine's surfaces are ") {
        return format!(
            "表面与渲染分辨率不一致：{}",
            details.replace(", the picture is ", "，画面为 ")
        );
    }
    if let Some(details) = v.strip_prefix("no thread shows them: ") {
        return format!("显示线程启动失败：{details}");
    }
    if let Some(why) =
        v.strip_prefix("this card, driver or Windows has none, or nvngx_dlssg.dll is missing ")
    {
        return format!("显卡、驱动或 Windows 不支持，或缺少 nvngx_dlssg.dll {why}");
    }
    if v.starts_with("Hardware-accelerated GPU scheduling is off in Windows") {
        return "Windows 未启用硬件加速 GPU 计划。请在“设置 → 系统 → 屏幕 → 显示卡”中启用并重启电脑".into();
    }
    if v.starts_with("Intel's libxess_fg.dll and libxell.dll are not there") {
        return "找不到 XeSS 组件 libxess_fg.dll 和 libxell.dll，搜索路径见日志".into();
    }
    if v.starts_with("AMD's library has none for this card") {
        return "当前显卡未检测到 FSR 帧生成支持，请检查帧生成和加载器组件是否齐全".into();
    }
    if let Some(rest) = v.strip_prefix("FSR refuses ") {
        return format!("FSR 未接受当前参数：{rest}");
    }
    if let Some(code) = v
        .strip_prefix("DLSS frame generation says ")
        .and_then(|v| v.split_once(" ("))
        .map(|p| p.0)
    {
        return format!(
            "DLSS 帧生成返回 {code}（1：窗口过小；2：未启用 Reflex；4：HDR 格式；8：帧常量；16：缓冲顺序）"
        );
    }
    // Unknown errors retain the complete vendor text and error number.
    v.to_owned()
}

fn why(s: &str) -> String {
    let (prefix, rest) = if let Some(r) = s.strip_prefix("Streamline's files: ") {
        ("Streamline 文件：", r)
    } else if let Some(r) = s.strip_prefix("Streamline: ") {
        ("Streamline：", r)
    } else if let Some(r) = s.strip_prefix("given up until the next start: ") {
        ("已暂停至下次启动：", r)
    } else {
        ("", s)
    };
    let text = driver_reason(rest);
    format!("{prefix}{text}")
}

fn provider_reason(v: &str) -> String {
    if let Some(provider) = v.strip_suffix(" refuses pictures of this size (the log says how)") {
        return format!("{provider} 不接受当前画面尺寸，详见日志");
    }
    if let Some(provider) = v.strip_suffix("'s counts from the next start on") {
        return format!("切换到 {provider} 将在下次启动时生效");
    }
    let (name, rest) = v
        .split_once(": ")
        .filter(|(a, _)| matches!(*a, "DLSS" | "FSR" | "XeSS"))
        .map_or((String::new(), v), |(a, b)| (format!("{a}："), b));
    for pattern in [
        " failures one after the other, the last: ",
        " frames one after the other without its pictures, the last: ",
    ] {
        if let Some((count, last)) = rest.split_once(pattern) {
            return format!("{name}连续 {count} 次未能生成画面，最后一次：{}", why(last));
        }
    }
    format!("{name}{}", why(rest))
}

fn frame_generation(s: &str) -> Option<String> {
    if let Some(rest) = s.strip_prefix("No frame generation: ") {
        let (base, aside) = rest
            .split_once(". Streamline is not used in this start: ")
            .unwrap_or((rest, ""));
        let mut reason = if let Some((dlss, fsr)) = base.split_once("; FSR: ") {
            format!("{}；FSR：{}", provider_reason(dlss), why(fsr))
        } else {
            provider_reason(base)
        };
        if !aside.is_empty() {
            reason.push_str(&format!("。本次未使用 Streamline：{}", why(aside)));
        }
        return Some(format!("帧生成未生效：{reason}"));
    }
    let state = s.strip_prefix("Frame generation: ")?;
    if let Some((asked, actual)) = state
        .strip_suffix("x shown by Streamline")
        .and_then(|a| a.split_once("x asked for, "))
    {
        return Some(format!(
            "Streamline 帧生成：请求 {}×，实际输出 {}×。",
            number(asked)?,
            number(actual)?
        ));
    }
    let (n, who) = state
        .split_once("x by ")
        .or_else(|| state.split_once("x, by "))?;
    let (provider, suffix) = if let Some(tag) = who.strip_suffix(", the most it makes here") {
        (tag, "（已达到当前上限）")
    } else if let Some(tag) = who.strip_suffix(". For more, turn on the MFG unlocker and restart") {
        (tag, "（更高倍率需相应的多帧生成支持并重启）")
    } else {
        (who, "")
    };
    Some(format!("帧生成：{provider} {}×{suffix}", number(n)?))
}

fn reconstruction(s: &str) -> Option<String> {
    let (head, suffix) = if let Some(a) = s.strip_suffix(
        ". The game's own filters are back; for its reflections as they were, restart with it off",
    ) {
        (
            a,
            "。游戏原有滤镜已恢复。若要完全恢复原有反射，请关闭光线重建并重启。",
        )
    } else if let Some(a) = s.strip_suffix(". The game's own filters come back in some seconds") {
        (a, "。游戏原有滤镜将在几秒后恢复。")
    } else {
        (s, "")
    };
    if let Some(reason) = head.strip_prefix("No Ray Reconstruction: ") {
        return Some(format!("光线重建未生效：{}{suffix}", why(reason)));
    }
    if head.starts_with("Ray Reconstruction") || head.starts_with("Raw reflections") {
        return Some(format!("{}{suffix}", word(head)));
    }
    None
}

fn screen(state: &str) -> Option<String> {
    let (refresh, cap) = state
        .strip_prefix("This screen shows ")?
        .split_once(" a second: at most ")?;
    let hz = number(refresh)?;
    if let Some(few) = cap.strip_suffix(" frames") {
        return Some(format!(
            "屏幕刷新率 {hz} Hz，帧率上限 {} FPS。",
            number(few)?
        ));
    }
    let (few, shown) = cap.split_once(" real frames, ")?;
    let (all, extra) = shown.split_once(" with frame generation")?;
    let more = match extra {
        "" => "",
        ": still more than it shows, so choose a lower frame generation" => {
            "仍超过刷新率，请降低帧生成倍率。"
        }
        _ => return None,
    };
    Some(format!(
        "屏幕刷新率 {hz} Hz，原生上限 {} FPS，插帧后 {} FPS。{more}",
        number(few)?,
        number(all)?
    ))
}

pub(super) fn status(s: &str, radeon: bool) -> Option<String> {
    if let Some(state) = s.strip_prefix("DLSS 5: ") {
        return Some(neural(state, radeon));
    }
    if let Some(summary) = frame_generation(s)
        .or_else(|| screen(s))
        .or_else(|| reconstruction(s))
    {
        return Some(summary);
    }
    if let Some(v) = s.strip_prefix("Darner's own, because: ") {
        let (reason, auto) = v.split_once(". Auto takes Streamline ").unwrap_or((v, ""));
        let extra = if auto.is_empty() {
            String::new()
        } else {
            word(&format!("Auto takes Streamline {auto}")).to_owned()
        };
        return Some(format!("当前使用内置帧调度：{}。{extra}", why(reason)));
    }
    if let Some((amount, time)) = s
        .strip_prefix("On: the last picture was turned by ")
        .and_then(|s| s.strip_suffix(" ms."))
        .and_then(|v| v.split_once("°, for "))
    {
        return Some(format!(
            "已开启：上一帧视角修正 {amount}°，补偿 {time} 毫秒。"
        ));
    }
    if let Some(reason) = s.strip_prefix("Off: ").and_then(|s| s.strip_suffix('.')) {
        return Some(format!("未启用：{}。", why(reason)));
    }
    if let Some((label, v)) = s.split_once(" = ") {
        let (a, b) = (word(label), word(v));
        if (a, b) != (label, v) {
            return Some(format!("{a} = {b}"));
        }
    }
    if let Some(goal) = s.strip_suffix(" applied • Check restart indicators • Ctrl + Z to undo")
    {
        return Some(format!(
            "已应用“{}”。标有重启的选项下次生效，Ctrl + Z 可撤销。",
            word(goal)
        ));
    }
    if let Some((fps, tail)) = s.split_once(" fps, 99 of 100 frames within ")
        && let Some((p99, max)) = tail
            .strip_suffix(" ms")
            .and_then(|v| v.split_once(" ms, the longest "))
    {
        return Some(format!(
            "{fps} FPS，99% 的帧不超过 {p99} 毫秒，最长 {max} 毫秒"
        ));
    }
    if let Some(mb) = s
        .strip_prefix("Windows has only ")
        .and_then(|s| s.strip_suffix(" GB of memory left to give"))
    {
        return Some(format!("系统可用提交内存仅剩 {mb} GB"));
    }
    if let Some(n) = s
        .strip_prefix("Pipelines are being made (")
        .and_then(|s| s.strip_suffix(')'))
    {
        return Some(format!("正在编译管线（{n}）"));
    }
    if let Some(n) = s
        .strip_prefix("The screen's rate: ")
        .and_then(|s| s.strip_suffix(" real frames a second"))
    {
        return Some(format!("刷新率限制：原生 {n} FPS"));
    }
    if let Some(n) = s
        .strip_prefix("The limit of ")
        .and_then(|s| s.strip_suffix(" frames a second"))
    {
        return Some(format!("帧率上限：{n} FPS"));
    }
    for (msg, desc) in [
        ("The graphics card, busy ", "显卡受限，负载"),
        (
            "The graphics card and the processor: the card is busy ",
            "处理器与显卡共同受限，显卡负载",
        ),
        (
            "The processor: the card is busy only ",
            "处理器受限，显卡负载仅",
        ),
    ] {
        if let Some(val) = s.strip_prefix(msg) {
            if let Some((busy, ms)) = val.split_once("%: Reflex holds each frame back ")
                && let Some(ms) = ms.strip_suffix(" ms for it")
            {
                return Some(format!("显卡负载 {busy}%，Reflex 每帧等待 {ms} 毫秒"));
            }
            return Some(format!("{desc} {val}"));
        }
    }
    if let Some(pair) = s
        .strip_prefix("The card's memory is nearly full (")
        .and_then(|s| s.strip_suffix(" GB)"))
    {
        return Some(format!(
            "显存接近上限（{} GB）",
            pair.replace(" of ", " / ")
        ));
    }
    if let Some((actual, rated)) = s
        .strip_prefix("The memory runs at ")
        .or_else(|| s.strip_prefix("It runs at "))
        .and_then(|s| s.split_once(" MT/s and is made for "))
    {
        let rated = rated.split(':').next().unwrap_or(rated);
        return Some(format!("内存速率 {actual} MT/s，标称 {rated} MT/s"));
    }
    if let Some(why) = s.strip_prefix("not taken: ") {
        return Some(format!("截图未保存：{}", word(why)));
    }
    None
}
