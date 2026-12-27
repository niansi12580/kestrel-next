//! Presentation-only text. No translated INI values or changes to key bindings.
pub(crate) fn chinese() -> bool {
    darner_core::i18n::language().starts_with("zh")
}
pub(crate) fn word(value: &str) -> &str {
    if !chinese() {
        return value;
    }
    match value {
        "Quick throw" => "快速投掷",
        "Switch shoulder" => "切换瞄准肩位",
        "Dive" => "飞扑",
        "Aim from a vehicle" => "车内瞄准",
        "Neural Rendering resolution" => "神经渲染分辨率",
        "Sets the model resolution. Lower settings reduce GPU work and fine detail. The display resolution stays the same." => {
            "调低模型分辨率可减轻显卡负担，也会减少画面细节。显示分辨率不变。"
        }
        "Auto (F)" => "自动（F）",
        "Raw reflections are off" => "原始反射已关闭",
        "Ray Reconstruction is off" => "光线重建已关闭",
        "Always on: no pictures are generated for a film." => "始终开启：视频播放时不插帧。",
        "Always on: the fix is part of this version." => "此版本已内置该修复，始终开启。",
        "Auto takes Streamline on an RTX 40 or 50 if its files are complete and signed and frame generation and the upscaler are on at the start; else Darner's own." => {
            "自动模式：RTX 40 / 50 系列在文件完整、签名有效且启动时已开启超分和帧生成的情况下使用 Streamline，其他情况使用内置帧生成。"
        }
        "Changes of a texture's layout name exactly what they wait for. Those of memory wait for everything, as the game asks: it does not say for what." => {
            "纹理布局切换只等待相关操作。内存屏障未指定范围时，按游戏要求等待全部操作。"
        }
        "Constants and copies run on the card in the order the game gave them." => {
            "显卡按游戏指定的顺序处理常量和复制任务。"
        }
        "Constants are read where the game wrote them." => "直接从游戏写入的位置读取常量。",
        "Does nothing on this card: it is for the RTX 40." => {
            "仅适用于 RTX 40 系列，当前显卡不生效。"
        }
        "Each of the game's indirect draws goes to the card by itself, with nothing translated that could be shared." => {
            "每次间接绘制都单独提交给显卡，无需共享转换结果。"
        }
        "Memory is not compared to find changes: the card works in the game's own." => {
            "显卡直接访问游戏内存，无需比对内存变化。"
        }
        "No Windows views of the memory are made or cut, so there is nothing to freeze at." => {
            "不创建或移除 Windows 内存映射，此项无需调整。"
        }
        "Not needed: the specks are in light of the game's own that the light estimate drops here." => {
            "当前光照估算已排除引起噪点的光照，无需额外修复。"
        }
        "Only the driver of NVIDIA's cards has this." => "仅 NVIDIA 驱动支持此功能。",
        "The finished programs have the depth test the game's have. Nothing is translated while it runs." => {
            "预编译着色器保留了原有深度测试，运行时无需转换。"
        }
        "The game's lists are not cut into parts, so there are none to join. What follows without a wait goes to the card in one call." => {
            "命令列表不拆分，无需合并。连续且无需等待的命令一次提交给显卡。"
        }
        "The game's own thread for it hands the lists over, beside the one that records." => {
            "游戏使用独立线程提交命令列表，与录制线程并行工作。"
        }
        "There is one list, the one the game records. No second one is made from it." => {
            "只使用游戏录制的命令列表，不复制第二份。"
        }
        "Work that the game keeps waits for its own textures, not for all." => {
            "需要保留的绘制结果只等待相关纹理，而非全部纹理。"
        }
        "Works with Resolution 2560x1440 only. At any other Resolution, that one is the shape: leave this on 16:9." => {
            "仅对 2560×1440 生效。其他分辨率按实际尺寸显示，请保持 16:9。"
        }
        "Windows does not say how many pictures this screen shows a second, so nothing is held back" => {
            "未能读取显示器刷新率，不限制帧率。"
        }
        "This version does not have that value yet." => "此版本暂不支持该选项值。",
        "Not in this version yet." => "此版本暂不支持。",
        "This is for Darner's own controls. TrueKeys has the keyboard and mouse now: its keys and options are in truekeys.ini." => {
            "此项适用于内置键鼠方案。当前使用 TrueKeys，请在 truekeys.ini 中调整。"
        }
        "The picture is not wider than 16:9, so the interface is at its edges already." => {
            "当前画面不宽于 16:9，界面已贴合画面边缘。"
        }
        "At 3840x2160 the game draws the interface into the picture itself, so it cannot be scaled." => {
            "当前 4K 输出不支持独立调整界面缩放。"
        }
        "Most important settings" | "最重要的设置" => "常用设置",
        "Upscaling quality" => "超分辨率模式",
        "Enable DLSS 5" => "启用 DLSS 5",
        "Neural rendering" => "神经渲染",
        "NR Passes" => "渲染次数",
        "NR Preset" => "模型预设",
        "NR Style" => "画面风格",
        "NR Intensity" => "效果强度",
        "NR Local Tone" => "局部明暗",
        "NR Color Tone" => "色调强度",
        "NR Local Structure" => "局部细节",
        "NR Skin Structure" => "皮肤细节",
        "NR Automatic Mask" => "自动蒙版",
        "NR UI Correction" => "界面保护",
        "DLSS 5 is off" => "DLSS 5 已关闭",
        "DLSS 5: no frame yet" => "DLSS 5 正在等待首帧",
        "Auto Optimize" => "自动优化",
        "More actions" => "更多操作",
        "Save changes" => "保存设置",
        "Save options" => "保存选项",
        "Close" => "关闭",
        "Expert" | "Expert mode" => "专家模式",
        "Tools" => "工具",
        "Profile" => "档案",
        "Player 1" => "玩家 1",
        "High cost" => "高开销",
        "Medium cost" => "中开销",
        "Low cost" => "低开销",
        "Changed" => "已更改",
        "High VRAM" => "显存偏高",
        "Frame ms" => "帧时 ms",
        "VRAM %" => "显存 %",
        "Live scene" => "实时预览",
        "Hold V for fullscreen" => "按住 V 全屏查看",
        "Hold L3 for fullscreen" => "按住 L3 全屏查看",
        "Fidelity" => "画质优先",
        "Performance" | "performance" => "性能",
        "Off" | "off" | "OFF" => "关闭",
        "On" | "on" | "ON" => "开启",
        "Auto" | "auto" | "Automatic" | "automatic" => "自动",
        "Enabled" | "enabled" => "已启用",
        "Disabled" | "disabled" => "已禁用",
        "Game Default" => "游戏默认",
        "Off (Default)" => "关闭（默认）",
        "On (Default)" => "开启（默认）",
        "Default" | "default" => "默认",
        "unlimited" | "Unlimited" | "uncap" => "不限帧",
        "windowed" => "窗口",
        "borderless" => "无边框",
        "balanced" | "Balanced" => "平衡",
        "quality" | "Quality" => "质量",
        "ultra quality" => "超高质量",
        "ultra performance" => "超级性能",
        "native" => "原生",
        "fsr" => "FSR",
        "dlss" => "DLSS",
        "xess" => "XeSS",
        "hardware" => "硬件",
        "2x" => "2×",
        "3x" => "3×",
        "4x" => "4×",
        "5x" => "5×",
        "6x" => "6×",
        "Frame generation is off" => "帧生成已关闭。",
        "Frame generation rests while a cutscene plays" => "过场动画期间暂停帧生成。",
        "Select DLSS and use the DLSS 5 tab for optional neural rendering." => {
            "选用 DLSS 后，可在“DLSS 5”中设置神经渲染。"
        }
        "Choose a graphics goal or test which quality setting can hold 30 FPS." => {
            "选择画质目标，或测试能稳定达到 30 FPS 的预设。"
        }
        "Open the settings advisor, profiles, history and other tools." => {
            "查看设置建议、档案、修改记录和其他工具。"
        }
        "Return to the game." => "返回游戏。",
        "Show every setting, or only the main ones. Search always finds every setting." => {
            "切换常用与完整设置。搜索始终包含全部选项。"
        }
        "Save and restart the game, or save and close it." => "保存后重启或退出游戏。",
        "Switch to another player profile, or add one. Each profile has its own saves and settings." => {
            "切换或新建玩家档案。每个档案的存档独立。"
        }
        "Save current settings. Some changes require a restart." => {
            "保存当前设置，部分更改需要重启游戏。"
        }
        "The game writes straight into the card's memory. The renderer needs that and has no other way." => {
            "原生渲染器直接写入显存，此项由后端管理。"
        }
        "Only the few pictures the game itself reads are copied back." => "只回读游戏需要的图像。",
        "The card reads the game's memory where it is; nothing is copied for it first." => {
            "显卡直接读取游戏内存，不额外复制。"
        }
        "The game's own threads record the card's lists, and its own thread hands them over in order." => {
            "游戏线程录制命令列表，提交线程按顺序执行。"
        }
        "Queues wait for each other on the card, not on the processor." => {
            "队列在显卡上同步，处理器无需等待。"
        }
        "Placed fills" => "原位填充",
        "A draw waits, 50 ms at most, only for a texture whose result the game keeps. Without the wait such a picture would stay wrong." => {
            "仅当游戏需要保留绘制结果时，才最多等待纹理 50 毫秒，以免画面持续出错。"
        }
        "Textures are not looked through once a frame: they go to the card from a thread of their own, on its copy queue." => {
            "纹理由独立线程通过复制队列上传，不逐帧扫描。"
        }
        "A change during play can freeze the PC with this driver"
        | "a change during play can freeze the PC with this driver" => {
            "当前驱动在游戏中切换可能导致卡死，重启后生效。"
        }
        "A change during play can freeze the PC with this driver." => {
            "当前驱动在游戏中切换可能导致卡死，重启后生效。"
        }
        "FPS" => "原生帧率",
        "FRAME" => "帧时间",
        "WITH FRAME GEN" => "输出帧率",
        "FRAME GEN" => "帧生成",
        "1% LOW" => "1% 低帧",
        "0.1% LOW" => "0.1% 低帧",
        "LONGEST" => "最长帧时间",
        "CONSOLE" => "主机规格",
        "BUILD" => "版本",
        "SCENE" => "内部分辨率",
        "OUTPUT" => "输出分辨率",
        "WINDOW" => "窗口分辨率",
        "UPSCALER" => "超分辨率",
        "RAY TRACING" => "光线追踪",
        "HARDWARE (DXR)" => "硬件 (DXR)",
        "TITLE'S OWN" => "游戏原生",
        "ON + BOOST" => "开启 + 增强",
        "WAITS FOR GPU" => "等待显卡",
        "REFLEX WAITS" => "Reflex 等待",
        "DRAWS" => "每帧绘制",
        "DROPPED" => "跳过绘制",
        "GPU TEMP" => "显卡温度",
        "GAME RAM" => "游戏内存",
        "COMMIT" => "已提交内存",
        "VRAM" => "显存",
        "SHARED" => "共享显存",
        "CPU GAME" => "游戏 CPU",
        "CPU PC" => "系统 CPU",
        "FREE RAM" => "可用内存",
        "RAM + PAGE FILE LEFT" => "可用提交空间",
        "SHADERS" => "着色器",
        "READY" => "就绪",
        "PIPELINES" => "管线数",
        "THIS PANEL" => "面板开销",
        "HELD UP" => "等待",
        "HELD UP, ALL THREADS" => "全部线程等待",
        "WAITS FOR PROGRAMS" => "等待管线",
        "WAITS FOR TEXTURES" => "等待纹理",
        "TEXTURES MADE" => "纹理创建",
        "MEMORY MAPPINGS" => "内存映射",
        "HEAPS MADE" => "堆分配",
        "BUFFERS FOLLOWED" => "缓冲跟踪",
        "PAGES" => "内存页",
        "LISTS SENT" => "命令提交",
        "PRESENT" => "画面呈现",
        "WINDOWS' MEMORY" => "系统内存",
        "LOG LINES" => "日志写入",
        "FILES' TEXTURES" => "文件纹理",
        "KEPT FOR LATER" => "预留缓存",
        "DRAWN TEXTURES" => "绘制纹理",
        "BUFFERS" => "缓冲区",
        "HEAPS' FREE SPACE" => "堆可用空间",
        "NAMED BY NO POOL" => "其他显存占用",
        "统计面板 (F3)" => "性能",
        "默认（Darner）" => "默认",
        "高级（测试用）" => "实验选项",
        "当前面板" => "性能显示（F9）",
        "帧" => "帧率",
        "帧率上限" => "帧率上限",
        "修改器" => "单机辅助",
        _ => super::kn_runtime::literal(value),
    }
}

