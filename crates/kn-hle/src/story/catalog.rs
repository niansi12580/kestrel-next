//! Closed list of story tools. All defaults are session-only; never serialized.

use super::inventory::{MODELS, WEAPONS};

pub(super) fn tr(en: &'static str, cn: &'static str, tw: &'static str) -> &'static str {
    match kn_core::i18n::language() {
        "zh-CN" => cn,
        "zh-TW" => tw,
        _ => en,
    }
}

macro_rules! catalog {
    ($($id:ident => ($($name:literal),+), ($($about:literal),+);)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(usize)]
        pub(crate) enum Tool { $($id,)* }
        impl Tool {
            pub(super) const ALL: &[Tool] = &[$(Self::$id,)*];
            pub(crate) fn label(self) -> &'static str {
                match self { $(Self::$id => tr($($name),+),)* }
            }
            pub(crate) fn about(self) -> &'static str {
                match self { $(Self::$id => tr($($about),+),)* }
            }
        }
    }
}

catalog! {
    Group => ("Category", "功能分类", "功能分類"),
        ("Left/right click to cycle. Or press Enter, pick with arrows, then Enter to confirm.", "左键下一组，右键上一组。也可按 Enter 后用方向键选择。", "左鍵下一組，右鍵上一組。也可按 Enter 後用方向鍵選擇。");
    Strength => ("Aim assist strength", "辅助瞄准力度", "輔助瞄準強度"),
        ("Stock adds nothing. Hold RMB or LT for up to +300% extra tracking. No sensitivity change or auto-fire.", "按住瞄准时额外跟随可见敌人，最高 +300%。不改灵敏度，不自动开火。", "按住瞄準時額外跟隨可見敵人，最高 +300%。不改靈敏度，不自動開火。");
    AimPreset => ("Aim preset", "瞄准预设", "瞄準預設"),
        ("Choose Gentle, Balanced, Strong or Maximum, then fine-tune below. Keeps your input and target height.", "一键调整力度、角度、距离和速度。保留触发方式与瞄准高度。", "一鍵調整強度、角度、距離和速度。保留觸發方式與瞄準高度。");
    Cone => ("Capture radius", "吸附半角", "吸附半角"),
        ("Only acquire close to the reticle. Zooming in narrows the cone to avoid abrupt turns.", "只吸附准星附近的敌人。瞄准镜放大时自动缩小范围，减小突然跳转。", "只吸附準星附近的敵人。瞄準鏡放大時自動縮小範圍，減小突然跳轉。");
    Distance => ("Maximum distance", "跟随距离", "跟隨距離"),
        ("Maximum camera-to-target distance. Only visible human NPCs in combat with you are eligible.", "限制镜头到目标的距离。只选正在与你交战、视线无遮挡的敌方角色。", "限制鏡頭到目標的距離。只選正在與你交戰、視線無遮擋的敵方角色。");
    Response => ("Follow speed", "跟随速度", "跟隨速度"),
        ("Slow for fine adjustments, fast for moving targets. Strength controls how rapidly the error decays.", "慢速适合微调，快速更容易跟上移动目标。力度越高，靠近准星时越快收敛。", "慢速適合微調，快速更容易跟上移動目標。力度越高，靠近準星時越快收斂。");
    Height => ("Vertical offset", "瞄准高度偏移", "瞄準高度偏移"),
        ("Height relative to the character's origin. Positive offsets move aim up.", "相对角色中心的高度。正数偏上，负数偏下。", "相對角色中心的高度。正數偏上，負數偏下。");
    Lock => ("Target preference", "目标选择", "目標選擇"),
        ("Prefer the current target or follow the enemy closest to the reticle. Release aim to disengage.", "优先保持当前目标，或随时选择最靠近准星的敌人。松开瞄准键立即解除。", "優先保持當前目標，或隨時選擇最靠近準星的敵人。松開瞄準鍵立即解除。");
    Input => ("Activate with", "触发方式", "觸發方式"),
        ("Hold right mouse or LT while aiming on foot. Suspended in menus, on the map, in vehicles and when out of focus.", "步行瞄准时按住右键或手柄 LT。地图、轮盘、菜单、切出窗口及驾驶时暂停。", "步行瞄準時按住右鍵或手把 LT。地圖、輪盤、選單、切出視窗及駕駛時暫停。");
    AimReset => ("Reset aim assist", "恢复原版瞄准", "還原原版瞄準"),
        ("Clear extra tracking and reset this category. Stock aim assist and right-click sensitivity stay untouched.", "清除额外跟随并重置本组参数。保留游戏原有辅助和右键灵敏度。", "清除額外跟隨并重設本組參數。保留遊戲原有輔助和右鍵靈敏度。");
    TrainingPage => ("Training & limits", "训练与上限", "訓練與上限"),
        ("Open the current character's training page. No changes until you confirm.", "进入当前主角的三项训练。仅查看不会改动进度。", "進入目前主角的三項訓練。僅查看不會改動進度。");
    TrainMax => ("Max all three", "三项一键满级", "三項一鍵滿級"),
        ("Raise strength, cardio and focus to level 4. Keep special levels. New levels start at zero progress.", "力量、心肺和专注升至 4 级。保留特殊等级，升级项的级内进度归零。", "力量、心肺和專注升至 4 級。保留特殊等級，升級項的級內進度歸零。");
    TrainPower => ("Strength · health", "力量 · 生命", "力量 · 生命"),
        ("Choose a level, then Apply. Each regular step changes max health by 10. Muscle appearance follows strength.", "选择后点「应用所选等级」。每级改变 10 点生命上限，肌肉外观随力量变化。", "選擇後點「套用所選等級」。每級改變 10 點生命上限，肌肉外觀隨力量變化。");
    TrainCardio => ("Cardio · stamina", "心肺 · 体力", "心肺 · 體力"),
        ("Choose a level, then Apply. Each regular step changes max stamina by 10. No change to sprint speed.", "选择后点「应用所选等级」。每级改变 10 点体力上限，不改跑步速度。", "選擇後點「套用所選等級」。每級改變 10 點體力上限，不改跑步速度。");
    TrainFocus => ("Focus · level", "专注 · 等级", "專注 · 等級"),
        ("Choose a training level, then Apply. Capacity is a separate attribute, not the current charge.", "选择后点「应用所选等级」。专注训练、专注容量和当前能量是不同的数值。", "選擇後點「套用所選等級」。專注訓練、專注容量和目前能量是不同的數值。");
    TrainApply => ("Apply selected levels", "应用所选等级", "套用所選等級"),
        ("Apply only your selections, including lower levels. Progress resets only for changed skills. Save and reload to refresh appearance.", "只改所选项，可以降级。改动项的级内进度归零。外观可能要存档重读后才更新。", "只改所選項，可以降級。改動項的級內進度歸零。外觀可能要存檔重讀後才更新。");
    TrainHold => ("Prevent level loss", "锁定等级防衰退", "鎖定等級防衰退"),
        ("Hold the current lead's minimum levels for this session. Higher levels are kept. Switching leads or reloading clears the lock.", "本局只防掉级，不锁死自然升级。切换角色、读档或关闭全部作弊会解除。", "本局只防掉級，不鎖死自然升級。切換角色、讀檔或關閉全部作弊會解除。");
    TrainCapacity => ("Max focus capacity", "提高专注容量", "提高專注容量"),
        ("Raise the focus capacity rank to 100. Separate from training and unlimited focus. Does not enable infinite charge.", "将专注容量属性提高到 100。与训练等级分开，不会开启无限专注。", "將專注容量屬性提高到 100。與訓練等級分開，不會開啟無限專注。");
    TrainUndo => ("Undo last training edit", "撤销上次训练修改", "復原上次訓練修改"),
        ("Restore the last edit only while this lead and their training progress are unchanged. Releases the lock.", "仅在主角与训练进度未变时，恢复上次修改前的等级、进度和上限，并解除锁定。", "僅在主角與訓練進度未變時，復原上次修改前的等級、進度和上限，並解除鎖定。");
    God => ("Invincibility", "角色无敌", "角色無敵"),
        ("Protect the current character. Release the old character when switching leads.", "持续保护当前角色，切换主角时解除上一个角色的保护。", "持續保護當前角色，切換主角時解除上一個角色的保護。");
    Heal => ("Restore health and vitals", "回满生命和状态", "回滿生命和狀態"),
        ("Restore health, available vitals, stamina and focus immediately.", "立即恢复当前角色的生命、体力等状态，并充满专注。", "立即恢復當前角色的生命、體力等狀態，并充滿專注。");
    Regen => ("Health regeneration", "自动回血", "自動回血"),
        ("Regain health at the selected rate while alive. Does not revive a downed player.", "受伤时按所选速度恢复生命，不复活死亡角色。", "受傷時按所選速度恢復生命，不復活死亡角色。");
    Stamina => ("Unlimited stamina", "无限体力", "無限體力"),
        ("Keep the active character's stamina topped up.", "定期补满当前角色的体力。", "定期補滿當前角色的體力。");
    Focus => ("Unlimited focus", "无限专注", "無限專注"),
        ("Keep the special ability charged. Trigger the ability yourself as usual.", "持续补充特殊能力能量。仍需手动激活专注模式。", "持續補充特殊能力能量。仍需手動激活專注模式。");
    Ammo => ("Infinite clip", "无限弹匣", "無限彈匣"),
        ("Keep the active player's magazine supplied without reloading.", "开启后无需频繁换弹。只作用于当前角色。", "開啟後無需頻繁換彈。只作用於當前角色。");
    Move => ("Run speed", "跑步速度", "跑步速度"),
        ("Change movement speed on foot. Stock restores normal movement.", "步行时生效，关闭后恢复正常移速。", "步行時生效，關閉後恢復正常移速。");
    HighJump => ("Super jump", "超级跳跃", "超級跳躍"),
        ("Add a forward and upward impulse once per jump.", "跳起时额外向前、向上推动一次。", "跳起時額外向前、向上推動一次。");
    Ghost => ("Invisible player", "角色隐身", "角色隱身"),
        ("Hide the player model. This does not disable enemy detection.", "隐藏角色模型，不代表敌人一定看不到你。", "隱藏角色模型，不代表敵人一定看不到你。");
    Stable => ("No ragdoll", "防止摔倒", "防止摔倒"),
        ("Disable ragdoll falls for the active player.", "关闭角色布娃娃摔倒效果。", "關閉角色布娃娃摔倒效果。");
    Launch => ("Launch upward", "原地弹起", "原地彈起"),
        ("Launch straight up on foot. Leave some room to land.", "步行时向上弹起一次，留意落地高度。", "步行時向上彈起一次，留意落地高度。");
    Clear => ("Clear wanted level", "清除通缉", "清除通緝"),
        ("Clear the current wanted level once.", "立即清零当前通缉等级。", "立即清零當前通緝等級。");
    Never => ("Never wanted", "永不通缉", "永不通緝"),
        ("Clear and suppress wanted stars. Restore the previous cap when switched off.", "清除并阻止通缉，关闭时恢复原通缉等级上限。", "清除并阻止通緝，關閉時恢復原通緝等級上限。");
    Police => ("Police ignore you", "警察无视", "警察無視"),
        ("Ask police to ignore the active player.", "让警察忽略当前角色。", "讓警察忽略當前角色。");
    Everyone => ("Everyone ignores you", "所有人无视", "所有人無視"),
        ("Ask others to ignore you. This can affect scripted encounters.", "让周围角色忽略玩家，可能改变任务中角色的反应。", "讓周圍角色忽略玩家，可能改變任務中角色的反應。");
    NoCops => ("No random cops", "停止随机刷警", "停止隨機生成警察"),
        ("Stop random police spawns. Existing officers remain.", "停止随机生成警察，不移除已出现的警察。", "停止隨機生成警察，不移除已出現的警察。");
    Flee => ("Pedestrians flee", "路人避让", "路人避讓"),
        ("Make ambient pedestrians flee the player.", "让周围随机路人主动避开你。", "讓周圍隨機路人主動避開你。");
    WantedLevel => ("Wanted stars", "目标通缉等级", "目標通緝等級"),
        ("Choose a star count, then use Apply wanted level below.", "先选星级，再选择下方的「应用通缉等级」。", "先選星級，再選擇下方的「應用通緝等級」。");
    SetWanted => ("Apply wanted level", "应用通缉等级", "套用通緝等級"),
        ("Set the selected star count once. Turn off Never wanted first.", "按所选星级设置通缉。若已开启永不通缉，请先关闭。", "按所選星級設定通緝。若已開啟永不通緝，請先關閉。");
    Fix => ("Repair vehicle", "一键修车", "一鍵修車"),
        ("Repair body, engine, fuel tank and tyres, then clean the vehicle.", "修复车身、引擎、油箱和轮胎，同时清洗车辆。", "修復車身、引擎、油箱和輪胎，同時清洗車輛。");
    CarGod => ("Vehicle invincibility", "载具无敌", "載具無敵"),
        ("Protect the current vehicle and its tyres. Release them on exit or vehicle change.", "保护当前载具和轮胎。下车或换车时解除。", "保護當前載具和輪胎。下車或換車時解除。");
    AutoFix => ("Auto repair", "自动修车", "自動修車"),
        ("Keep the occupied vehicle repaired and clean.", "乘车时自动修复损坏并保持车身整洁。", "乘車時自動修復損壞并保持車身整潔。");
    Torque => ("Engine power", "动力倍率", "動力倍率"),
        ("Multiply engine power for the current vehicle. High settings can cause wheelspin.", "提升当前载具的动力。倍率高时更容易打滑。", "提升當前載具的動力。倍率高時更容易打滑。");
    Boost => ("Speed boost", "瞬间加速", "瞬間加速"),
        ("Add up to 72 km/h of forward speed once.", "向前加速一次，增加约 72 km/h。", "向前加速一次，增加約 72 km/h。");
    Brake => ("Emergency stop", "紧急刹车", "緊急煞車"),
        ("Stop the current vehicle immediately.", "把当前载具的速度降至零。", "把當前載具的速度降至零。");
    Flip => ("Flip upright", "扶正载具", "扶正載具"),
        ("Level the current vehicle without changing its heading.", "保留原朝向，扶正侧翻或倒扣的载具。", "保留原朝向，扶正側翻或倒扣的載具。");
    Tyres => ("Fix tyres", "修复轮胎", "修復輪胎"),
        ("Repair the current vehicle's tyres.", "立即修复当前载具的轮胎。", "立即修復當前載具的輪胎。");
    Doors => ("Open all doors", "开启全部车门", "開啟所有車門"),
        ("Open available doors on the current vehicle.", "一次打开可用的车门。", "一次打開可用的車門。");
    CloseDoors => ("Close all doors", "关闭全部车门", "關閉所有車門"),
        ("Close the current vehicle's doors.", "一次关闭可用的车门。", "一次關閉可用的車門。");
    Belt => ("Stay on vehicle", "防止被甩出", "防止被甩出"),
        ("Keep the player from being knocked off a vehicle.", "降低被甩出载具的风险。", "降低被甩出載具的風險。");
    CarHop => ("Vehicle hop", "载具跳跃", "載具跳躍"),
        ("Give the current vehicle an upward and forward impulse.", "让载具向前上方跳跃一次。", "讓載具向前上方跳躍一次。");
    CarGhost => ("Invisible vehicle", "载具隐身", "載具隱身"),
        ("Hide the occupied vehicle. Restore visibility when leaving.", "隐藏当前载具的模型，下车时解除。", "隱藏當前載具的模型，下車時解除。");
    Wash => ("Wash vehicle", "清洗载具", "清洗載具"),
        ("Remove dirt without repairing damage.", "清除污渍，不修理损伤。", "清除污漬，不修理損傷。");
    Gravity => ("Gravity", "重力", "重力"),
        ("Adjust world gravity. Stock returns to normal gravity.", "改变整个场景的重力。原版档恢复正常重力。", "改變整個場景的重力。原版恢復正常重力。");
    Slow => ("Game speed", "时间流速", "時間流速"),
        ("Slow down the game, not the display's frame-rate setting.", "降低游戏时间流速，不改变设备输出帧率设置。", "降低遊戲時間流速，不改變設備輸出幀率設定。");
    Clock => ("Hour of day", "目标时间", "目標時間"),
        ("Choose an hour, then use Set time below.", "选择整点，再执行下方的「设置时间」。", "選擇整點，再執行下方的「設定時間」。");
    SetClock => ("Set time", "设置时间", "設定時間"),
        ("Move the in-game clock to the selected hour.", "将游戏时钟设到所选整点。", "將遊戲時鐘設到所選整點。");
    Freeze => ("Freeze clock", "冻结时钟", "凍結時鐘"),
        ("Pause the clock without stopping movement.", "保持当前游戏时刻，角色依然可以行动。", "保持當前遊戲時刻，角色依然可以行動。");
    Weather => ("Hold weather", "锁定天气", "鎖定天氣"),
        ("Hold the selected weather. Stock returns control to the game.", "持续保持所选天气，原版档交还游戏自动控制。", "持續保持所選天氣，原版交還遊戲自動控制。");
    Lightning => ("Lightning flash", "闪电", "閃電"),
        ("Request one flash of lightning.", "在当前天气下触发一次闪电。", "在當前天氣下觸發一次閃電。");
    Night => ("Night vision", "夜视", "夜視"),
        ("Turn off to remove our night vision. An existing scene filter takes priority.", "关闭时移除夜视，不覆盖已有剧情滤镜。若仍偏绿，可用下方的「清除画面滤镜」。", "關閉時移除夜視，不覆蓋已有劇情濾鏡。若仍偏綠，可用下方的「清除畫面濾鏡」。");
    ClearFilter => ("Clear screen filter", "清除画面滤镜", "清除畫面濾鏡"),
        ("Only if the tint remains. Confirm twice to turn off night vision and clear the current preset, including a scene filter.", "仅在颜色残留时使用。确认两次，关闭夜视并清除当前画面滤镜，可能影响剧情滤镜。", "僅在顏色殘留時使用。確認兩次，關閉夜視並清除目前畫面濾鏡，可能影響劇情濾鏡。");
    Traffic => ("Traffic density", "车流密度", "車流密度"),
        ("Change new traffic and parked vehicle density without removing existing vehicles.", "改变后续生成的车流和停放车辆数量，不清空现有车辆。", "改變後續生成的車流和停放車輛數量，不清空現有車輛。");
    Peds => ("Pedestrian density", "人群密度", "人群密度"),
        ("Change the density of newly spawned pedestrians.", "改变后续生成的路人数量。", "改變後續生成的路人數量。");
    Cash => ("Add $250,000", "增加 $250,000", "增加 $250,000"),
        ("Confirm twice to request story cash. The wallet has a cap. This affects your current save.", "再次确认后触发故事模式现金奖励。钱包有上限，影响当前存档。", "再次確認後觸發故事模式現金獎勵。錢包有上限，影響目前存檔。");
    WeaponGroup => ("Weapon class", "武器类别", "武器類別"),
        ("Choose a weapon class, then a weapon.", "选择武器类别，然后挑选具体武器。", "選擇武器類別，然後挑選具體武器。");
    Weapon => ("Weapon", "武器型号", "武器型號"),
        ("Choose a weapon. Use Give weapon below to receive it.", "只选择，不发放。选择下方的「领取武器」才会生效。", "只選擇，不發放。選擇下方的「領取武器」才會生效。");
    Give => ("Give weapon", "领取武器", "領取武器"),
        ("Confirm twice to receive the selected weapon in this playthrough.", "再次确认后发放所选武器，影响当前存档。", "再次確認後發放所選武器，影響目前存檔。");
    ModelGroup => ("Vehicle class", "载具类别", "載具類別"),
        ("Choose a class, then a vehicle.", "先选类别，再选具体型号。", "先選類別，再選具體型號。");
    Model => ("Vehicle model", "载具型号", "載具型號"),
        ("Choose a model. Use Spawn vehicle below to place it.", "只选择，不生成。下一行才会生成载具。", "只選擇，不生成。下一行才會生成載具。");
    Spawn => ("Spawn vehicle", "生成载具", "生成載具"),
        ("Place the selected vehicle in front of you. Use in an open space.", "在前方生成所选载具。请在空旷地带使用并留出空间。", "在前方生成所選載具。請在空曠地帶使用并留出空間。");
    Slot => ("Location slot", "位置槽位", "位置欄位"),
        ("Choose a location slot kept only until you exit.", "选择本次运行的记忆槽位，不写入存档。", "選擇本次運行的記憶槽位，不寫入存檔。");
    Mark => ("Mark here", "记住当前位置", "記住目前位置"),
        ("Store your current position in the selected slot. Marking again replaces it.", "记住玩家或当前载具的位置。重复使用会更新所选槽位。", "記住玩家或當前載具的位置。重復使用會更新所選槽位。");
    Return => ("Go to saved position", "回到记录点", "回到記錄點"),
        ("Return to the selected spot with your vehicle. Use Undo to go back.", "带上当前载具回到记录点。可从下一行撤回。", "帶上當前載具回到記錄點。可從下一行撤回。");
    Undo => ("Undo last move", "撤销上次传送", "復原上次傳送"),
        ("Return to the location before the last teleport.", "返回上一次传送前的位置。", "返回上一次傳送前的位置。");
    Step => ("Step distance", "前移距离", "前移距離"),
        ("Choose how far to move forward, then use the next row.", "选择前移的距离，下一行执行。", "選擇前移的距離，下一行執行。");
    Forward => ("Step forward", "向前移动", "向前移動"),
        ("Move forward once without changing direction. Check that the landing area is clear.", "向前移动一次，保留原方向。请先确认前方有空地。", "向前移動一次，保留原方向。請先確認前方有空地。");
    Waypoint => ("Go to nearby waypoint", "传送至附近导航点", "傳送至附近導航點"),
        ("Set a waypoint first. Only nearby ground that is already loaded and verified is used.", "先在地图标点。只前往已加载、地面高度可确认的地点，不悬空等待。", "先在地圖標點。只前往已載入、地面高度可確認的地點，不懸空等待。");
    Up => ("Step up 2 m", "向上移动 2 米", "向上移動 2 公尺"),
        ("Move up by two metres to get unstuck.", "垂直向上移动两米，可用来脱困。", "垂直向上移動兩米，可用來脫困。");
    Reset => ("Reset all cheats", "关闭全部作弊", "關閉全部作弊"),
        ("Turn off all ongoing effects and reset options. Cash, items and completed actions are not undone.", "关闭持续效果并重置参数。已领物品、现金和已执行的动作不会撤销。", "關閉持續效果并重設參數。已領物品、現金和已執行的動作不會撤銷。");
}

