//! In-process display language. Protocol text and saved option values are kept in English.

use std::borrow::Cow;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const LANGUAGE: &str = "KN_LANGUAGE";

struct Catalog {
    tag: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    messages: &'static [(&'static str, &'static str)],
}

impl Catalog {
    fn message(&self, key: &str) -> Option<&'static str> {
        let index = self.messages.binary_search_by_key(&key, |&(key, _)| key).ok()?;
        Some(self.messages[index].1)
    }
}

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

const UNSET: usize = usize::MAX;
static SELECTED: AtomicUsize = AtomicUsize::new(UNSET);

fn find_index(tag: &str) -> Option<usize> {
    let tag = tag.trim().split(['.', '@']).next().unwrap_or_default();
    let tag = if tag.contains('_') { Cow::Owned(tag.replace('_', "-")) } else { Cow::Borrowed(tag) };
    let mut candidate = tag.as_ref();
    loop {
        if let Some(index) = CATALOGS
            .iter()
            .position(|locale| {
                locale.tag.eq_ignore_ascii_case(candidate)
                    || locale.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(candidate))
            })
        {
            return Some(index);
        }
        (candidate, _) = candidate.rsplit_once('-')?;
    }
}

pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATALOGS.iter().map(|locale| (locale.tag, locale.name))
}

pub fn language_tag(tag: &str) -> Option<&'static str> {
    find_index(tag).map(|idx| CATALOGS[idx].tag)
}

pub fn language_name(tag: &str) -> Option<&'static str> {
    find_index(tag).map(|idx| CATALOGS[idx].name)
}

fn select_index<T: AsRef<str>>(
    explicit: Option<&str>,
    env: Option<&str>,
    system: impl IntoIterator<Item = T>,
) -> usize {
    fn non_empty(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|tag| !tag.is_empty())
    }
    // English unless a language is asked for; `auto` or `system` asks for the OS language.
    let idx = match non_empty(explicit).or_else(|| non_empty(env)) {
        Some(tag) if !tag.eq_ignore_ascii_case("auto") && !tag.eq_ignore_ascii_case("system") => find_index(tag),
        Some(_) => system.into_iter().find_map(|tag| find_index(tag.as_ref())),
        None => Some(ENGLISH),
    };
    idx.unwrap_or(ENGLISH)
}

pub fn initialize(explicit: Option<&str>) {
    let specified = explicit.map(str::trim).filter(|tag| !tag.is_empty());
    let env = specified.is_none().then(|| crate::env::var(LANGUAGE).ok()).flatten();
    let system = std::iter::once_with(system_languages).flatten();
    let idx = select_index(specified, env.as_deref(), system);
    SELECTED.store(idx, Ordering::Release);
}

/// Switches the active language at runtime (for example from the F10 settings menu).
/// `None` is English (the default); `"auto"` or `"system"` the OS language.
pub fn set_language(tag: Option<&str>) {
    let idx = match tag.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) if !t.eq_ignore_ascii_case("auto") && !t.eq_ignore_ascii_case("system") => {
            find_index(t).unwrap_or(ENGLISH)
        }
        Some(_) => system_languages().into_iter().find_map(|t| find_index(&t)).unwrap_or(ENGLISH),
        None => ENGLISH,
    };
    SELECTED.store(idx, Ordering::Release);
}

#[cfg(windows)]
fn system_languages() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, names: *mut u16, size: *mut u32) -> i32;
    }

    const MUI_LANGUAGE_NAME: u32 = 8;
    let (mut count, mut size) = (0, 0);
    // SAFETY: a null buffer queries the required count of UTF-16 units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut size) } == 0 {
        return Vec::new();
    }
    let mut names = vec![0; size as usize];
    // SAFETY: the UTF-16 output buffer contains size units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut size) } == 0 {
        return Vec::new();
    }
    names
        .split(|&unit| unit == 0)
        .take_while(|tag| !tag.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(not(windows))]
fn system_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|tag| !tag.is_empty()))
        .into_iter()
        .collect()
}

fn current_catalog() -> &'static Catalog {
    let idx = SELECTED.load(Ordering::Acquire);
    if idx < CATALOGS.len() {
        &CATALOGS[idx]
    } else {
        &CATALOGS[ENGLISH]
    }
}

pub fn language() -> &'static str {
    current_catalog().tag
}

pub fn lookup(key: &str) -> Option<&'static str> {
    lookup_in(current_catalog(), key)
}

pub fn text(key: &str) -> &str {
    lookup(key).unwrap_or(key)
}

