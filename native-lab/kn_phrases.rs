//! Display-only vocabulary for runtime status, popups and the native tool pages.
pub(crate) fn literal(s: &str) -> &str {
    match s {
        "the driver's part of DLSS is not there or was not asked for" => {
            "未检测到 DLSS 驱动组件，或本次启动未加载该组件"
        }
        "there is no NGX" => "未加载 NVIDIA NGX 组件",
        "NGX refuses it" => "NGX 无法启动该功能",
        "the library refuses a picture" => "组件无法处理当前画面",
        "it needs a newer driver of NVIDIA's" => "需要更新 NVIDIA 显卡驱动",
        "no parameters" => "无法获取渲染参数",
        "it does not say what it can do" => "无法查询组件支持的功能",
        "its parameters are laid out in a way we do not know" => "当前组件的参数格式不受支持",
        "DLSS is not the upscaler" => "当前超分辨率模式不是 DLSS",
        "DLSS is not there" | "DLSS is not to be had here" => "DLSS 组件不可用",
        "the driver's part is not there" => "未检测到所需的驱动组件",
        "it needs a newer driver" => "需要更新显卡驱动",
        "given up until the next start" => "本次运行已停用，下次启动时重试",
        "ray tracing is off" => "未开启光线追踪",
        "the engine's camera is not found" => "未获取到游戏相机数据",
        "the engine's picture is not one of light" => "缺少所需的光照缓冲区",
        "what the engine says of movement is of another size" => "运动矢量分辨率与画面不匹配",
        "how far mirrored light went is not found" => "未获取到反射光线距离",
        "no guides" => "缺少光线重建辅助数据",
        "Ray Reconstruction: on, waits for the next picture" => "光线重建已开启，正在等待下一帧",
        "Ray Reconstruction: makes the pictures now" => "光线重建正在运行",
        "Ray Reconstruction: on, complete from the next start: until then the game's own filters run too" => {
            "光线重建已开启，重启后完全生效。当前仍同时使用游戏原有滤镜"
        }
        "Ray Reconstruction: on, but the game's own filters could not be turned off" => {
            "光线重建已开启，但游戏原有滤镜未能关闭"
        }
        "Raw reflections: on, but Ray Reconstruction does not make the pictures" => {
            "原始反射已开启，但光线重建尚未生效"
        }
        "Raw reflections: only the picture is cleaned; their programs are not there (the log of the start says why)" => {
            "原始反射着色器不可用，当前只执行画面降噪。详情见启动日志。"
        }
        "Raw reflections: on" => "原始反射已开启",
        v if v.starts_with("AMD's library is not to be had here (") => {
            "未检测到可用的 AMD FSR 组件"
        }
        v if v.starts_with("Intel's library is not to be had here (") => {
            "未检测到可用的 Intel XeSS 组件"
        }
        v if v.starts_with("On, but the nvngx_dlssg.dll in use is too old or unknown") => {
            "已开启，但 nvngx_dlssg.dll 版本过旧或未识别，最高为 2×。"
        }
        "AMD's library is not there" => "AMD FSR 组件不可用",
        "it makes no pictures on this card" => "当前显卡不支持此帧生成方式",
        "it needs DLSS or FSR as the upscaler: the game's own does not say what is needed of a frame" => {
            "需要 DLSS 或 FSR 超分辨率，游戏原生缩放不提供所需的数据"
        }
        "it needs an RTX 40 or 50, and nothing is missing here. FSR's frame generation runs on this card" => {
            "需要 RTX 40 或 50 系列显卡。当前显卡可以使用 FSR 帧生成"
        }
        "on this card it needs the MFG Unlocker, which works through Streamline only. Set Frame generation pacing to auto or Streamline and start the game again" => {
            "此显卡的多帧生成需要额外组件和 Streamline。当前帧调度不支持"
        }
        "Frame generation (Streamline) rests while another window is in front" => {
            "窗口不在前台，Streamline 帧生成已暂停。"
        }
        "Frame generation (Streamline) begins when the world has settled" => {
            "场景稳定后将启动 Streamline 帧生成。"
        }
        "Frame generation (Streamline) waits for a frame of the world" => {
            "Streamline 正在等待游戏场景帧。"
        }
        "it was chosen" => "已选择内置方案",
        "Streamline's frame generation is for NVIDIA's cards" => {
            "Streamline 帧生成仅支持 NVIDIA 显卡"
        }
        "DLSS frame generation was off at the start, and Streamline has to be there from the start on" => {
            "启动时未开启 DLSS 帧生成，Streamline 需要在启动时加载"
        }
        "the upscaler was off at the start, and Streamline has to be there from the start on" => {
            "启动时未开启超分辨率，Streamline 需要在启动时加载"
        }
        "Streamline is not tried by itself under Wine" => "Wine 环境下不会自动启用 Streamline",
        "DLSS frame generation needs an RTX 40 or 50" => "DLSS 帧生成需要 RTX 40 或 50 系列显卡",
        "this card is not known to have DLSS frame generation" => "未检测到此显卡支持 DLSS 帧生成",
        "more than 2x on an RTX 40 does not work through Streamline" => {
            "RTX 40 系列通过 Streamline 最高支持 2× 帧生成"
        }
        "Frame Warp is on, which goes with Streamline only where that is chosen by name" => {
            "已开启 Frame Warp，仅在手动选择 Streamline 时配合使用"
        }
        "the last start with Streamline ended early. Pick Streamline again under Frame generation pacing to try it once more" => {
            "上次使用 Streamline 时启动意外中止，可在帧调度中重新选择后重试"
        }
        "it was loaded before" => "组件已加载",
        "it is not there" => "未找到所需组件",
        "the game runs on another card than the one it was asked about" => {
            "游戏实际使用的显卡与检测时不同"
        }
        "there is no queue behind its own" => "未找到对应的图形队列",
        "slUpgradeInterface gave back what it got" => "Streamline 接口未能升级",
        "Reflex is not on, and it needs that" => "需要先开启 NVIDIA Reflex",
        "Frame Warp is on, and there is black beside the picture in the window" => {
            "Frame Warp 已开启，但窗口内的画面存在黑边"
        }
        "It needs an RTX card and a driver with DLSS." => "需要 RTX 显卡和支持 DLSS 的驱动。",
        "Off until the next start: the library failed (the log says how)." => {
            "组件出错，已停用至下次启动。详情见日志。"
        }
        "On: nothing to turn right now." => "已开启，当前无需修正视角。",
        "Stands aside for this frame generation." => "当前帧生成方式下已暂停视角修正。",
        "Stands aside: DLSS frame generation refused what it needs, until the picture's size changes." => {
            "DLSS 帧生成未提供所需数据。分辨率变化后重试。"
        }
        "Learns how far the mouse turns the camera." => "正在校准鼠标移动和视角转动幅度。",
        "Waits for a frame of the game's world." => "正在等待游戏场景帧。",
        "Not needed on this card: it makes several pictures to a frame by itself." => {
            "此显卡原生支持多帧生成，无需额外处理。"
        }
        "Off now. It counts from the next start on." => "目前关闭，更改将在下次启动时生效。",
        "On: this card may make more than one picture to a frame." => {
            "已开启，此显卡可以在两帧之间生成多帧。"
        }
        "On. It acts when frame generation begins." => "已开启，帧生成启动后生效。",
        "On: the mod for the RTX 20 and 30 is loaded. DLSS's upscaler may refuse to start beside it." => {
            "已加载 RTX 20 / 30 系列兼容组件，可能导致 DLSS 超分辨率无法启动。"
        }
        "Does nothing yet: on an RTX 20 or 30 it needs that mod's own file (winmm.dll or MFGUnlocker.dll in a folder mfg), Streamline's files, and frame generation on at the start." => {
            "尚未生效：RTX 20 / 30 系列缺少兼容组件、Streamline 文件，或启动时未开帧生成。"
        }
        "Not in use now: on an RTX 20 or 30 this mod works through Streamline only. Set Frame generation pacing to auto or Streamline, have frame generation and the upscaler on, and start the game again." => {
            "未生效：RTX 20 / 30 系列仅支持通过 Streamline 使用此功能，且启动时需已开启超分辨率和帧生成。"
        }
        "On, but Streamline paces the pictures now, and through it an RTX 40 stays at 2x. For 3x and more set Frame generation pacing to auto or darner and restart." => {
            "已开启，但当前由 Streamline 调度，RTX 40 系列最高为 2×。帧调度更改需重启。"
        }
        "Works with the Series X settings only (Console)." => "仅在主机配置为 Series X 时生效。",
        "First person" => "第一人称",
        "Third person" => "第三人称",
        "Graphics driver" => "显卡驱动",
        "Memory" => "内存",
        "Windows has almost none left to give. Close other programs or make the page file larger." => {
            "可用的系统提交内存不足，请关闭其他程序或增大分页文件。"
        }
        "Its room for shaders is small. Start the game as administrator once." => {
            "驱动分配的着色器缓存空间偏小，请检查缓存设置。"
        }
        "Screenshot" => "截图",
        "Benchmark" => "基准测试",
        "Save import" => "导入存档",
        "The imported save is in place." => "已导入存档。",
        "The game is still saving. Try again in a moment." => "游戏正在保存，请稍后再试。",
        "the game has no data folder yet" => "尚未创建游戏数据目录",
        "not a settings file made by the export (no [darner-settings] version)" => {
            "设置文件格式不正确，缺少版本信息"
        }
        "machine-specific, never imported" => "此项与电脑硬件相关，不会导入",
        "a path, never imported" => "路径设置不会导入",
        "fixed on the command line" => "已由启动参数指定",
        "fixed by the environment or command line" => "已由运行环境或启动参数指定",
        "fixed by DARNER_CONTROLS=pad" => "当前启动选项已指定使用手柄",
        "the file is too large to be a settings file" => "文件过大，无法作为设置文件导入",
        "the file dialog failed" => "文件选择窗口打开失败",
        "no file dialog on this host" => "当前系统不支持文件选择窗口",
        "Import F10 settings (.ini)" => "导入 F10 设置 (.ini)",
        "Settings (*.ini)" => "设置文件 (*.ini)",
        "All files" => "所有文件",
        _ => tools(s),
    }
}