use Tool::*;

// Numbered names in the value column keep category navigation discoverable
// without shrinking the three existing settings columns.
type Text = [&'static str; 3];

fn text([en, cn, tw]: Text) -> &'static str {
    tr(en, cn, tw)
}

pub(super) const GROUPS: &[(Text, &[Tool])] = &[
    (
        ["Quick access", "常用", "常用"],
        &[
            Strength, God, Heal, Ammo, Stamina, Focus, Never, Clear, Fix, CarGod, Cash,
        ],
    ),
    (
        ["Aim assist", "辅助瞄准", "輔助瞄準"],
        &[
            Strength, AimPreset, Cone, Distance, Response, Height, Lock, Input, AimReset,
        ],
    ),
    (
        ["Player", "角色", "角色"],
        &[
            TrainingPage,
            God,
            Heal,
            Regen,
            Stamina,
            Focus,
            Ammo,
            Move,
            HighJump,
            Stable,
            Ghost,
        ],
    ),
    (
        ["Wanted & AI", "通缉与路人", "通緝與路人"],
        &[
            Never,
            Clear,
            WantedLevel,
            SetWanted,
            Police,
            Everyone,
            NoCops,
            Flee,
        ],
    ),
    (
        ["Vehicle", "载具", "載具"],
        &[
            CarGod, Fix, AutoFix, Torque, Boost, Brake, Flip, Belt, Tyres, CarHop, CarGhost,
        ],
    ),
    (
        ["World", "世界与时间", "世界與時間"],
        &[
            Weather,
            Clock,
            SetClock,
            Freeze,
            Slow,
            Gravity,
            Night,
            ClearFilter,
            Lightning,
            Traffic,
            Peds,
        ],
    ),
    (
        ["Gear & garage", "物品与车库", "物品與車庫"],
        &[
            Cash,
            WeaponGroup,
            Weapon,
            Give,
            ModelGroup,
            Model,
            Spawn,
            Wash,
            Doors,
            CloseDoors,
        ],
    ),
    (
        ["Travel", "移动与传送", "移動與傳送"],
        &[
            Slot, Mark, Return, Undo, Waypoint, Step, Forward, Up, Launch,
        ],
    ),
    (
        ["Player · Training", "角色 · 三项训练", "角色 · 三項訓練"],
        &[
            TrainMax,
            TrainPower,
            TrainCardio,
            TrainFocus,
            TrainApply,
            TrainHold,
            TrainCapacity,
            TrainUndo,
        ],
    ),
];