fn extra_message(tag: &str, key: &str) -> Option<&'static str> {
    match tag {
        "zh-CN" => match key {
            "menu.page.controls" => Some("控制"),
            "menu.page_about.controls" => {
                Some("键鼠视角、瞄具缩放与载具操控选项（自动保存至 controls.ini）")
            }
            "menu.default.titles_own" => Some("游戏默认"),
            "menu.unit.seconds" => Some("秒"),
            "menu.choice.uncap" | "menu.choice.unlimited" => Some("不限帧率"),
            "menu.choice.fsr_4" => Some("FSR 4.1.2 (画质优先)"),
            "menu.choice.fsr_3_1" => Some("FSR 3.1.6 (高帧率模式)"),
            "menu.default.fsr_version" => Some("自动 (RDNA 4 用 4.1.2，其余 3.1.6)"),
            "setting.rumble_strength.label" => Some("手柄震动强度"),
            "setting.rumble_strength.about" => {
                Some("实时缩放手柄握把与 DualSense 扳机马达震动强度（关闭至 100%），无需重启立即生效。")
            }
            "setting.ray_tracing.about" => {
                Some("开启时使用硬件光追。关闭时根据屏幕中的光照估算背光面和反射。若启动时已关闭光追，重新开启后请重启游戏。")
            }
            "menu.choice.vr_immersive" => Some("沉浸 6DoF"),
            "menu.choice.vr_screen" => Some("3D 巨幕"),
            "menu.choice.vr_hud_panel" => Some("悬浮面板"),
            "menu.choice.vr_hud_world" => Some("贴合画面"),
            "setting.vr_mode.label" => Some("VR 显示模式"),
            "setting.vr_mode.about" => {
                Some("OpenXR 头显呈现模式（需开启 KN_VR=1）：“沉浸 6DoF”提供全视角立体与头部追踪，“3D 巨幕”在虚拟弧形影院巨幕上呈现立体画面。Ctrl+F11 可实时切换，F11 重新居中。")
            }
            "setting.vr_hands.label" => Some("VR 体感双手与独立举枪"),
            "setting.vr_hands.about" => {
                Some("在沉浸 VR 第一人称且启用体感手柄时，角色双手与持枪姿态实时跟随 6DoF 手柄，射击弹道与准星沿右手柄指向发射。仅支持游戏版本 1.0.2.1。")
            }
            "setting.vr_head_look.label" => Some("VR 头部视角追踪"),
            "setting.vr_head_look.about" => {
                Some("在沉浸 VR 模式下，头显偏航与俯仰 1:1 驱动游戏镜头转向。设为“关”时仅由摇杆或鼠标控制镜头转向。仅支持游戏版本 1.0.2.1。")
            }
            "setting.vr_hud.label" => Some("VR 悬浮 3D 界面"),
            "setting.vr_hud.about" => {
                Some("沉浸 VR 下的界面显示方式：“悬浮面板”将屏幕边缘 HUD 与全屏菜单分离至身前透明悬浮立体面板（世界标记保留在场景中）；“贴合画面”将全部界面保留在场景深度平面。")
            }
            "setting.fov_third_on_foot.label" => Some("视野 (FOV)：第三人称徒步"),
            "setting.fov_third_on_foot.about" => {
                Some("徒步第三人称镜头的 16:9 水平视野角度（80 至 120 度）。“默认”保持游戏原生视野。仅支持游戏版本 1.0.2.1。")
            }
            "setting.fov_third_vehicle.label" => Some("视野 (FOV)：第三人称载具"),
            "setting.fov_third_vehicle.about" => {
                Some("驾驶或乘坐载具时第三人称镜头的 16:9 水平视野角度（80 至 120 度）。“默认”保持游戏原生视野。仅支持游戏版本 1.0.2.1。")
            }
            "setting.fov_first_on_foot.label" => Some("视野 (FOV)：第一人称徒步"),
            "setting.fov_first_on_foot.about" => {
                Some("徒步第一人称视角的 16:9 水平视野角度（80 至 120 度）。“默认”保持游戏原生视野。仅支持游戏版本 1.0.2.1。")
            }
            "setting.fov_first_vehicle.label" => Some("视野 (FOV)：第一人称载具"),
            "setting.fov_first_vehicle.about" => {
                Some("载具内第一人称视角的 16:9 水平视野角度（80 至 120 度）。“默认”保持游戏原生视野。仅支持游戏版本 1.0.2.1。")
            }
            "setting.vignette.label" => Some("画面暗角 (Vignette)"),
            "setting.vignette.about" => {
                Some("画面四角与边缘的渐晕暗角（含瞄准及高速移动时的边缘压暗）。设为“关闭”可立即移除暗角。仅支持游戏版本 1.0.2.1。")
            }
            "setting.depth_of_field.label" => Some("景深 (DoF)"),
            "setting.depth_of_field.about" => {
                Some("游戏的景深背景模糊效果。设为“关”将跳过原地间接合成混合通道，无需重启立即保持远近画面清晰（版本 1.0.2.1）。")
            }
            "setting.draw_scale.label" => Some("绘制距离缩放"),
            "setting.draw_scale.about" => {
                Some("实时缩放物体与草地细节距离（20% 至 150%），并在低于 100% 时提高小物体剔除阈值以降低 CPU 绘制调用。单独设置的细节距离仍优先生效。")
            }
            "setting.crowd_density.label" => Some("人群密度"),
            "setting.crowd_density.about" => {
                Some("实时缩放环境行人与场景人群生成密度（0% 至 150%），有效降低繁华街区的 AI、骨骼蒙皮与绘制 CPU 负载。仅支持游戏版本 1.0.2.1。")
            }
            "setting.traffic_density.label" => Some("车流密度"),
            "setting.traffic_density.about" => {
                Some("实时缩放道路行驶与路边停放车辆的生成密度（0% 至 150%），降低物理模拟与绘制 CPU 负载。仅支持游戏版本 1.0.2.1。")
            }
            "status.population.crowd_unavailable" => Some("当前游戏版本不支持人群密度挂钩。"),
            "status.population.traffic_unavailable" => Some("当前游戏版本不支持车流密度挂钩。"),
            "status.population.unavailable" => Some("当前游戏版本不支持人群与车流密度挂钩。"),
            "setting.mouse_sensitivity.label" => Some("鼠标灵敏度"),
            "setting.mouse_sensitivity.about" => {
                Some("全局鼠标视角转向速度倍率，修改后立即生效并保存至 controls.ini。")
            }
            "setting.aim_sensitivity.label" => Some("右键瞄准灵敏度"),
            "setting.aim_sensitivity.about" => {
                Some("步行时按住右键的视角速度。默认 0.60 倍，调到 1.00 恢复原速。松开右键立即恢复；开镜单独设置。")
            }
            "setting.invert_y.label" => Some("反转鼠标 Y 轴"),
            "setting.invert_y.about" => {
                Some("反转鼠标垂直视角方向（上移低头，下移抬头）。")
            }
            "setting.wheel_invert.label" => Some("反转鼠标滚轮"),
            "setting.wheel_invert.about" => {
                Some("只反转切换和缩放。阅读时上下滚动，未识别可按住 F5 滚动。钓鱼 A/D 控竿，下滚收线，上滚急停；备用 Alt 下滚。")
            }
            "setting.scroll_scope_zoom.label" => Some("滚轮缩放狙击瞄具"),
            "setting.scroll_scope_zoom.about" => {
                Some("使用狙击步枪或精确射手步枪开镜瞄准时，滚动鼠标滚轮可直接放大或缩小瞄具倍率，而不误切武器。仅支持游戏版本 1.0.2.1。")
            }
            "setting.scope_sensitivity.label" => Some("开镜瞄准灵敏度"),
            "setting.scope_sensitivity.about" => {
                Some("使用狙击或精确射手步枪开镜时的额外鼠标转向倍率（在随瞄具放大倍率自动降速的基础上叠加）。")
            }
            "setting.smooth_steering.label" => Some("键盘平滑转向"),
            "setting.smooth_steering.about" => {
                Some("让键盘 A / D 驾驶转向按 120 毫秒指数曲线渐进打满（首帧跨越死区、松开快速回正），避免点按时车轮瞬间打死导致失控。")
            }
            "setting.keyboard_driving.label" => Some("键盘驾驶模式 (W / S)"),
            "setting.keyboard_driving.about" => {
                Some("驾驶汽车、摩托或船只时，W / S 控制油门与刹车（RT / LT），Shift 与 Ctrl 控制车身前倾与后仰。")
            }
            "setting.vehicle_auto_center.label" => Some("载具镜头自动回正"),
            "setting.vehicle_auto_center.about" => {
                Some("载具跟随镜头自动回正模式：“开启”保持原版回正，“自动”在移动鼠标后暂停回正一段时间再平滑回正，“关闭”完全禁用自动回正。游戏中按 F8 可实时切换。")
            }
            "setting.vehicle_auto_center_delay.label" => Some("载具镜头回正延迟"),
            "setting.vehicle_auto_center_delay.about" => {
                Some("当“载具镜头自动回正”设为“自动”时，停止移动鼠标后镜头保持自由视角不回正的等待时长（0.5 秒至 2.5 秒）。")
            }
            "setting.fsr_version.label"
            | "settings.fsr_version.label"
            | "menu.setting.fsr_version.label"
            | "menu.settings.fsr_version.label"
            | "menu.label.fsr_version"
            | "setting.label.fsr_version"
            | "FSR Version"
            | "FSR version" => Some("FSR 版本"),
            "setting.fsr_version.about"
            | "settings.fsr_version.about"
            | "menu.setting.fsr_version.about"
            | "menu.settings.fsr_version.about"
            | "menu.about.fsr_version"
            | "setting.about.fsr_version"
            | "setting.fsr_version.desc"
            | "menu.setting.fsr_version.desc"
            | "AMD FSR upscaler version: default automatically prefers FSR 4.1.2 on supported GPUs (else 3.1.6); switching to 3.1 unlocks ~+4-5 FPS higher performance on RDNA 3 GPUs." => {
                Some("自动优先使用 FSR 4.1.2（不支持时回退 3.1.6），切至 3.1 可在 RDNA 3 显卡释放约 +4~5 FPS 极速性能。")
            }
            "setting.frame_rate.about"
            | "settings.frame_rate.about"
            | "menu.setting.frame_rate.about"
            | "menu.settings.frame_rate.about"
            | "menu.about.frame_rate"
            | "setting.about.frame_rate"
            | "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. uncap is the title's own no-limit (0)." => {
                Some("游戏目标帧率上限：决定游戏请求的帧间隔与游戏时钟最小步长。“不限帧率”对应游戏原生无上限（0）且零帧等待。")
            }
            "menu.page.untested" => Some("引擎画质"),
            "menu.page_about.untested" => {
                Some("按分类筛选与一键预设解锁 77 项底层阴影、体积雾、水面反射与视距参数")
            }
            "menu.choice.custom" => Some("自定义"),
            "menu.choice.special" => Some("特殊"),
            "menu.note.preset_some_next_start" => {
                Some("预设已保存：实时参数即将生效，涉及显存池重载的项将在下次启动生效。")
            }
            "setting.start_reason.pool_resize" => {
                Some("涉及模拟与几何池大小，将在下次启动时安全生效以避免运行中重载崩溃")
            }
            "setting.start_reason.rt_local_shadows" => {
                Some("需在下次启动重建渲染器资源后生效")
            }
            "setting.taa.about" => {
                Some("游戏的时间性抗锯齿：0 为关闭，大于 0 为开启。在 DLSS 与 FSR 超分模式下，游戏已原生走 FidelityFX 超分路径而非内置 TAA2 通道，请保持“默认”（游戏原值）以保留正确的亚像素抖动与反射时序累积。")
            }
            "setting.engine_filter.label" => Some("画质分类筛选"),
            "setting.engine_filter.about" => {
                Some("按渲染子系统筛选下方列表（阴影光追、光照体积雾、水面反射、视距植被、材质流式、特效毛发），免去在全部参数中长距离翻找。")
            }
            "setting.engine_preset.label" => Some("一键引擎画质预设"),
            "setting.engine_preset.about" => {
                Some("一键切换全局画质档位并保存 settings.ini：主机原版还原 Series X；高帧优先显著降 GPU 负载；PC 高画质与极致拉满解锁高分反射与远景。")
            }
            "menu.engine_filter.all" => Some("全部 ({0} 项)"),
            "menu.engine_filter.shadows" => Some("阴影与光追"),
            "menu.engine_filter.lighting" => Some("光照与体积雾"),
            "menu.engine_filter.water" => Some("水面与反射"),
            "menu.engine_filter.detail" => Some("视距与植被"),
            "menu.engine_filter.textures" => Some("材质与流式"),
            "menu.engine_filter.effects" => Some("特效、毛发与管线"),
            "menu.engine_preset.custom" => Some("自定义 / 当前"),
            "menu.engine_preset.series_x" => Some("主机原版 (Series X)"),
            "menu.engine_preset.fps_boost" => Some("高帧优先 (FPS Boost)"),
            "menu.engine_preset.pc_high" => Some("均衡高画质 (PC High)"),
            "menu.engine_preset.pc_ultra" => Some("极致拉满 (PC Ultra+)"),
            // Engine Graphics Studio descriptions (Shadows & RT)
            "setting.directional_shadow_quality.about" => {
                Some("太阳主光源级联阴影贴图分辨率与级联精度。调低可减轻 GPU 阴影渲染负载（Series X 默认：高）。")
            }
            "setting.local_shadow_quality.about" => {
                Some("路灯、车灯与室内点光源的局部阴影精度。夜间场景调低可显著节省 GPU 开销（Series X 默认：高）。")
            }
            "setting.shadow_soft_shadows.about" => {
                Some("阴影边缘半影柔化滤波品质。调至中或低可减少像素着色器采样开销（Series X 默认：高）。")
            }
            "setting.directional_screen_space_shadow_quality.about" => {
                Some("近景微小接缝与植被根部的太阳屏幕空间接触阴影。主机默认关闭以省 GPU，设为 2~3 可增强立体感（Series X 默认：0）。")
            }
            "setting.world_height_shadow_quality.about" => {
                Some("远山与大地形的高度图长距投影。主机默认关闭，设为 2~3 可强化日出日落山体阴影层次（Series X 默认：0）。")
            }
            "setting.shadow_alpha_shadow_quality.about" => {
                Some("铁丝网、树叶等镂空半透明物体的阴影精度。调低可节省树林场景 GPU 开销（Series X 默认：中）。")
            }
            "setting.shadow_grass_shadows.about" => {
                Some("地表草丛投射的自身微阴影。郊外草地掉帧时调至低可明显减轻 GPU 负担（Series X 默认：中）。")
            }
            "setting.shadow_long_shadows.about" => {
                Some("黄昏与黎明低角度太阳的超远拉长阴影开关。开启后晨昏光影氛围更真实（Series X 默认：关）。")
            }
            "setting.rt_directional_shadows.about" => {
                Some("太阳阴影的光线追踪半影精度（需开启 DXR 光追）。调低可减轻光追计算开销（Series X 默认：高）。")
            }
            "setting.rt_local_shadows.about" => {
                Some("局部灯光的光线追踪阴影精度（需开启 DXR 光追）。夜间灯光密集处调低可提帧（Series X 默认：高）。")
            }
            "setting.bvh_quality.about" => {
                Some("光线追踪加速结构（BVH）覆盖几何精度。调低可同时减轻 CPU 构建与 GPU 遍历负载（Series X 默认：高）。")
            }
            "setting.global_illumination_quality.about" => {
                Some("漫反射间接光照与环境光反弹品质，决定室内与背光面的自然明暗层次（Series X 默认：高）。")
            }
            // Engine Graphics Studio descriptions (Lighting & Volumetrics)
            "setting.lighting_quality.about" => {
                Some("直接光源着色、高光与衰减计算品质。调高可改善夜间霓虹与车灯层次（Series X 默认：中）。")
            }
            "setting.volumetrics_quality.about" => {
                Some("体积雾、云雾与丁达尔光束步进精度。保持“默认”可保留主机原生自定义档位，调至中可大幅释放 GPU 算力（Series X 默认：自定义）。")
            }
            "setting.volumetrics_lighting_quality.about" => {
                Some("局部灯光照亮浓雾与烟尘的散射精度。夜间大雾掉帧时调低收益显著（Series X 默认：中）。")
            }
            "setting.volumetrics_raymarch_resolution_unclamped.about" => {
                Some("解除体积雾光线步进的半分辨率限制。开启极耗 GPU 算力，仅建议旗舰显卡使用（Series X 默认：关）。")
            }
            "setting.alpha_transmission.about" => {
                Some("阳光穿透树叶、布料与薄材质的透射背光效果。调低可略省植被像素开销（Series X 默认：高）。")
            }
            "setting.timecycle_quality.about" => {
                Some("昼夜天气循环的大气散射与天空色彩渐变精细度。调高可增强晨昏天空质感（Series X 默认：中）。")
            }
            // Engine Graphics Studio descriptions (Water & Reflections)
            "setting.water_quality.about" => {
                Some("海洋与湖泊整体着色品质。保持“默认”可保留主机原生自定义档位，水上场景 GPU 吃紧时可降至高（Series X 默认：自定义）。")
            }
            "setting.water_lighting_quality.about" => {
                Some("水体折射、水下次表面散射与高光精度。调低可减轻大面积水域 GPU 压力（Series X 默认：高）。")
            }
            "setting.water_reflection_res_x.about" => {
                Some("水面平面反射渲染目标横向像素宽度。降为 256 提帧，升至 1024/2048 水面倒影更清晰（Series X 默认：512）。")
            }
            "setting.water_reflection_res_y.about" => {
                Some("水面平面反射渲染目标纵向像素高度，建议保持为反射宽度的一半（Series X 默认：256）。")
            }
            "setting.water_reflection_ssr.about" => {
                Some("水面屏幕空间反射（SSR）补充细节。关闭可省 GPU，但近岸高频倒影会减弱（Series X 默认：开）。")
            }
            "setting.water_simulation_quality.about" => {
                Some("船只尾流与水体交互物理网格模拟精度。调低可减轻水域 GPU 计算开销（Series X 默认：高）。")
            }
            "setting.water_surface_wave_sim_quality.about" => {
                Some("海浪与涟漪动态波浪谱模拟精度，决定海面浪花起伏细节（Series X 默认：高）。")
            }
            "setting.water_tessellation_quality.about" => {
                Some("近处海浪几何曲面细分密度。主机默认为低，调高可让立体波浪轮廓更圆滑（Series X 默认：低）。")
            }
            "setting.mirror_quality.about" => {
                Some("室内镜子与车辆后视镜的反射渲染品质。调低可减轻车内视角 GPU 与 CPU 绘制开销（Series X 默认：高）。")
            }
            "setting.reflection_quality.about" => {
                Some("车身漆面、湿滑路面与玻璃幕墙的环境反射品质。雨夜城市场景对 GPU 影响明显（Series X 默认：高）。")
            }
            "setting.ssro_sample_count.about" => {
                Some("屏幕空间反射与环境光遮蔽每像素采样数。设为 1 提帧，设为 4 噪点更少更细腻（Series X 默认：2）。")
            }
            // Engine Graphics Studio descriptions (Detail & Foliage)
            "setting.lod_scale.about" => {
                Some("建筑、地形与道具的高模切换距离倍率。调低显著省 CPU 绘制调用，调至 1.5 远景更扎实（Series X 默认：1）。")
            }
            "setting.grass_lod.about" => {
                Some("地表草丛铺设半径缩放。郊外草地同时吃 GPU 与 CPU，降至 0.75 可立竿见影提帧（Series X 默认：1）。")
            }
            "setting.small_cull_threshold.about" => {
                Some("远距离细碎杂物（垃圾、石块）的像素剔除阈值。调大至 2 可跳过微小碎物绘制以省 CPU（Series X 默认：1）。")
            }
            "setting.tree_quality.about" => {
                Some("树木枝叶模型层级与风吹着色品质。调高可减少中远景树冠形态跳变（Series X 默认：中）。")
            }
            "setting.tree_tessellation_enabled.about" => {
                Some("近景树干与树皮硬件曲面细分立体凹凸。主机默认关闭，高配显卡开启后近景树皮更立体（Series X 默认：关）。")
            }
            "setting.imposter_quality.about" => {
                Some("超远景建筑与树木平面替身（Imposter）贴图与着色精度。调高可改善远方天际线观感（Series X 默认：中）。")
            }
            "setting.vehicle_lod_bias.about" => {
                Some("道路车辆切换低模的距离偏移。负值更早降级省 CPU，正值保持更远车体细节（Series X 默认：0）。")
            }
            "setting.vehicle_hd_count.about" => {
                Some("同屏保持最高精度内饰与车体模型的载具上限。调至 4~6 车流更精致但增加 CPU 与显存开销（Series X 默认：2）。")
            }
            "setting.tex_lod_scale_global.about" => {
                Some("全局所有材质切换高清贴图的距离倍率。大显存显卡可适度调高，8GB 显卡建议保持 1（Series X 默认：1）。")
            }
            // Engine Graphics Studio descriptions (Textures & Streaming)
            "setting.texture_streaming_quality.about" => {
                Some("流式贴图加载器缓冲策略品质。8GB 显卡建议保持中以避免显存换页抖动（Series X 默认：中）。")
            }
            "setting.max_tex_upgrades_per_frame.about" => {
                Some("每帧最多上传并升级到高清层级的贴图数量。高速驾车贴图加载慢时可提至 10~20（Series X 默认：5）。")
            }
            "setting.vehicle_max_texture_quality.about" => {
                Some("车辆涂装、内饰与仪表盘允许加载的最高贴图精度（Series X 默认：超高）。")
            }
            "setting.ped_max_texture_quality.about" => {
                Some("角色与路人皮肤、服装允许加载的最高贴图精度（Series X 默认：超高）。")
            }
            "setting.ped_prop_max_texture_quality.about" => {
                Some("路人眼镜、帽子、背包等配饰允许加载的最高贴图精度（Series X 默认：超高）。")
            }
            "setting.weapon_max_texture_quality.about" => {
                Some("枪械金属刻字与木纹贴图上限。第一人称与举枪特写建议调至高或超高（Series X 默认：中）。")
            }
            "setting.decoration_resolution_shift.about" => {
                Some("路面标线与墙面装饰贴图的降采样级数（0 为满清原图，调大省显存但变模糊，Series X 默认：0）。")
            }
            "setting.manual_mip_bias.about" => {
                Some("全局纹理 Mipmap 锐度偏移：设为 -0.5 可显著增强远景路面与墙体纹理清晰度（Series X 默认：0）。")
            }
            // Engine Graphics Studio descriptions (Effects, Hair & GPU)
            "setting.particle_quality.about" => {
                Some("爆炸烟火、尾气、水花与尘土粒子密度及着色精度。激烈交火掉帧时调低可明显省 GPU（Series X 默认：中）。")
            }
            "setting.tessellation.about" => {
                Some("地形车辙、砖石与置换表面的硬件曲面细分精度。调低可减轻几何管线负载（Series X 默认：高）。")
            }
            "setting.decal_quality.about" => {
                Some("弹孔、血迹、轮胎印与墙面贴花的保留数量与着色精度（Series X 默认：高）。")
            }
            "setting.deepsurface_quality.about" => {
                Some("泥地、沙地与积雪受车轮及脚步挤压凹陷变形的交互精度（Series X 默认：高）。")
            }
            "setting.pom_quality.about" => {
                Some("砖墙与卵石路面的视差遮蔽凹凸贴图（POM）采样深度。调高立体感更强，调低省像素算力（Series X 默认：中）。")
            }
            "setting.damage_models_enabled.about" => {
                Some("车辆碰撞钣金变形与物件破碎损毁网格开关。保持开启还原真实车损表现（Series X 默认：开）。")
            }
            "setting.lens_flares_screen_res_div_exponent.about" => {
                Some("强光镜头光晕渲染分辨率降级指数（0 全清最耗 GPU，2 为四分之一分辨率，Series X 默认：2）。")
            }
            "setting.subsurface_scatter_quality.about" => {
                Some("角色面部与皮肤次表面散射透光质感。过场特写调高更自然真实（Series X 默认：中）。")
            }
            "setting.hair_simulation_quality.about" => {
                Some("角色发丝与胡须物理摆动与着色精度。较吃 GPU 计算，调至中可稳定特写帧率（Series X 默认：高）。")
            }
            "setting.hair_gpu_memory_budget.about" => {
                Some("毛发渲染分配的显存缓冲档位。8GB 显卡若显存吃紧可降至中（Series X 默认：高）。")
            }
            "setting.fur_display_quality.about" => {
                Some("动物皮毛与服饰毛领层叠渲染细节。野外动物较多时调低可省 GPU（Series X 默认：中）。")
            }
            "setting.async_compute_enabled.about" => {
                Some("允许引擎将阴影、体积雾等计算任务并行派发至 GPU 异步计算队列。现代显卡建议保持开启（Series X 默认：开）。")
            }
            "setting.transfer_queues_enabled.about" => {
                Some("允许引擎使用独立 DMA 传输队列后台上传流式资源。建议保持开启以减少主队列阻塞（Series X 默认：开）。")
            }
            "setting.vrs_enabled.about" => {
                Some("可变速率着色（VRS）。开启可在低对比区降低着色率省 GPU，但可能略微降低画面锐度（Series X 默认：关）。")
            }
            "setting.map_msaa.about" => {
                Some("暂停菜单地图界面的多重采样抗锯齿开关（Series X 默认：关）。")
            }
            _ => None,
        },
        "zh-TW" => match key {
            "menu.page.controls" => Some("控制"),
            "menu.page_about.controls" => {
                Some("鍵鼠視角、瞄具縮放與載具操控選項（自動儲存至 controls.ini）")
            }
            "menu.default.titles_own" => Some("遊戲預設"),
            "menu.unit.seconds" => Some("秒"),
            "menu.choice.uncap" | "menu.choice.unlimited" => Some("不限幀率"),
            "menu.choice.fsr_4" => Some("FSR 4.1.2 (畫質優先)"),
            "menu.choice.fsr_3_1" => Some("FSR 3.1.6 (高幀率模式)"),
            "menu.default.fsr_version" => Some("自動 (RDNA 4 用 4.1.2，其餘 3.1.6)"),
            "setting.rumble_strength.label" => Some("手把震動強度"),
            "setting.rumble_strength.about" => {
                Some("即時縮放手把握把與 DualSense 扳機馬達震動強度（關閉至 100%），無需重啟立即生效。")
            }
            "setting.ray_tracing.about" => {
                Some("開啟時使用硬體光追。關閉時根據畫面中的光照估算背光面與反射。若啟動時已關閉光追，重新開啟後請重啟遊戲。")
            }
            "menu.choice.vr_immersive" => Some("沉浸 6DoF"),
            "menu.choice.vr_screen" => Some("3D 巨幕"),
            "menu.choice.vr_hud_panel" => Some("懸浮面板"),
            "menu.choice.vr_hud_world" => Some("貼合畫面"),
            "setting.vr_mode.label" => Some("VR 顯示模式"),
            "setting.vr_mode.about" => {
                Some("OpenXR 頭顯呈現模式（需開啟 KN_VR=1）：「沉浸 6DoF」提供全視角立體與頭部追蹤，「3D 巨幕」在虛擬弧形劇院巨幕上呈現立體畫面。Ctrl+F11 可即時切換，F11 重新置中。")
            }
            "setting.vr_hands.label" => Some("VR 體感雙手與獨立舉槍"),
            "setting.vr_hands.about" => {
                Some("在沉浸 VR 第一人稱且啟用體感手把時，角色雙手與持槍姿態即時跟隨 6DoF 手把，射擊彈道與準星沿右手把指向發射。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.vr_head_look.label" => Some("VR 頭部視角追蹤"),
            "setting.vr_head_look.about" => {
                Some("在沉浸 VR 模式下，頭顯偏航與俯仰 1:1 驅動遊戲鏡頭轉向。設為「關」時僅由搖桿或滑鼠控制鏡頭轉向。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.vr_hud.label" => Some("VR 懸浮 3D 介面"),
            "setting.vr_hud.about" => {
                Some("沉浸 VR 下的介面顯示方式：「懸浮面板」將螢幕邊緣 HUD 與全螢幕選單分離至身前透明懸浮立體面板（世界標記保留在場景中）；「貼合畫面」將全部介面保留在場景深度平面。")
            }
            "setting.fov_third_on_foot.label" => Some("視野 (FOV)：第三人稱徒步"),
            "setting.fov_third_on_foot.about" => {
                Some("徒步第三人稱鏡頭的 16:9 水平視野角度（80 至 120 度）。「預設」保持遊戲原生視野。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.fov_third_vehicle.label" => Some("視野 (FOV)：第三人稱載具"),
            "setting.fov_third_vehicle.about" => {
                Some("駕駛或乘坐載具時第三人稱鏡頭的 16:9 水平視野角度（80 至 120 度）。「預設」保持遊戲原生視野。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.fov_first_on_foot.label" => Some("視野 (FOV)：第一人稱徒步"),
            "setting.fov_first_on_foot.about" => {
                Some("徒步第一人稱視角的 16:9 水平視野角度（80 至 120 度）。「預設」保持遊戲原生視野。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.fov_first_vehicle.label" => Some("視野 (FOV)：第一人稱載具"),
            "setting.fov_first_vehicle.about" => {
                Some("載具內第一人稱視角的 16:9 水平視野角度（80 至 120 度）。「預設」保持遊戲原生視野。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.vignette.label" => Some("畫面暗角 (Vignette)"),
            "setting.vignette.about" => {
                Some("畫面四角與邊緣的漸暈暗角（含瞄準及高速移動時的邊緣壓暗）。設為「關閉」可立即移除暗角。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.depth_of_field.label" => Some("景深 (DoF)"),
            "setting.depth_of_field.about" => {
                Some("遊戲的景深背景模糊效果。設為「關」將跳過原地間接合成混合通道，無需重啟立即保持遠近畫面清晰（版本 1.0.2.1）。")
            }
            "setting.draw_scale.label" => Some("繪製距離縮放"),
            "setting.draw_scale.about" => {
                Some("即時縮放物件與草地細節距離（20% 至 150%），並在低於 100% 時提高小物件剔除門檻以降低 CPU 繪製呼叫。單獨設定的細節距離仍優先生效。")
            }
            "setting.crowd_density.label" => Some("人群密度"),
            "setting.crowd_density.about" => {
                Some("即時縮放環境行人與場景人群生成密度（0% 至 150%），有效降低繁華街區的 AI、骨骼蒙皮與繪製 CPU 負載。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.traffic_density.label" => Some("車流密度"),
            "setting.traffic_density.about" => {
                Some("即時縮放道路行駛與路邊停放車輛的生成密度（0% 至 150%），降低物理模擬與繪製 CPU 負載。僅支援遊戲版本 1.0.2.1。")
            }
            "status.population.crowd_unavailable" => Some("目前遊戲版本不支援人群密度掛鉤。"),
            "status.population.traffic_unavailable" => Some("目前遊戲版本不支援車流密度掛鉤。"),
            "status.population.unavailable" => Some("目前遊戲版本不支援人群與車流密度掛鉤。"),
            "setting.mouse_sensitivity.label" => Some("滑鼠靈敏度"),
            "setting.mouse_sensitivity.about" => {
                Some("全域滑鼠視角轉向速度倍率，修改後立即生效並儲存至 controls.ini。")
            }
            "setting.aim_sensitivity.label" => Some("右鍵瞄準靈敏度"),
            "setting.aim_sensitivity.about" => {
                Some("步行時按住右鍵的視角速度。預設 0.60 倍，調至 1.00 恢復原速。放開右鍵立即恢復；開鏡另行設定。")
            }
            "setting.invert_y.label" => Some("反轉滑鼠 Y 軸"),
            "setting.invert_y.about" => {
                Some("反轉滑鼠垂直視角方向（上移低頭，下移抬頭）。")
            }
            "setting.wheel_invert.label" => Some("反轉滑鼠滾輪"),
            "setting.wheel_invert.about" => {
                Some("只反轉切換和縮放。閱讀時上下捲動，未辨識可按住 F5 捲動。釣魚 A/D 控竿，下捲收線，上捲急停；備用 Alt 下捲。")
            }
            "setting.scroll_scope_zoom.label" => Some("滾輪縮放狙擊瞄具"),
            "setting.scroll_scope_zoom.about" => {
                Some("使用狙擊步槍或精確射手步槍開鏡瞄準時，捲動滑鼠滾輪可直接放大或縮小瞄具倍率，而不誤切武器。僅支援遊戲版本 1.0.2.1。")
            }
            "setting.scope_sensitivity.label" => Some("開鏡瞄準靈敏度"),
            "setting.scope_sensitivity.about" => {
                Some("使用狙擊或精確射手步槍開鏡時的額外滑鼠轉向倍率（在隨瞄具放大倍率自動降速的基礎上疊加）。")
            }
            "setting.smooth_steering.label" => Some("鍵盤平滑轉向"),
            "setting.smooth_steering.about" => {
                Some("讓鍵盤 A / D 駕駛轉向按 120 毫秒指數曲線漸進打滿（首幀跨越死區、鬆開快速回正），避免點按時車輪瞬間打死導致失控。")
            }
            "setting.keyboard_driving.label" => Some("鍵盤駕駛模式 (W / S)"),
            "setting.keyboard_driving.about" => {
                Some("駕駛汽車、機車或船隻時，W / S 控制油門與煞車（RT / LT），Shift 與 Ctrl 控制車身前傾與後仰。")
            }
            "setting.vehicle_auto_center.label" => Some("載具鏡頭自動回正"),
            "setting.vehicle_auto_center.about" => {
                Some("載具跟隨鏡頭自動回正模式：「開啟」保持原版回正，「自動」在移動滑鼠後暫停回正一段時間再平滑回正，「關閉」完全停用自動回正。遊戲中按 F8 可即時切換。")
            }
            "setting.vehicle_auto_center_delay.label" => Some("載具鏡頭回正延遲"),
            "setting.vehicle_auto_center_delay.about" => {
                Some("當「載具鏡頭自動回正」設為「自動」時，停止移動滑鼠後鏡頭保持自由視角不回正的等待時長（0.5 秒至 2.5 秒）。")
            }
            "setting.fsr_version.label"
            | "settings.fsr_version.label"
            | "menu.setting.fsr_version.label"
            | "menu.settings.fsr_version.label"
            | "menu.label.fsr_version"
            | "setting.label.fsr_version"
            | "FSR Version"
            | "FSR version" => Some("FSR 版本"),
            "setting.fsr_version.about"
            | "settings.fsr_version.about"
            | "menu.setting.fsr_version.about"
            | "menu.settings.fsr_version.about"
            | "menu.about.fsr_version"
            | "setting.about.fsr_version"
            | "setting.fsr_version.desc"
            | "menu.setting.fsr_version.desc"
            | "AMD FSR upscaler version: default automatically prefers FSR 4.1.2 on supported GPUs (else 3.1.6); switching to 3.1 unlocks ~+4-5 FPS higher performance on RDNA 3 GPUs." => {
                Some("自動優先使用 FSR 4.1.2（不支援時回退 3.1.6），切至 3.1 可在 RDNA 3 顯示卡釋放約 +4~5 FPS 極速效能。")
            }
            "setting.frame_rate.about"
            | "settings.frame_rate.about"
            | "menu.setting.frame_rate.about"
            | "menu.settings.frame_rate.about"
            | "menu.about.frame_rate"
            | "setting.about.frame_rate"
            | "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. uncap is the title's own no-limit (0)." => {
                Some("遊戲目標幀率上限：決定遊戲請求的幀間隔與遊戲時鐘最小步長。「不限幀率」對應遊戲原生無上限（0）且零幀等待。")
            }
            "menu.page.untested" => Some("引擎畫質"),
            "menu.page_about.untested" => {
                Some("按分類篩選與一鍵預設解鎖 77 項底層陰影、體積霧、水面反射與視距參數")
            }
            "menu.choice.custom" => Some("自訂"),
            "menu.choice.special" => Some("特殊"),
            "menu.note.preset_some_next_start" => {
                Some("預設已儲存：即時參數即將生效，涉及顯存池重載的項目將於下次啟動生效。")
            }
            "setting.start_reason.pool_resize" => {
                Some("涉及模擬與幾何池大小，將於下次啟動時安全生效以避免執行中重載崩潰")
            }
            "setting.start_reason.rt_local_shadows" => {
                Some("需於下次啟動重建渲染器資源後生效")
            }
            "setting.taa.about" => {
                Some("遊戲的時間性反鋸齒：0 為關閉，大於 0 為開啟。在 DLSS 與 FSR 超分模式下，遊戲已原生走 FidelityFX 超分路徑而非內建 TAA2 通道，請保持「預設」（遊戲原值）以保留正確的亞像素抖動與反射時序累積。")
            }
            "setting.engine_filter.label" => Some("畫質分類篩選"),
            "setting.engine_filter.about" => {
                Some("按渲染子系統篩選下方清單（陰影光追、光照體積霧、水面反射、視距植被、材質流式、特效毛髮），免去在全部參數中長距離翻找。")
            }
            "setting.engine_preset.label" => Some("一鍵引擎畫質預設"),
            "setting.engine_preset.about" => {
                Some("一鍵切換全域畫質檔位並儲存 settings.ini：主機原版還原 Series X；高幀優先顯著降 GPU 負載；PC 高畫質與極致拉滿解鎖高分反射與遠景。")
            }
            "menu.engine_filter.all" => Some("全部 ({0} 項)"),
            "menu.engine_filter.shadows" => Some("陰影與光追"),
            "menu.engine_filter.lighting" => Some("光照與體積霧"),
            "menu.engine_filter.water" => Some("水面與反射"),
            "menu.engine_filter.detail" => Some("視距與植被"),
            "menu.engine_filter.textures" => Some("材質與流式"),
            "menu.engine_filter.effects" => Some("特效、毛髮與管線"),
            "menu.engine_preset.custom" => Some("自訂 / 目前"),
            "menu.engine_preset.series_x" => Some("主機原版 (Series X)"),
            "menu.engine_preset.fps_boost" => Some("高幀優先 (FPS Boost)"),
            "menu.engine_preset.pc_high" => Some("均衡高畫質 (PC High)"),
            "menu.engine_preset.pc_ultra" => Some("極致拉滿 (PC Ultra+)"),
            "setting.volumetrics_quality.about" => {
                Some("體積霧、雲霧與丁達爾光束步進精度。保持「預設」可保留主機原生自訂檔位，調至中可大幅釋放 GPU 算力（Series X 預設：自訂）。")
            }
            "setting.water_quality.about" => {
                Some("海洋與湖泊整體著色品質。保持「預設」可保留主機原生自訂檔位，水上場景 GPU 吃緊時可降至高（Series X 預設：自訂）。")
            }
            "setting.lod_scale.about" => {
                Some("建築、地形與道具的高模切換距離倍率。調低顯著省 CPU 繪製呼叫，調至 1.5 遠景更紮實（Series X 預設：1）。")
            }
            "setting.grass_lod.about" => {
                Some("地表草叢鋪設半徑縮放。郊外草地同時吃 GPU 與 CPU，降至 0.75 可立竿見影提幀（Series X 預設：1）。")
            }
            _ => None,
        },
        "en" => match key {
            "menu.page.controls" => Some("Controls"),
            "menu.page_about.controls" => {
                Some("Mouse, keyboard, scope and vehicle controls (saved to controls.ini)")
            }
            "menu.default.titles_own" => Some("the title's own"),
            "menu.unit.seconds" => Some("s"),
            "menu.choice.uncap" | "menu.choice.unlimited" => Some("Uncapped"),
            "menu.choice.fsr_4" => Some("FSR 4.1.2 (Quality)"),
            "menu.choice.fsr_3_1" => Some("FSR 3.1.6 (High-FPS Mode)"),
            "menu.default.fsr_version" => Some("Auto (4.1.2 on RDNA 4, else 3.1.6)"),
            "setting.rumble_strength.label" => Some("Controller vibration"),
            "setting.rumble_strength.about" => {
                Some("Scales gamepad rumble and DualSense trigger motor intensity live (off to 100%).")
            }
            "setting.ray_tracing.about" => {
                Some("On uses hardware ray tracing. Off estimates indirect light and reflections from the scene. If you started with RT off, restart after enabling it.")
            }
            "menu.choice.vr_immersive" => Some("Immersive 6DoF"),
            "menu.choice.vr_screen" => Some("3D Cinema Screen"),
            "menu.choice.vr_hud_panel" => Some("Floating Panel"),
            "menu.choice.vr_hud_world" => Some("In-World"),
            "setting.vr_mode.label" => Some("VR Display Mode"),
            "setting.vr_mode.about" => {
                Some("OpenXR headset presentation mode when VR is active (KN_VR=1): Immersive 6DoF full view, or a curved 3D Cinema Screen. Ctrl+F11 toggles live; F11 recenters.")
            }
            "setting.vr_hands.label" => Some("VR 6DoF Hands & Controller Aim"),
            "setting.vr_hands.about" => {
                Some("In immersive first-person VR with motion controllers, poses the player's arms and weapon onto your 6DoF hands and aims shots along the right controller. Game build 1.0.2.1 only.")
            }
            "setting.vr_head_look.label" => Some("VR Head Look Tracking"),
            "setting.vr_head_look.about" => {
                Some("In immersive VR, turns the gameplay camera 1:1 with headset yaw and pitch. Off leaves camera turning on the controller stick or mouse only. Game build 1.0.2.1 only.")
            }
            "setting.vr_hud.label" => Some("VR Floating 3D HUD"),
            "setting.vr_hud.about" => {
                Some("In immersive VR, places edge HUD widgets and full-screen menus onto a floating see-through 3D panel while keeping world markers on the scene (Floating Panel), or leaves all UI in-world (In-World).")
            }
            "setting.fov_third_on_foot.label" => Some("FOV: third person, on foot"),
            "setting.fov_third_on_foot.about" => {
                Some("Width of the view behind the character on foot, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only.")
            }
            "setting.fov_third_vehicle.label" => Some("FOV: third person, vehicle"),
            "setting.fov_third_vehicle.about" => {
                Some("Width of the view behind a vehicle you are in, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only.")
            }
            "setting.fov_first_on_foot.label" => Some("FOV: first person, on foot"),
            "setting.fov_first_on_foot.about" => {
                Some("Width of the first-person view on foot, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only.")
            }
            "setting.fov_first_vehicle.label" => Some("FOV: first person, vehicle"),
            "setting.fov_first_vehicle.about" => {
                Some("Width of the first-person view in a vehicle, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only.")
            }
            "setting.vignette.label" => Some("Vignette"),
            "setting.vignette.about" => {
                Some("The darkened corners and edges of the picture, also when aiming or moving fast. Off removes them. Game build 1.0.2.1 only.")
            }
            "setting.depth_of_field.label" => Some("Depth of Field"),
            "setting.depth_of_field.about" => {
                Some("The title's depth of field blur. Off skips the in-place indirect composite blend immediately without restarting (build 1.0.2.1).")
            }
            "setting.draw_scale.label" => Some("Draw Distance Scale"),
            "setting.draw_scale.about" => {
                Some("Scales object and grass detail distances (20% to 150%) and raises small-object culling below 100% to cut CPU draw calls live. Explicit detail overrides still win.")
            }
            "setting.crowd_density.label" => Some("Crowd Density"),
            "setting.crowd_density.about" => {
                Some("Scales ambient pedestrian and scenario spawn density live (0% to 150%) to reduce AI, skinning, and draw CPU load in busy areas. Game build 1.0.2.1 only.")
            }
            "setting.traffic_density.label" => Some("Traffic Density"),
            "setting.traffic_density.about" => {
                Some("Scales road and parked vehicle spawn density live (0% to 150%) to reduce simulation and draw CPU load. Game build 1.0.2.1 only.")
            }
            "status.population.crowd_unavailable" => {
                Some("Crowd density hooks are unavailable for this build.")
            }
            "status.population.traffic_unavailable" => {
                Some("Traffic density hooks are unavailable for this build.")
            }
            "status.population.unavailable" => {
                Some("Population density hooks are unavailable for this build.")
            }
            "setting.mouse_sensitivity.label" => Some("Mouse sensitivity"),
            "setting.mouse_sensitivity.about" => {
                Some("Overall mouse look speed multiplier, saved to controls.ini and applied immediately.")
            }
            "setting.aim_sensitivity.label" => Some("Right-click aim sensitivity"),
            "setting.aim_sensitivity.about" => {
                Some("On foot, hold the right mouse button for slower look. Default 0.60x; 1.00x restores normal speed. Zoom uses its own setting.")
            }
            "setting.invert_y.label" => Some("Invert mouse Y"),
            "setting.invert_y.about" => {
                Some("Inverts vertical mouse look (up pitches down, down pitches up).")
            }
            "setting.wheel_invert.label" => Some("Invert scroll wheel"),
            "setting.wheel_invert.about" => {
                Some("Reverses cycling and zoom only. Scroll text with the wheel (hold F5 if needed). Fishing: A/D steer, down to reel, up to stop. Alt assist.")
            }
            "setting.scroll_scope_zoom.label" => Some("Mouse wheel zooms scopes"),
            "setting.scroll_scope_zoom.about" => {
                Some("While aiming through a sniper or marksman rifle scope, scrolling the mouse wheel steps magnification in and out instead of cycling weapons. Game build 1.0.2.1 only.")
            }
            "setting.scope_sensitivity.label" => Some("Scope sensitivity"),
            "setting.scope_sensitivity.about" => {
                Some("Extra mouse turn-speed multiplier while aiming through a zoomed sniper or marksman scope (on top of automatic optical magnification scaling).")
            }
            "setting.smooth_steering.label" => Some("Smooth keyboard steering"),
            "setting.smooth_steering.about" => {
                Some("Progressively ramps keyboard A / D vehicle steering (120 ms exponential curve with instant deadzone lift and fast centering) instead of snapping to full lock.")
            }
            "setting.keyboard_driving.label" => Some("Keyboard driving (W / S)"),
            "setting.keyboard_driving.about" => {
                Some("In the driver's seat of cars, bikes, and boats, W and S control throttle and brake (RT / LT) while Shift and Ctrl lean forward and back.")
            }
            "setting.vehicle_auto_center.label" => Some("Vehicle camera auto-center"),
            "setting.vehicle_auto_center.about" => {
                Some("Follow-camera auto-centering in vehicles: on keeps stock centering, auto holds the camera free after mouse movement before centering, and off disables auto-centering. F8 cycles live.")
            }
            "setting.vehicle_auto_center_delay.label" => Some("Vehicle auto-center delay"),
            "setting.vehicle_auto_center_delay.about" => {
                Some("How long the vehicle camera stays free after moving the mouse when Vehicle camera auto-center is set to auto (0.5 s to 2.5 s).")
            }
            "setting.fsr_version.label"
            | "settings.fsr_version.label"
            | "menu.setting.fsr_version.label"
            | "menu.settings.fsr_version.label"
            | "menu.label.fsr_version"
            | "setting.label.fsr_version"
            | "FSR Version"
            | "FSR version" => Some("FSR Version"),
            "setting.fsr_version.about"
            | "settings.fsr_version.about"
            | "menu.setting.fsr_version.about"
            | "menu.settings.fsr_version.about"
            | "menu.about.fsr_version"
            | "setting.about.fsr_version"
            | "setting.fsr_version.desc"
            | "menu.setting.fsr_version.desc"
            | "AMD FSR upscaler version: default automatically prefers FSR 4.1.2 on supported GPUs (else 3.1.6); switching to 3.1 unlocks ~+4-5 FPS higher performance on RDNA 3 GPUs." => {
                Some("AMD FSR upscaler version: default automatically prefers FSR 4.1.2 on supported GPUs (else 3.1.6); switching to 3.1 unlocks ~+4-5 FPS higher performance on RDNA 3 GPUs.")
            }
            "setting.frame_rate.about"
            | "settings.frame_rate.about"
            | "menu.setting.frame_rate.about"
            | "menu.settings.frame_rate.about"
            | "menu.about.frame_rate"
            | "setting.about.frame_rate"
            | "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. uncap is the title's own no-limit (0)." => {
                Some("Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. uncap is the title's own no-limit (0).")
            }
            "menu.page.untested" => Some("Engine"),
            "menu.page_about.untested" => {
                Some("Category filters & one-click presets for 77 engine graphics settings")
            }
            "menu.choice.custom" => Some("custom"),
            "menu.choice.special" => Some("special"),
            "menu.note.preset_some_next_start" => {
                Some("Preset saved; live parameters queued, pool/reset options apply on next start.")
            }
            "setting.start_reason.pool_resize" => {
                Some("takes effect cleanly at the next start without resizing live simulation or geometry pools")
            }
            "setting.start_reason.rt_local_shadows" => {
                Some("the title takes the value while it runs, but draws with it only once its renderer's resources are made again")
            }
            "setting.taa.about" => {
                Some("The title's temporal anti-aliasing: 0 turns it off, above 0 on. Under DLSS and FSR the title already runs its FidelityFX upscaler path instead of its own TAA2 pass, so leave it at default (the title's own value).")
            }
            "setting.engine_filter.label" => Some("Category Filter"),
            "setting.engine_filter.about" => {
                Some("Filters the list below by rendering subsystem (Shadows, Lighting, Water, Detail & Foliage, Textures, Effects & GPU) for fast tuning.")
            }
            "setting.engine_preset.label" => Some("Engine Quality Preset"),
            "setting.engine_preset.about" => {
                Some("Batch-applies a curated preset (Console Series X, FPS Boost, PC High, or PC Ultra+) across unlocked engine fields in one clean save.")
            }
            "menu.engine_filter.all" => Some("All ({0})"),
            "menu.engine_filter.shadows" => Some("Shadows & RT"),
            "menu.engine_filter.lighting" => Some("Lighting & Fog"),
            "menu.engine_filter.water" => Some("Water & Reflections"),
            "menu.engine_filter.detail" => Some("Detail & Foliage"),
            "menu.engine_filter.textures" => Some("Textures & Streaming"),
            "menu.engine_filter.effects" => Some("Effects, Hair & GPU"),
            "menu.engine_preset.custom" => Some("Custom / Current"),
            "menu.engine_preset.series_x" => Some("Console (Series X)"),
            "menu.engine_preset.fps_boost" => Some("FPS Boost"),
            "menu.engine_preset.pc_high" => Some("PC High"),
            "menu.engine_preset.pc_ultra" => Some("PC Ultra+"),
            "setting.volumetrics_quality.about" => {
                Some("Volumetric fog, clouds, and god-ray marching quality. Default preserves the stock Series X Custom tier; Medium saves heavy GPU fill/compute.")
            }
            "setting.water_quality.about" => {
                Some("Overall ocean and water shading quality. Default preserves the stock Series X Custom tier; lowering to High saves GPU cost near coasts.")
            }
            _ => None,
        },
        "de" => match key {
            "setting.aim_sensitivity.label" => Some("Zielen mit rechter Maustaste"),
            "setting.aim_sensitivity.about" => Some("Zu Fuß: Blicktempo bei gehaltener rechter Maustaste. Standard: 0,60x. Mit 1,00x bleibt das Tempo gleich. Zoom ist separat."),
            "setting.wheel_invert.label" => Some("Mausrad umkehren"),
            "setting.wheel_invert.about" => Some("Kehrt nur Auswahl und Zoom um. Texte mit dem Rad scrollen (ggf. F5 halten). Angeln: A/D lenkt, abwärts einholen, aufwärts Stopp. Alt hilft."),
            "menu.choice.custom" => Some("benutzerdefiniert"),
            "menu.choice.special" => Some("spezial"),
            "setting.taa.about" => {
                Some("Temporales Anti-Aliasing des Titels: 0 aus, über 0 ein. Unter DLSS und FSR nutzt der Titel bereits seinen FidelityFX-Upscaler-Pfad statt TAA2 — auf Standard (Titelwert) belassen.")
            }
            _ => None,
        },
        "fr" => match key {
            "setting.aim_sensitivity.label" => Some("Visée au clic droit"),
            "setting.aim_sensitivity.about" => Some("À pied, maintenez le clic droit pour ralentir la vue. Par défaut : 0,60x. Vitesse normale : 1,00x. Zoom indépendant."),
            "setting.wheel_invert.label" => Some("Inverser la molette"),
            "setting.wheel_invert.about" => Some("Inverse choix et zoom. Molette pour le texte (maintenir F5 au besoin). Pêche : A/D, bas pour mouliner, haut pour arrêter. Aide : Alt."),
            "menu.choice.custom" => Some("personnalisé"),
            "menu.choice.special" => Some("spécial"),
            "setting.taa.about" => {
                Some("Anticrénelage temporel du titre : 0 désactivé, >0 activé. Sous DLSS et FSR, le titre utilise déjà sa voie FidelityFX au lieu de TAA2 ; laissez-le par défaut (valeur du titre).")
            }
            _ => None,
        },
        "pl" => match key {
            "setting.aim_sensitivity.label" => Some("Czułość celowania PPM"),
            "setting.aim_sensitivity.about" => Some("Pieszo: szybkość widoku po przytrzymaniu PPM. Domyślnie 0,60x. Ustaw 1,00x, aby przywrócić zwykłą szybkość. Zoom oddzielnie."),
            "setting.wheel_invert.label" => Some("Odwróć kółko myszy"),
            "setting.wheel_invert.about" => Some("Odwraca wybór i zoom. Tekst przewijaj kółkiem (w razie potrzeby F5). Wędka: A/D, w dół zwijanie, w górę stop. Pomoc: Alt."),
            "menu.choice.custom" => Some("niestandardowa"),
            "menu.choice.special" => Some("specjalna"),
            "setting.taa.about" => {
                Some("Czasowe wygładzanie krawędzi gry: 0 wył., >0 wł. Przy DLSS i FSR gra używa już ścieżki FidelityFX zamiast własnego TAA2, więc pozostaw wartość domyślną (gry).")
            }
            _ => None,
        },
        "tr" => match key {
            "setting.aim_sensitivity.label" => Some("Sağ tık nişan hassasiyeti"),
            "setting.aim_sensitivity.about" => Some("Yayayı kontrol ederken sağ tuşu basılı tutunca bakış hızı değişir. Varsayılan 0,60x; normal hız 1,00x. Yakınlaştırma ayrıdır."),
            "setting.wheel_invert.label" => Some("Tekerleği ters çevir"),
            "setting.wheel_invert.about" => Some("Seçim ve yakınlaştırmayı ters çevirir. Metni tekerlekle kaydır (gerekirse F5). Balıkta A/D yön, aşağı sar, yukarı dur. Yardım: Alt."),
            "menu.choice.custom" => Some("özel"),
            "menu.choice.special" => Some("ekstra"),
            "setting.taa.about" => {
                Some("Oyunun zamansal kenar yumuşatması: 0 kapalı, >0 açık. DLSS ve FSR altında oyun zaten TAA2 yerine FidelityFX yolunu çalıştırır; varsayılanda (oyun değeri) bırakın.")
            }
            _ => None,
        },
        _ => None,
    }
}

fn lookup_in(selected: &'static Catalog, key: &str) -> Option<&'static str> {
    extra_message(selected.tag, key)
        .or_else(|| selected.message(key))
        .or_else(|| extra_message(CATALOGS[ENGLISH].tag, key))
        .or_else(|| CATALOGS[ENGLISH].message(key))
}

fn format_template(mut message: &str, args: &[&dyn Display]) -> String {
    use std::fmt::Write;

    let mut out = String::with_capacity(message.len());
    while let Some((before, rest)) = message.split_once('{') {
        out.push_str(before);
        if let Some((index, after)) = rest.split_once('}')
            && let Ok(index) = index.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            write!(out, "{value}").unwrap();
            message = after;
        } else {
            out.push('{');
            message = rest;
        }
    }
    out.push_str(message);
    out
}

pub fn format(key: &str, args: &[&dyn Display]) -> String {
    format_template(text(key), args)
}

/// Terminal / overlay column width of a single Unicode scalar value:
/// 2 for CJK / full-width characters, 1 for ASCII and European Latin.
pub fn char_width(c: char) -> usize {
    let cp = c as u32;
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
    ) {
        2
    } else {
        1
    }
}

/// Total overlay column width of `text`.
pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn tags_normalise_separators_encodings_aliases_and_subtags() {
        assert_eq!(language_tag("en"), Some("en"));
        assert_eq!(language_tag("en-GB"), Some("en"));
        assert_eq!(language_tag("en_US.UTF-8"), Some("en"));
        assert_eq!(language_tag("de-AT"), Some("de"));
        assert_eq!(language_tag("fr-CA"), Some("fr"));
        assert_eq!(language_tag("pl-PL"), Some("pl"));
        assert_eq!(language_tag("tr-TR"), Some("tr"));
        assert_eq!(language_tag("ZH_cn.UTF-8@Hans"), Some("zh-CN"));
        assert_eq!(language_tag("zh-Hant-TW"), Some("zh-TW"));
        assert_eq!(language_tag("zh-HK"), Some("zh-TW"));
        assert_eq!(language_tag("  zh-CN  "), Some("zh-CN"));
        assert_eq!(language_tag(""), None);
        assert_eq!(language_tag("xx-YY"), None);
    }

    #[test]
    fn explicit_overrides_environment_and_system_while_auto_uses_system() {
        let tag = |idx: usize| CATALOGS[idx].tag;

        assert_eq!(tag(select_index(None, None, ["zh-CN"])), "en");
        assert_eq!(tag(select_index(None, None, ["de-DE"])), "en");
        assert_eq!(tag(select_index(None, Some("zh-CN"), ["en"])), "zh-CN");
        assert_eq!(tag(select_index(Some("en"), Some("zh-CN"), ["zh-CN"])), "en");
        assert_eq!(tag(select_index(Some("   "), Some("zh-CN"), ["en"])), "zh-CN");
        assert_eq!(
            tag(select_index(Some("auto"), Some("en"), ["xx_YY.UTF-8", "zh_CN.UTF-8"])),
            "zh-CN"
        );
        assert_eq!(tag(select_index(None, Some("SYSTEM"), ["de-DE"])), "de");
        // An unknown explicit tag falls back to English rather than picking a different language.
        assert_eq!(tag(select_index(Some("xx-YY"), Some("zh-CN"), ["zh-CN"])), "en");
    }

    #[test]
    fn templates_replace_numbered_arguments_and_keep_other_braces_literal() {
        assert_eq!(
            format_template("{1} of {0} ({0} again)", &[&"two", &1]),
            "1 of two (two again)"
        );
        assert_eq!(
            format_template("missing {2}, named {name}, trailing {", &[&"a"]),
            "missing {2}, named {name}, trailing {"
        );
    }

    #[test]
    fn display_width_counts_cjk_double_and_latin_single() {
        assert_eq!(display_width("Settings"), 8);
        assert_eq!(display_width("Français / Türkçe / Łódź"), 24);
        assert_eq!(display_width("设置 Settings"), 13);
        assert_eq!(display_width("繁體中文"), 8);
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        let mut set = BTreeSet::new();
        let mut rest = text;
        while let Some((_, after_open)) = rest.split_once('{') {
            if let Some((token, after_close)) = after_open.split_once('}') {
                set.insert(token);
                rest = after_close;
            } else {
                break;
            }
        }
        set
    }

    #[test]
    fn every_catalog_is_sorted_unique_complete_and_keeps_english_placeholders() {
        let english = &CATALOGS[ENGLISH];
        assert_eq!(CATALOGS.len(), 7, "expected 7 bundled languages");
        let mut seen_names = Vec::<&str>::new();
        for locale in CATALOGS {
            for id in std::iter::once(locale.tag).chain(locale.aliases.iter().copied()) {
                assert!(
                    !seen_names.iter().any(|prev| prev.eq_ignore_ascii_case(id)),
                    "duplicate locale tag or alias {id:?}"
                );
                seen_names.push(id);
            }
            for pair in locale.messages.windows(2) {
                assert!(
                    pair[0].0 < pair[1].0,
                    "{}: unsorted keys {:?} >= {:?}",
                    locale.tag,
                    pair[0].0,
                    pair[1].0
                );
            }
            assert_eq!(
                locale.messages.len(),
                english.messages.len(),
                "{}: must translate every English key (got {} of {})",
                locale.tag,
                locale.messages.len(),
                english.messages.len()
            );
            for &(key, translated) in locale.messages {
                let base = english
                    .message(key)
                    .unwrap_or_else(|| panic!("{}: key {key:?} missing in English", locale.tag));
                assert_eq!(
                    placeholders(translated),
                    placeholders(base),
                    "{}: placeholder mismatch on {key:?}",
                    locale.tag
                );
            }
        }
    }

    #[test]
    fn uncap_and_fsr_version_keys_resolve_in_chinese_and_english() {
        let zh = CATALOGS.iter().find(|c| c.tag == "zh-CN").expect("zh-CN catalog");
        let en = &CATALOGS[ENGLISH];
        let de = CATALOGS.iter().find(|c| c.tag == "de").expect("de catalog");

        assert_eq!(lookup_in(zh, "menu.choice.uncap"), Some("不限帧率"));
        assert_eq!(lookup_in(en, "menu.choice.uncap"), Some("Uncapped"));
        assert_eq!(lookup_in(de, "menu.choice.uncap"), Some("Uncapped"));

        assert_eq!(lookup_in(zh, "setting.fsr_version.label"), Some("FSR 版本"));
        assert_eq!(lookup_in(en, "setting.fsr_version.label"), Some("FSR Version"));
        assert_eq!(lookup_in(zh, "menu.choice.fsr_4"), Some("FSR 4.1.2 (画质优先)"));
        assert_eq!(lookup_in(zh, "menu.choice.fsr_3_1"), Some("FSR 3.1.6 (高帧率模式)"));
        assert!(
            lookup_in(zh, "setting.fsr_version.about")
                .is_some_and(|s| s.contains("FSR 4.1.2") && s.contains("3.1"))
        );
    }

    #[test]
    fn fov_vignette_and_controls_keys_resolve_in_chinese_and_english() {
        let zh = CATALOGS.iter().find(|c| c.tag == "zh-CN").expect("zh-CN catalog");
        let en = &CATALOGS[ENGLISH];

        for key in [
            "menu.page.controls",
            "menu.page_about.controls",
            "menu.default.titles_own",
            "menu.unit.seconds",
            "setting.fov_third_on_foot.label",
            "setting.fov_third_on_foot.about",
            "setting.fov_third_vehicle.label",
            "setting.fov_third_vehicle.about",
            "setting.fov_first_on_foot.label",
            "setting.fov_first_on_foot.about",
            "setting.fov_first_vehicle.label",
            "setting.fov_first_vehicle.about",
            "setting.vignette.label",
            "setting.vignette.about",
            "setting.depth_of_field.label",
            "setting.depth_of_field.about",
            "setting.draw_scale.label",
            "setting.draw_scale.about",
            "setting.crowd_density.label",
            "setting.crowd_density.about",
            "setting.traffic_density.label",
            "setting.traffic_density.about",
            "status.population.crowd_unavailable",
            "status.population.traffic_unavailable",
            "status.population.unavailable",
            "setting.mouse_sensitivity.label",
            "setting.mouse_sensitivity.about",
            "setting.aim_sensitivity.label",
            "setting.aim_sensitivity.about",
            "setting.invert_y.label",
            "setting.invert_y.about",
            "setting.wheel_invert.label",
            "setting.wheel_invert.about",
            "setting.scroll_scope_zoom.label",
            "setting.scroll_scope_zoom.about",
            "setting.scope_sensitivity.label",
            "setting.scope_sensitivity.about",
            "setting.smooth_steering.label",
            "setting.smooth_steering.about",
            "setting.keyboard_driving.label",
            "setting.keyboard_driving.about",
            "setting.vehicle_auto_center.label",
            "setting.vehicle_auto_center.about",
            "setting.vehicle_auto_center_delay.label",
            "setting.vehicle_auto_center_delay.about",
        ] {
            let en_val = lookup_in(en, key).unwrap_or_else(|| panic!("missing en key {key}"));
            let zh_val = lookup_in(zh, key).unwrap_or_else(|| panic!("missing zh-CN key {key}"));
            assert!(!en_val.is_empty() && !zh_val.is_empty(), "empty value for {key}");
            assert_ne!(en_val, zh_val, "zh-CN fell back to English for {key}");
        }
    }

    #[test]
    fn vr_settings_and_choices_resolve_in_simplified_traditional_chinese_and_english() {
        let zh_cn = CATALOGS.iter().find(|c| c.tag == "zh-CN").expect("zh-CN catalog");
        let zh_tw = CATALOGS.iter().find(|c| c.tag == "zh-TW").expect("zh-TW catalog");
        let en = &CATALOGS[ENGLISH];

        assert_eq!(lookup_in(zh_cn, "setting.vr_mode.label"), Some("VR 显示模式"));
        assert_eq!(lookup_in(en, "setting.vr_mode.label"), Some("VR Display Mode"));
        assert_eq!(lookup_in(zh_cn, "menu.choice.vr_immersive"), Some("沉浸 6DoF"));
        assert_eq!(lookup_in(en, "menu.choice.vr_immersive"), Some("Immersive 6DoF"));
        assert_eq!(lookup_in(zh_cn, "menu.choice.vr_screen"), Some("3D 巨幕"));
        assert_eq!(lookup_in(en, "menu.choice.vr_screen"), Some("3D Cinema Screen"));

        assert_eq!(lookup_in(zh_cn, "setting.vr_hands.label"), Some("VR 体感双手与独立举枪"));
        assert_eq!(lookup_in(en, "setting.vr_hands.label"), Some("VR 6DoF Hands & Controller Aim"));

        assert_eq!(lookup_in(zh_cn, "setting.vr_head_look.label"), Some("VR 头部视角追踪"));
        assert_eq!(lookup_in(en, "setting.vr_head_look.label"), Some("VR Head Look Tracking"));

        assert_eq!(lookup_in(zh_cn, "setting.vr_hud.label"), Some("VR 悬浮 3D 界面"));
        assert_eq!(lookup_in(en, "setting.vr_hud.label"), Some("VR Floating 3D HUD"));
        assert_eq!(lookup_in(zh_cn, "menu.choice.vr_hud_panel"), Some("悬浮面板"));
        assert_eq!(lookup_in(en, "menu.choice.vr_hud_panel"), Some("Floating Panel"));
        assert_eq!(lookup_in(zh_cn, "menu.choice.vr_hud_world"), Some("贴合画面"));
        assert_eq!(lookup_in(en, "menu.choice.vr_hud_world"), Some("In-World"));

        for key in [
            "menu.choice.vr_immersive",
            "menu.choice.vr_screen",
            "menu.choice.vr_hud_panel",
            "menu.choice.vr_hud_world",
            "setting.vr_mode.label",
            "setting.vr_mode.about",
            "setting.vr_hands.label",
            "setting.vr_hands.about",
            "setting.vr_head_look.label",
            "setting.vr_head_look.about",
            "setting.vr_hud.label",
            "setting.vr_hud.about",
        ] {
            let en_val = lookup_in(en, key).unwrap_or_else(|| panic!("missing en key {key}"));
            let cn_val = lookup_in(zh_cn, key).unwrap_or_else(|| panic!("missing zh-CN key {key}"));
            let tw_val = lookup_in(zh_tw, key).unwrap_or_else(|| panic!("missing zh-TW key {key}"));
            assert!(!en_val.is_empty() && !cn_val.is_empty() && !tw_val.is_empty(), "empty value for {key}");
            assert_ne!(en_val, cn_val, "zh-CN fell back to English for {key}");
            assert_ne!(en_val, tw_val, "zh-TW fell back to English for {key}");
        }
    }

    #[test]
    fn engine_studio_keys_resolve_in_simplified_traditional_chinese_and_english() {
        let zh_cn = CATALOGS.iter().find(|c| c.tag == "zh-CN").expect("zh-CN catalog");
        let zh_tw = CATALOGS.iter().find(|c| c.tag == "zh-TW").expect("zh-TW catalog");
        let en = &CATALOGS[ENGLISH];

        assert_eq!(lookup_in(zh_cn, "menu.page.untested"), Some("引擎画质"));
        assert_eq!(lookup_in(zh_tw, "menu.page.untested"), Some("引擎畫質"));
        assert_eq!(lookup_in(en, "menu.page.untested"), Some("Engine"));

        assert_eq!(lookup_in(zh_cn, "menu.choice.custom"), Some("自定义"));
        assert_eq!(lookup_in(zh_tw, "menu.choice.custom"), Some("自訂"));
        assert_eq!(lookup_in(en, "menu.choice.custom"), Some("custom"));
        assert_eq!(lookup_in(zh_cn, "menu.choice.special"), Some("特殊"));
        assert_eq!(lookup_in(zh_tw, "menu.choice.special"), Some("特殊"));
        assert_eq!(lookup_in(en, "menu.choice.special"), Some("special"));

        for key in [
            "menu.page.untested",
            "menu.page_about.untested",
            "menu.choice.custom",
            "menu.choice.special",
            "menu.note.preset_some_next_start",
            "setting.taa.about",
            "setting.engine_filter.label",
            "setting.engine_filter.about",
            "setting.engine_preset.label",
            "setting.engine_preset.about",
            "menu.engine_filter.all",
            "menu.engine_filter.shadows",
            "menu.engine_filter.lighting",
            "menu.engine_filter.water",
            "menu.engine_filter.detail",
            "menu.engine_filter.textures",
            "menu.engine_filter.effects",
            "menu.engine_preset.custom",
            "menu.engine_preset.series_x",
            "menu.engine_preset.fps_boost",
            "menu.engine_preset.pc_high",
            "menu.engine_preset.pc_ultra",
            "setting.volumetrics_quality.about",
            "setting.water_quality.about",
        ] {
            let en_val = lookup_in(en, key).unwrap_or_else(|| panic!("missing en key {key}"));
            let cn_val = lookup_in(zh_cn, key).unwrap_or_else(|| panic!("missing zh-CN key {key}"));
            let tw_val = lookup_in(zh_tw, key).unwrap_or_else(|| panic!("missing zh-TW key {key}"));
            assert!(!en_val.is_empty() && !cn_val.is_empty() && !tw_val.is_empty(), "empty value for {key}");
            assert_ne!(en_val, cn_val, "zh-CN fell back to English for {key}");
            assert_ne!(en_val, tw_val, "zh-TW fell back to English for {key}");
        }
    }
}
