"""Additional Simplified Chinese messages for the pinned native settings UI."""
import re


def localize(catalog):
    updates = {}

    def group(prefix, **items):
        for key, value in items.items():
            updates[prefix + key] = value

    def setting(key, name, help_text):
        group("look.start." + key + ".", label=name, about=help_text)

    group("look.section.", key_strength="键鼠按压力度", vibration="手柄振动",
          pad_bindings="手柄按键", screenshots="截图", hud="游戏界面（HUD）")
    group("look.bind.", lt_strength_down="减小左扳机力度", lt_strength_up="增大左扳机力度",
          rt_strength_down="减小右扳机力度", rt_strength_up="增大右扳机力度",
          trigger_strength_down="减小双扳机力度", trigger_strength_up="增大双扳机力度", screenshot="截图")
    group("look.strength.", note="扳机力度：左 {0}  右 {1}")
    for side, trigger, usage in (("lt", "左", "瞄准、刹车、飞机减速"), ("rt", "右", "射击、油门、飞机加速")):
        setting(side + "_strength", trigger + "扳机按键力度",
                f"按住映射到{trigger}扳机的键盘或鼠标按键时，用于{usage}。100% 为按到底，60% 为按下六成。不影响实体手柄，立即生效。")
    setting("strength_step", "扳机力度步长", "用快捷键增减双扳机力度时，每次调整的幅度。可在下方绑定按键，调整后屏幕上方会显示新数值。")
    setting("vibration_strength", "握把振动强度", "调整握把振动，包括 DualSense 触觉反馈。100% 保持原强度，0% 关闭。立即生效。")
    setting("trigger_vibration_strength", "扳机振动强度", "调节 Xbox 与 DualSense 的扳机振动。100% 保持原强度，0% 关闭。DualSense 扳机阻力单独设置。立即生效。")
    setting("vibration_game", "游戏原生振动", "包括握把、扳机振动和 DualSense 触觉反馈。关闭后仅保留下方的载具反馈。立即生效。")
    for key, label, what in (
        ("braking", "刹车", "制动时左扳机轻微振动，急刹触发 ABS 时产生脉冲"),
        ("traction", "打滑与漂移", "起步空转或漂移时右扳机振动"),
        ("shifts", "换挡", "每次升挡时右扳机短促振动"),
        ("damage", "引擎损坏", "引擎严重受损时，加油会使右扳机振动"),
        ("crashes", "碰撞", "撞击导致急减速时双扳机振动"),
        ("landings", "落地", "车辆腾空后落地时双扳机振动"),
    ):
        setting("vibration_" + key, "载具反馈：" + label, f"Xbox 手柄：{what}。立即生效。")
    setting("supersampling", "超级采样",
            "以高于窗口的分辨率渲染，再缩小到窗口大小，减少锯齿和闪烁。1440p 的 1.5 倍或 1080p 的 2 倍均为 4K，开销也接近 4K。仅适用于 16:9，上限为 3840×2160（Series S 为 2560×1440）。可与 DLSS、DLAA、原生分辨率、HDR 和内置帧生成配合使用，不支持 Streamline 帧生成。F9 详细档可查看输出与窗口尺寸。重启生效。")
    setting("screenshot_folder", "截图保存位置",
            r"选择按 F12 或用手柄截图时的保存位置：程序目录下的 screenshots、图片\Darner 或视频\Captures。也可用 DARNER_SCREENSHOT_DIR 指定文件夹。立即生效。")
    group("look.shot_folder.", darner="程序截图目录", pictures=r"图片\Darner", captures=r"视频\Captures")
    setting("hdr_max_nits", "HDR 峰值亮度", "以尼特为单位设置屏幕最高亮度。自动模式读取屏幕信息。高光过曝或偏暗时可手动设置。重启生效。")
    group("look.start.hdr_paper_white.", label="HDR 界面白色亮度")
    group("look.start.rrb.", label="反向 ReBAR")
    setting("record_side", "提升渲染线程优先级", "让渲染和命令录制线程以最高优先级运行。部分电脑可提升帧率，但繁忙场景可能挤占音频线程，造成爆音。默认关闭，重启生效。")
    for k in catalog:
        if re.fullmatch(r"look\.nits\.\d+", k):
            updates[k] = k.split(".")[-1] + " 尼特"
    group("perf.", window="窗口", supersampling="超级采样")
    group("look.home_folder.", label="原生版数据目录")
    group("screenshot.", saved="截图已保存：{0}")
    group("trainer.all_off.", label="关闭全部辅助", about="立即关闭并保存所有单机辅助开关，下次启动也会保持关闭。保留已设的快捷键。")
    group("trainer.fold.", weapons="{0} 件武器 · {1} 项设置")
    group("trainer.weapons.", handguns="手枪", smgs="冲锋枪", shotguns="霰弹枪", assault_rifles="突击步枪",
          tactical_rifles="战术步枪", sniper_rifles="狙击步枪", lmgs="机枪", launchers="发射器",
          throwables="投掷物", melee="近战武器", tools="工具", how="左右切换武器，按回车或点击获取。",
          about="将所选武器和弹药加入武器轮盘。", note="正在添加 {0}…")
    group("trainer.done.", all_off="已关闭全部单机辅助。", weapon_given="武器已加入轮盘。",
          weapon_refused="未能添加武器。你可能已有该武器，或同类武器携带量已达上限。")
    group("look.padbind.button.", a="A / 叉键", b="B / 圆圈键", x="X / 方块键", y="Y / 三角键",
          ls="按下左摇杆（L3）", rs="按下右摇杆（R3）", up="方向键上", down="方向键下",
          left="方向键左", right="方向键右", view="查看 / 返回（PS：按下触摸板）",
          menu="菜单 / 开始 / 选项", create="创建 / 分享（PlayStation）",
          touchpad="按下触摸板（PlayStation）", guide="导航键 / PS 键", misc="分享（Xbox）/ 静音（DualSense）",
          paddle_l1="左背键 1（Elite P3 / Edge 左背键）", paddle_l2="左背键 2（Elite P4 / Edge 左 Fn）",
          paddle_r1="右背键 1（Elite P1 / Edge 右背键）", paddle_r2="右背键 2（Elite P2 / Edge 右 Fn）")
    group("look.padbind.action.", default="默认", first_person="切换第一 / 第三人称", macro="宏 {0}",
          menu="设置菜单（F10）", none="无操作", pad="模拟 {0}", stats_panel="性能面板（F9）", screenshot="截图")
    group("look.padbind.find.", label="查找按键", value="回车后按手柄键",
          about="按回车后按下手柄上的任意键，即可跳到对应设置。按 Esc 或等待 10 秒取消。",
          found="{0}：左右选择功能，或按回车打开列表。", listening="请按手柄按键，Esc 取消。",
          none="未检测到手柄按键。", press="请按手柄按键…", tag="请按键")
    group("look.padbind.", about="选择按键功能。默认保留游戏操作；改为菜单操作、宏或其他按键后，按住时不再触发原操作。",
          extra_note="背键、导航键、分享和静音键需要 SDL3 或直连的 PlayStation 手柄；XInput 不支持。",
          while_menu="设置菜单打开时，只响应菜单按键，避免与游戏操作冲突。",
          macro_bad="宏 {0} 格式错误，未执行。详见日志：{1}",
          macro_empty="宏 {0} 为空，请写入 settings.ini，例如 macro_{0} = lb 400, lb+a 100",
          macro_is="宏 {0}：{1}", not_saved="本次绑定仅在退出前有效，未能保存 settings.ini（{0}）。",
          saved="立即生效，保存在 settings.ini 的 [controller] 段。宏对应 macro_1 至 macro_4。")
    group("look.padmap.", label="映射手柄按键", default="手柄默认布局", mapped="已映射",
          about="通用 HID 手柄按键错位时，按回车并按提示逐个按键。扳机和方向键正常时可跳过，另支持四个扩展键。按退格或等 8 秒跳过，回车保存并结束，Esc 取消。在本行按空格或手柄 X 恢复默认布局。",
          press="请按 {0}（{1}/20）", prompt="请按手柄上的 {0}（{1}/20）。退格或等待跳过，回车保存并结束，Esc 取消。",
          taken="此键已分配给 {0}。请为 {1} 换一个按键，或等待跳过。",
          done="手柄映射已保存至 controls.ini：{0}，立即生效。",
          env_wins="已保存至 controls.ini（{0}）。启动参数 DARNER_PAD_BUTTONS 优先，移除后才会使用此映射。",
          cancelled="未更改手柄映射。", reset="已恢复手柄默认布局。",
          no_pad="未检测到需要映射的通用 HID 手柄。Xbox、PlayStation 及 SDL 识别的手柄使用各自的布局。",
          saved="保存至 controls.ini 的 pad_buttons。",
          now="当前：{0}（依次为 A、B、X、Y、LB、RB、LT、RT、查看、菜单、LS、RS、方向键和扩展键；0 表示未分配）。",
          not_saved="未能保存手柄映射：{0}")
    group("look.text_box.", pad="方向键移动 · A 输入 · X 删除 · Y 空格 · LB 大小写 · RB 完成 · B 取消",
          keys="输入文字或点击按键 · 回车完成 · Esc 取消 · 退格删除 · Ctrl+V 粘贴")
    for key, value in updates.items():
        fields = lambda s: sorted(re.findall(r"\{[^{}]+\}", s))
        if key not in catalog or fields(catalog[key]) != fields(value):
            raise ValueError(f"Translation key or placeholders changed: {key}")
    catalog.update(updates)