pub(crate) fn neural(key: &str, english: &str) -> String {
    if !chinese() {
        return english.into();
    }
    match key {
        "enabled"=>"开启 NVIDIA DLSS 5 神经渲染。超分辨率完成后再调整明暗和细节，会增加显卡负载。需要兼容的显卡、驱动和模型，默认关闭。",
        "passes"=>"每帧处理 1 至 10 次。次数越多，效果和开销越大。切换时会重新载入模型。默认 1 次。",
        "preset"=>"选择神经网络模型（0 至 3）。切换时可能短暂停顿，画面异常时请恢复为 0。",
        "style"=>"选择模型的画面风格（0 至 3）。可在同一场景下对比，默认 1。",
        "intensity"=>"控制神经渲染与原画面的混合强度。调到 0% 仍有计算开销，需要节省性能时请直接关闭。",
        "tone"=>"调节画面各处的明暗平衡。值越低，越接近原有光照。默认 100%。",
        "color"=>"调整模型对颜色的影响。设为 0% 时保留原有色彩，只处理明暗和细节。默认 100%。",
        "structure"=>"控制纹理、边缘、发丝与织物的细节强度。过高可能产生锐化痕迹，默认 100%。",
        "skin"=>"单独调节皮肤细节。皮肤过于光滑时调高，颗粒感过强时调低。默认自动。",
        "mask"=>"根据画面内容自动决定处理范围。出现异常色块或边缘闪烁时可关闭。默认关闭。",
        "ui"=>"尽量避免神经渲染改动界面、字幕和图标。仅影响 DLSS 5，默认关闭。",
        _=>english,
    }.into()
}