fn tools(s: &str) -> &str {
    match s {
        "DARNER TOOLS" => "Kestrel-Next 工具",
        "Quick tools" | "QUICK TOOLS" => "快捷工具",
        "Settings advisor" | "SETTINGS ADVISOR" => "设置建议",
        "Profiles" | "PROFILES" => "配置方案",
        "Changed settings" | "CHANGED SETTINGS" => "更改记录",
        "About" | "ABOUT" => "关于",
        "Choose a goal" => "选择目标",
        "Best quality at stable 30 FPS" => "稳定 30 FPS 下的最佳画质",
        "Maximum FPS" => "最高帧率",
        "Maximum quality" => "最高画质",
        "Native quality" => "原生画质",
        "Low latency" => "低延迟",
        "Best quality at stable 60 FPS" => "稳定 60 FPS 下的最佳画质",
        "Run benchmark" => "运行基准测试",
        "Apply now" => "立即应用",
        "GPU unknown" => "未识别显卡",
        "Undo" => "撤销",
        "Redo" => "重做",
        "Pin or unpin selected setting" => "固定或取消固定所选设置",
        "Revert selected setting" => "还原所选设置",
        "Opening value" => "打开菜单时的值",
        "Reset selected section" => "重置当前分组",
        "Defaults" => "默认值",
        "Review" => "查看",
        "Settings profiles" => "配置方案",
        "Manage" => "管理",
        "Menu scale" => "菜单缩放",
        "Original toolbar" => "完整工具栏",
        "Return to settings" => "返回设置",
        "Back" => "返回",
        "Active slot" => "当前方案",
        "Save current settings" => "保存当前设置",
        "Save" => "保存",
        "Load this slot" => "载入此方案",
        "Load" => "载入",
        "Rename this slot" => "重命名此方案",
        "Type name" => "输入名称",
        "Duplicate to next slot" => "复制到下一栏",
        "Restore session backup" => "恢复本次启动时的设置",
        "Restore pre-test settings" => "恢复测试前设置",
        "Restore earlier session" => "恢复上次会话设置",
        "Restore" => "恢复",
        "Import settings" => "导入设置",
        "Export settings" => "导出设置",
        "Choose file" => "选择文件",
        "Save file" => "保存文件",
        "Revert" => "还原",
        "No changes since first opening F1" => "打开设置后尚无更改",
        "Project" => "上游项目",
        "Profile name" => "方案名称",
        "Change undone" => "已撤销更改",
        "Change restored" => "已恢复更改",
        "No further changes in this session" => "本次会话没有更多更改记录",
        "1 level down" => "降低一级",
        "2 levels down" => "降低两级",
        "Select a graphics setting first" => "请先选择一个图形设置",
        "Quick Settings favorites updated" => "已更新常用设置",
        "Select again to confirm, or Back to cancel" => "再次选择以确认，按返回取消",
        "No saved settings here yet" => "此栏尚未保存方案",
        "Settings saved" => "设置已保存",
        "Restored opening value" => "已还原为打开菜单时的值",
        "Section reset. Ctrl + Z to undo." => "已重置当前分组。按 Ctrl + Z 撤销。",
        "Caps at 30 real FPS and disables frame generation; the best tier that holds 30 wins." => {
            "关闭帧生成，限制原生帧率为 30 FPS。选择能稳定达到目标的最高画质。"
        }
        "Lower internal resolution and texture detail for throughput. Removes the FPS limit." => {
            "降低内部分辨率和纹理细节，解除帧率上限，优先提升帧率。"
        }
        "Suggested from graphics memory and output size. Restores default texture detail." => {
            "根据显存和输出分辨率推荐画质，纹理细节恢复默认值。"
        }
        "Native render scale and default texture detail. Disables generated frames." => {
            "使用原生渲染比例和默认纹理细节，关闭帧生成。"
        }
        "Keep your output resolution. Disable upscaling, neural rendering and generated frames." => {
            "保留输出分辨率，关闭超分辨率、神经渲染和帧生成。"
        }
        "Remove the cap and disable generated frames. Reflex requires compatible hardware." => {
            "解除帧率上限并关闭帧生成。Reflex 需要兼容的硬件。"
        }
        "Caps at 60 real FPS and disables frame generation; the best tier that holds 60 (never a frame under 30) wins." => {
            "关闭帧生成，限制原生帧率为 60 FPS。选择能稳定达到 60 且不低于 30 FPS 的最高画质。"
        }
        "Apply now: sets this goal's settings without testing. Ctrl + Z undoes." => {
            "立即应用：不经测试直接使用推荐设置。按 Ctrl + Z 撤销。"
        }
        "Six settings slots, separate from player saves. Loading imports shareable graphics and controls. Duplicate writes to the next slot. Existing slots require confirmation." => {
            "可保存 6 份配置，与游戏存档相互独立。载入时导入可共享的画面和控制设置。复制到下一栏时，如已有配置将先要求确认。"
        }
        "Opening values are shown. Select one to restore it without changing other settings." => {
            "这里显示打开菜单时的值。选择单项即可恢复，不影响其他设置。"
        }
        "Type letters, spaces or numbers. Enter saves. Esc cancels." => {
            "输入字母、空格或数字。回车保存，Esc 取消。"
        }
        "Use F1 to return to the game. F3 displays performance statistics." => {
            "按 F10 返回游戏，按 F9 切换性能显示。"
        }
        "Hold L3 (left stick click) for fullscreen preview. Hold R3 (right stick click) to compare live graphics with the last edit. Undo and Redo are rows in this list. View goes back from these tools." => {
            "按住 L3 全屏预览，按住 R3 对比上次修改前后的画面。可在列表中撤销或重做。按查看键返回。"
        }
        "Hold V for fullscreen preview. Hold B to compare live graphics with the last edit. Ctrl + Z / Y undoes or redoes graphics changes. T opens these tools." => {
            "按住 V 全屏预览，按住 B 对比上次修改前后的画面。Ctrl + Z 撤销，Ctrl + Y 重做，按 T 打开工具。"
        }
        "View / Back / Select" => "查看 / 返回 / 选择",
        "Menu / Start" => "菜单 / 开始",
        "LS (left stick click)" => "按下左摇杆",
        "RS (right stick click)" => "按下右摇杆",
        "D-pad up" => "方向键上",
        "D-pad down" => "方向键下",
        "D-pad left" => "方向键左",
        "D-pad right" => "方向键右",
        "R4 / right back paddle" => "R4 / 右背键",
        "L4 / left back paddle" => "L4 / 左背键",
        "PR / second right paddle" => "PR / 右背键 2",
        "PL / second left paddle" => "PL / 左背键 2",
        "What limits the frames" => "帧率受限原因",
        "Not known yet" => "正在采样…",
        "Close other programs, or make room for the page file" => "关闭其他程序或增大分页文件",
        "It passes by itself" => "编译完成后会自动恢复",
        "A lower frame generation, or \"Stay under the screen's rate\" off" => {
            "降低插帧倍率，或关闭刷新率限制"
        }
        "Set a higher limit" => "请调高帧率上限",
        "A lower render size or upscaler mode, or less ray tracing" => {
            "降低渲染分辨率、超分档位或光追负载"
        }
        "A lower render size helps a little, frame generation more" => {
            "降低分辨率提升有限，可考虑帧生成"
        }
        "Frame generation, or fewer programs beside the game; a lower render size will not help" => {
            "减少后台程序或使用帧生成，降低分辨率帮助不大"
        }
        "Lower textures, a higher memory limit, or close what else uses the card" => {
            "降低纹理质量或关闭其他占用显存的程序"
        }
        "Turn on XMP or EXPO in the BIOS" => "检查 BIOS 中的 XMP 或 EXPO 设置",
        _ => s,
    }
}