pub(super) const TRAINING_TAB: usize = GROUPS.len() - 1;
pub(super) const TRAINING_TOOLS: &[Tool] = GROUPS[TRAINING_TAB].1;

const PRESET_FIELDS: [Tool; 4] = [Strength, Cone, Distance, Response];
const PRESETS: &[(Text, [u8; 4])] = &[
    (["Custom", "自定义", "自訂"], [0; 4]),
    (["Gentle +50%", "轻柔 +50%", "輕柔 +50%"], [2, 2, 2, 1]),
    (["Balanced +100%", "均衡 +100%", "均衡 +100%"], [4, 2, 3, 2]),
    (["Strong +200%", "强力 +200%", "強力 +200%"], [8, 4, 4, 4]),
    (["Maximum +300%", "极强 +300%", "極強 +300%"], [12, 6, 5, 5]),
];

pub(super) const GAIN: [u16; 13] = [0, 25, 50, 75, 100, 125, 150, 175, 200, 225, 250, 275, 300];
pub(super) const ANGLES: [u8; 8] = [2, 3, 4, 6, 8, 10, 12, 15];
pub(super) const RANGES: [u8; 7] = [10, 20, 35, 50, 75, 100, 150];
pub(super) const HEIGHT_CM: [i16; 9] = [-20, -10, 0, 10, 20, 30, 40, 50, 60];
pub(super) const TURN_DPS: [u16; 6] = [20, 40, 60, 90, 120, 180];
pub(super) const HEALTH_S: [i32; 5] = [0, 2, 5, 10, 25];
pub(super) const SPEEDS: [f32; 6] = [1.0, 1.25, 1.5, 2.0, 2.5, 3.0];
pub(super) const POWER: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 5.0];
pub(super) const FLOW: [f32; 5] = [1.0, 0.75, 0.5, 0.25, 0.1];
pub(super) const DENSITY: [f32; 6] = [1.0, 0.75, 0.5, 0.25, 0.0, 1.5];
pub(super) const STEPS: [u8; 5] = [2, 5, 10, 15, 25];
pub(super) const SLOTS: usize = 5;
pub(super) const WEATHER: &[(&str, Text)] = &[
    ("", ["Stock", "原版", "原版"]),
    ("sunny", ["Sunny", "晴天", "晴天"]),
    ("am_clear", ["Clear", "晴朗", "晴朗"]),
    ("am_mixed", ["Mixed", "多云", "多雲"]),
    ("overcast", ["Overcast", "阴天", "陰天"]),
    ("fog", ["Fog", "雾天", "霧天"]),
    ("am_fog", ["Heavy fog", "浓雾", "濃霧"]),
    ("drizzle", ["Drizzle", "小雨", "小雨"]),
    ("am_heavyrain", ["Heavy rain", "暴雨", "暴雨"]),
    ("am_thunder_storm", ["Thunderstorm", "雷雨", "雷雨"]),
    ("am_thunder_lightning_au", ["Lightning", "雷电", "雷電"]),
    (
        "am_tropical_storm",
        ["Tropical storm", "热带风暴", "熱帶風暴"],
    ),
    ("hurricane", ["Hurricane", "飓风", "颶風"]),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Options([u8; Tool::ALL.len()]);

impl Default for Options {
    fn default() -> Self {
        let mut o = Self([0; Tool::ALL.len()]);
        for (tool, value) in [
            (Cone, 3),
            (Distance, 3),
            (Response, 3),
            (Height, 5),
            (Clock, 12),
            (WantedLevel, 1),
        ] {
            o.0[tool as usize] = value;
        }
        o
    }
}

impl Tool {
    pub(crate) fn action(self) -> bool {
        matches!(
            self,
            TrainingPage
                | TrainMax
                | TrainApply
                | TrainHold
                | TrainCapacity
                | TrainUndo
                | Heal
                | Launch
                | Clear
                | SetWanted
                | Fix
                | Boost
                | Brake
                | Flip
                | Tyres
                | Doors
                | CloseDoors
                | CarHop
                | Wash
                | SetClock
                | Lightning
                | ClearFilter
                | Cash
                | Give
                | Spawn
                | Mark
                | Return
                | Undo
                | Forward
                | Waypoint
                | Up
                | AimReset
                | Reset
        )
    }

    pub(super) fn confirm(self) -> bool {
        matches!(
            self,
            Cash | Give
                | ClearFilter
                | TrainMax
                | TrainApply
                | TrainHold
                | TrainCapacity
                | TrainUndo
        )
    }

    pub(super) fn training(self) -> bool {
        TRAINING_TOOLS.contains(&self)
    }

    pub(super) fn edits_training(self) -> bool {
        self.training() && self.action()
    }

    pub(crate) fn toggle(self) -> bool {
        matches!(
            self,
            God | Stamina
                | Focus
                | Ammo
                | HighJump
                | Ghost
                | Stable
                | Never
                | Police
                | Everyone
                | NoCops
                | Flee
                | CarGod
                | AutoFix
                | Belt
                | CarGhost
                | Freeze
                | Night
        )
    }

    pub(super) fn aim(self) -> bool {
        matches!(
            self,
            Strength | AimPreset | Cone | Distance | Response | Height | Lock | Input
        )
    }

    pub(super) fn for_car(self) -> bool {
        matches!(
            self,
            CarGod
                | AutoFix
                | Torque
                | CarGhost
                | Fix
                | Tyres
                | Boost
                | Brake
                | Flip
                | Doors
                | CloseDoors
                | CarHop
                | Wash
        )
    }

    pub(super) fn selection(self) -> bool {
        matches!(
            self,
            Group
                | TrainPower
                | TrainCardio
                | TrainFocus
                | AimPreset
                | Step
                | Slot
                | Clock
                | WantedLevel
                | WeaponGroup
                | Weapon
                | ModelGroup
                | Model
                | Cone
                | Distance
                | Response
                | Height
                | Lock
                | Input
        )
    }
}

impl Options {
    pub fn at(self, t: Tool) -> usize {
        self.0[t as usize] as usize
    }
    pub fn on(self, t: Tool) -> bool {
        self.at(t) != 0
    }

    pub fn group(&self) -> &'static [Tool] {
        GROUPS[self.at(Group)].1
    }

    pub fn active(self) -> usize {
        Tool::ALL
            .iter()
            .filter(|&&t| !t.selection() && self.on(t))
            .count()
    }

    pub fn count(self, t: Tool) -> usize {
        match t {
            Group => GROUPS.len(),
            TrainPower | TrainCardio | TrainFocus => 5,
            Strength => GAIN.len(),
            AimPreset => PRESETS.len(),
            Cone => ANGLES.len(),
            Distance => RANGES.len(),
            Response => TURN_DPS.len(),
            Height => HEIGHT_CM.len(),
            Lock => 2,
            Input => 3,
            Regen => HEALTH_S.len(),
            Move => SPEEDS.len(),
            Torque => POWER.len(),
            WantedLevel => 5,
            Clock => 24,
            Gravity => 4,
            Slow => FLOW.len(),
            Weather => WEATHER.len(),
            Traffic | Peds => DENSITY.len(),
            WeaponGroup => WEAPONS.len(),
            Weapon => WEAPONS[self.at(WeaponGroup)].items.len(),
            ModelGroup => MODELS.len(),
            Model => MODELS[self.at(ModelGroup)].items.len(),
            Slot => SLOTS,
            Step => STEPS.len(),
            _ if t.toggle() => 2,
            _ => 0,
        }
    }

    pub fn set(&mut self, t: Tool, value: usize) -> bool {
        if value >= self.count(t) || self.at(t) == value {
            return false;
        }
        self.0[t as usize] = value as u8;
        match t {
            AimPreset if value != 0 => {
                for (field, val) in PRESET_FIELDS.into_iter().zip(PRESETS[value].1) {
                    self.0[field as usize] = val;
                }
            }
            t if PRESET_FIELDS.contains(&t) => self.0[AimPreset as usize] = 0,
            WeaponGroup => self.0[Weapon as usize] = 0,
            ModelGroup => self.0[Model as usize] = 0,
            _ => {}
        }
        true
    }

    pub fn clear_levels(&mut self) {
        for t in [TrainPower, TrainCardio, TrainFocus] {
            self.0[t as usize] = 0;
        }
    }

    pub fn reset(&mut self, aim_only: bool) {
        let defaults = Self::default();
        for &t in Tool::ALL {
            if t != Group && (!aim_only || t.aim()) {
                self.0[t as usize] = defaults.0[t as usize];
            }
        }
    }

    pub fn weapon(self) -> (&'static str, u32) {
        WEAPONS[self.at(WeaponGroup)].items[self.at(Weapon)]
    }

    pub fn model(self) -> (&'static str, u64) {
        MODELS[self.at(ModelGroup)].items[self.at(Model)]
    }

    pub fn value(self, t: Tool, at: usize) -> String {
        let i = at.min(self.count(t).saturating_sub(1));
        let stock = tr("Stock", "原版", "原版");
        let off = tr("Off", "关闭", "關閉");
        let on = tr("On", "开启", "開啟");
        if t.toggle() {
            return if i == 0 { off } else { on }.to_owned();
        }
        if i == 0
            && matches!(
                t,
                Strength | Move | Torque | Gravity | Slow | Traffic | Peds
            )
        {
            return stock.into();
        }
        match t {
            Group => format!("{}/{}  {}", i + 1, GROUPS.len(), text(GROUPS[i].0)),
            TrainingPage => tr("Open ›", "进入 ›", "進入 ›").to_owned(),
            TrainPower | TrainCardio | TrainFocus if i == 0 => {
                tr("Keep", "不改", "不改").to_owned()
            }
            TrainPower | TrainCardio | TrainFocus => format!("Lv. {i}"),
            Strength => format!("+{}%", GAIN[i]),
            AimPreset if i == 0 && !self.on(Strength) => stock.into(),
            AimPreset => text(PRESETS[i].0).to_owned(),
            Cone => format!("{}°", ANGLES[i]),
            Distance => format!("{} m", RANGES[i]),
            Response => format!("{}°/s", TURN_DPS[i]),
            Height => format!("{:+} cm", HEIGHT_CM[i]),
            Lock => [
                tr("Keep target", "保持目标", "保持目標"),
                tr("Closest to reticle", "靠近准星", "靠近準星"),
            ][i]
                .into(),
            Input => [
                tr("RMB or LT", "鼠标右键 / LT", "滑鼠右鍵 / LT"),
                tr("RMB only", "仅右键", "僅右鍵"),
                tr("LT only", "仅手柄 LT", "僅手把 LT"),
            ][i]
                .into(),
            Regen if i == 0 => off.into(),
            Regen => format!("+{} HP/s", HEALTH_S[i]),
            Move => format!("{}x", SPEEDS[i]),
            Torque => format!("{}x", POWER[i]),
            WantedLevel => format!("{} / 5", i + 1),
            Clock => format!("{i:02}:00"),
            Gravity => [
                stock,
                tr("Low", "低重力", "低重力"),
                tr("Very low", "极低重力", "極低重力"),
                tr("Zero", "零重力", "零重力"),
            ][i]
                .into(),
            Slow => format!("{}x", FLOW[i]),
            Weather => text(WEATHER[i].1).to_owned(),
            Traffic | Peds => format!("{}%", (DENSITY[i] * 100.0) as u32),
            WeaponGroup => text(WEAPONS[i].names).to_owned(),
            Weapon => WEAPONS[self.at(WeaponGroup)].items[i].0.into(),
            ModelGroup => text(MODELS[i].names).to_owned(),
            Model => MODELS[self.at(ModelGroup)].items[i].0.into(),
            Slot => format!("{} / {SLOTS}", i + 1),
            Step => format!("{} m", STEPS[i]),
            AimReset | Reset => tr("Reset", "重置", "重設").into(),
            _ => tr("Run", "执行", "執行").into(),
        }
    }
}