pub(crate) fn localized(s: &str) -> String {
    localized_for(s, crate::render::kn_using_radeon())
}

pub(crate) fn localized_for(s: &str, radeon: bool) -> String {
    if !chinese() {
        return s.to_owned();
    }
    if s.contains(['\t', '\n']) {
        // Tabs delimit note colours. Line breaks separate advice and file names.
        let mut out = String::with_capacity(s.len());
        for piece in s.split_inclusive(['\t', '\n']) {
            let line = piece.trim_end_matches(['\t', '\n']);
            out.push_str(&localized_for(line, radeon));
            out.push_str(&piece[line.len()..]);
        }
        return out;
    }
    if let Some(text) = super::kn_runtime::status(s, radeon) {
        return text;
    }
    if s.as_bytes().get(1) == Some(&b':')
        && s.as_bytes()
            .get(2)
            .is_some_and(|ch| matches!(ch, b'\\' | b'/'))
    {
        return s.to_owned();
    }
    if s.contains("DARNER_")
        && (s.contains("固定")
            || s.contains("环境变量")
            || s.contains("设定")
            || s.contains("locked"))
    {
        return "本次对照测试已锁定此项，不会覆盖日用设置。".into();
    }
    if let Some(n) = s.strip_suffix(" QUEUED") {
        return format!("排队中：{n}");
    }
    if let Some(n) = s.strip_suffix(" US A FRAME") {
        return format!("{n} μs / 帧");
    }
    if let Some((a, b)) = s.split_once(" · ")
        && b.contains('×')
        && word(a) != a
    {
        return format!("{} · {b}", word(a));
    }
    word(s)
        .replace(
            "a crash was reported after changing reflections during play",
            "游戏中切换反射可能导致崩溃",
        )
        .replace(
            "the card's memory is taken once, at the start",
            "显存仅在启动时分配",
        )
        .replace(
            "the title makes the scene they are traced in once, at start",
            "光追场景仅在启动时构建",
        )
        .replace(
            "the title's upscaler is set up once, at start",
            "超分模块仅在启动时初始化",
        )
        .replace("darner（自带节奏）", "内置帧调度")
        .replace("默认（Darner）", "默认")
        .replace("默认 (Darner)", "默认")
        .replace("达纳默认值", "默认值")
        .replace(" THREADS", " 线程")
        .replace(" STICKS", " 条")
        .replace(" MS", " ms")
}
