//! OpenXR labels. No fallback to Chinese for English or other locales.
use super::base::core::i18n;

pub(super) const KEYS: [&str; 4] = ["vr_mode", "vr_hud", "vr_head_look", "vr_hands"];
pub(super) fn hides(k: &str) -> bool {
    if KEYS.contains(&k) {
        return !crate::kn_vr_requested();
    }
    crate::kn_vr_requested()
        && matches!(
            k,
            "antilag2"
                | "reflex"
                | "xell_status"
                | "frame_generation"
                | "frame_generator"
                | "frame_warp"
                | "frame_warp_reach"
                | "fg_backend"
                | "mfg_unlocker"
                | "depth_of_field"
                | "skip_cutscenes"
                | "frame_generation_cutscenes"
                | "fg_cutscenes"
        )
}

pub(super) fn text(k: &str) -> &'static str {
    let (en, cn, tw) = match k {
        "vr_mode" => ("Display mode", "显示模式", "顯示模式"),
        "vr_hud" => ("HUD placement", "界面位置", "介面位置"),
        "vr_head_look" => ("Head tracking", "头部跟踪", "頭部追蹤"),
        "vr_hands" => ("Tracked hands & aim", "双手追踪与瞄准", "雙手追蹤與瞄準"),
        "kn.headset" => ("OpenXR · Headset", "OpenXR · 头显", "OpenXR · 頭戴裝置"),
        "kn.motion" => ("Motion & input", "追踪与控制", "追蹤與控制"),
        "immersive" => ("Immersive 6DoF", "沉浸式 6DoF", "沉浸式 6DoF"),
        "screen" => ("3D cinema", "3D 大屏", "3D 大螢幕"),
        "panel" => ("Floating panel", "悬浮面板", "浮動面板"),
        "world" => ("In world", "场景内", "場景內"),
        "kn.centre" => ("Recenter view", "视角回正", "視角回正"),
        "kn.waiting" => ("Waiting for OpenXR", "等待头显连接", "等待頭戴裝置連線"),
        "kn.ready" => ("OpenXR active", "头显已连接", "頭戴裝置已連線"),
        "kn.flat" => (
            "Window only · No active headset",
            "仅窗口显示 · 头显未连接",
            "僅視窗顯示 · 頭戴裝置未連線",
        ),
        "kn.policy" => (
            "Real frames only · No frame generation",
            "只显示真实帧 · 帧生成已停用",
            "只顯示真實影格 · 影格生成已停用",
        ),
        _ => ("VR", "VR", "VR"),
    };
    tr(en, cn, tw)
}

pub(super) fn about(k: &str) -> &'static str {
    let (en, cn, tw) = match k {
        "vr_mode" => (
            "Ctrl+F11 switches between a room-scale view and a 3D cinema screen. Without a depth buffer, menus and movies stay on the screen.",
            "Ctrl+F11 可切换沉浸式视角与 3D 影院大屏。菜单和影片没有深度数据时，自动用大屏显示。",
            "Ctrl+F11 可切換沉浸式視角與 3D 影院大螢幕。選單和影片沒有深度資料時，自動用大螢幕顯示。",
        ),
        "vr_hud" => (
            "In immersive mode, float the edge HUD and menus in front of you while keeping world markers in place, or leave everything in the scene.",
            "沉浸模式下，将画面边缘的信息和菜单放到面前，任务标记仍留在场景中。也可以把全部界面留在场景内。",
            "沉浸模式下，將畫面邊緣的資訊和選單移到面前，任務標記仍留在場景中。也可以把全部介面留在場景內。",
        ),
        "vr_head_look" => (
            "Turn the camera with your head in immersive mode. Switch off to turn with the mouse or right stick instead.",
            "沉浸模式下，转头或抬头会同步转动游戏镜头。关闭后由鼠标或右摇杆控制方向。",
            "沉浸模式下，轉頭或抬頭會同步轉動遊戲鏡頭。關閉後由滑鼠或右搖桿控制方向。",
        ),
        "vr_hands" => (
            "Use a tracked controller in each hand in immersive first-person view. The right controller sets the aim direction. Regular gamepads still work.",
            "沉浸模式下切换到第一人称，双手跟随体感手柄，右手控制瞄准方向。普通手柄仍可使用。",
            "沉浸模式下切換到第一人稱，雙手跟隨動作控制器，右手控制瞄準方向。一般手把仍可使用。",
        ),
        "kn.centre" => (
            "Look straight ahead, then press F11 or select this action. The default countdown gives you three seconds to settle into place.",
            "面向正前方，按 F11 或选择此项。默认倒计时 3 秒，方便坐好后再回正。",
            "面向正前方，按 F11 或選擇此項。預設倒數 3 秒，方便坐好後再回正。",
        ),
        _ => ("", "", ""),
    };
    tr(en, cn, tw)
}

pub(super) fn status() -> String {
    let vr = if crate::render::vr::receives() {
        "kn.ready"
    } else if crate::render::vr::active() {
        "kn.waiting"
    } else {
        "kn.flat"
    };
    text(vr).to_owned()
}

fn tr(en: &'static str, cn: &'static str, tw: &'static str) -> &'static str {
    match i18n::language() {
        "zh-CN" => cn,
        "zh-TW" => tw,
        _ => en,
    }
}
