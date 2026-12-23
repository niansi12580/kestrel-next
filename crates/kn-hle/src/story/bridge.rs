//! Shared state at the menu/script boundary. The UI edits options or posts
//! one bounded, typed action. No call into the game while this mutex is held.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::aim::Feed;
use super::backup::{self, Failure};
use super::catalog::{Options, Tool, Tool::*, tr};
use super::native::Entity;
use super::training::Readout;
use kn_gpu::overlay::Tone;

const FRESH: Duration = Duration::from_millis(900);
const CONFIRM_TIME: Duration = Duration::from_secs(3);
const NOTICE_TIME: Duration = Duration::from_millis(2600);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Support(u128);

impl Support {
    pub fn block(&mut self, tools: &[Tool]) {
        for &tool in tools {
            self.0 |= 1u128 << tool as usize;
        }
    }

    pub fn has(self, t: Tool) -> bool {
        self.0 & (1u128 << t as usize) == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Waiting,
    Unavailable,
    OfflineOnly,
    Loading,
    Ready,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Scene {
    pub mode: Mode,
    pub player: Entity,
    pub car: Entity,
    pub health: i32,
    pub stars: i32,
    pub hour: i32,
    pub minute: i32,
    pub wallet: Option<i32>,
    pub marked: u8,
    pub undo: bool,
    pub night_busy: bool,
    pub training: Option<Readout>,
    pub training_fault: bool,
    pub training_epoch: u64,
    pub discovery: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Reply {
    Done,
    Requested,
    EnterCar,
    OnFoot,
    NoSpot,
    NoWaypoint,
    NoGround,
    Refused,
    DisableNever,
    Stale,
    SaveFirst,
    BackupFailed,
    NoTraining,
    PickLevels,
    Unchanged,
    RankConflict,
    Trained,
    PartialStat,
    Locked,
    Unlocked,
    RolledBack,
    CheckBackup,
}

impl Reply {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::NoTraining => tr("Waiting for training data", "等待训练数据", "等候訓練資料"),
            Self::PickLevels => tr("Select a level first", "请先选择等级", "請先選擇等級"),
            Self::Unchanged => tr("Already at target", "已是目标值", "已是目標值"),
            Self::RankConflict => tr(
                "Rank changed; retry later",
                "属性有加成或变化，请稍后再试",
                "屬性有加成或變化，請稍後再試",
            ),
            Self::Trained => tr("Applied and verified", "已应用并回读", "已套用並核對"),
            Self::PartialStat => tr(
                "Level OK; stat unavailable",
                "等级已改，部分统计未同步",
                "等級已改，部分統計未同步",
            ),
            Self::Locked => tr("Level floor on", "已锁定最低等级", "已鎖定最低等級"),
            Self::Unlocked => tr("Level floor off", "已解除锁定", "已解除鎖定"),
            Self::RolledBack => tr("Rejected; restored", "未通过，已回退", "未通過，已還原"),
            Self::CheckBackup => tr(
                "Verify backup before saving",
                "校验异常，请勿存档并检查备份",
                "核對異常，請勿存檔並檢查備份",
            ),
            Self::Done => tr("Done", "已执行", "已執行"),
            Self::Requested => tr(
                "Requested; check wallet",
                "已请求，留意钱包变化",
                "已請求，留意錢包變化",
            ),
            Self::EnterCar => tr("Get in a vehicle first", "请先上车", "請先上車"),
            Self::OnFoot => tr("Get out of the vehicle first", "请先下车", "請先下車"),
            Self::NoSpot => tr("No location recorded", "还没有记录位置", "還沒有記錄位置"),
            Self::NoWaypoint => tr(
                "Place a map waypoint first",
                "请先在地图上标点",
                "請先在地圖上標點",
            ),
            Self::NoGround => tr(
                "No loaded ground nearby",
                "附近没有可确认的落脚点",
                "附近沒有可確認的落腳點",
            ),
            Self::Refused => tr(
                "Not applied by the game",
                "游戏未接受本次操作",
                "遊戲未接受本次操作",
            ),
            Self::DisableNever => tr(
                "Turn off Never wanted first",
                "请先关闭永不通缉",
                "請先關閉永不通緝",
            ),
            Self::SaveFirst => tr(
                "Save your game first, then retry",
                "请先在游戏内存档，再试一次",
                "請先在遊戲內存檔，再試一次",
            ),
            Self::BackupFailed => tr(
                "Backup failed; not applied. Check disk and retry",
                "备份失败，未生效。检查磁盘和权限后重试",
                "備份失敗，未生效。檢查磁碟和權限後重試",
            ),
            Self::Stale => tr(
                "Expired or scene changed",
                "操作超时或场景已变化",
                "操作逾時或場景已變化",
            ),
        }
    }

    fn ok(self) -> bool {
        matches!(
            self,
            Self::Done
                | Self::Requested
                | Self::Trained
                | Self::Unchanged
                | Self::Locked
                | Self::Unlocked
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Job {
    pub tool: Tool,
    pub options: Options,
    scene: Scene,
    posted: Instant,
}

impl Job {
    pub fn training(self) -> Option<Readout> {
        self.scene.training
    }
    pub fn epoch(self) -> u64 {
        self.scene.training_epoch
    }

    pub fn valid(self, now: Instant, player: Entity, car: Entity) -> bool {
        // Training has a separate verified save copy and checks the full
        // skill snapshot again. Other one-shot tools keep the normal TTL.
        let timeout = if self.tool.edits_training() {
            Duration::from_secs(8)
        } else {
            FRESH
        };
        now.saturating_duration_since(self.posted) <= timeout
            && player == self.scene.player
            && car == self.scene.car
    }
}

#[derive(Default)]
struct Shared {
    options: Options,
    support: Support,
    scene: Scene,
    heartbeat: Option<Instant>,
    pending: Option<Job>,
    busy: Option<Tool>,
    notice: Option<(Tool, Reply, Instant)>,
    // One verified checkpoint for this process, even if all effects reset.
    protected: bool,
    saving: Option<(Job, backup::Completion)>,
}

impl Shared {
    fn ready(&self, now: Instant) -> bool {
        self.scene.mode == Mode::Ready
            && self
                .heartbeat
                .is_some_and(|t| now.saturating_duration_since(t) <= FRESH)
    }
}

pub(super) struct Bridge {
    root: PathBuf,
    shared: Mutex<Shared>,
    pub feed: Feed,
    training_epoch: AtomicU64,
    story_visible: AtomicBool,
}

#[cfg(test)]
impl Default for Bridge {
    fn default() -> Self {
        // Existing model-only fixtures have no filesystem. Integration tests
        // use Bridge::new and the production worker.
        let bridge = Self::new(PathBuf::new());
        bridge.lock().protected = true;
        bridge
    }
}

impl Bridge {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            shared: Mutex::new(Shared::default()),
            feed: Feed::default(),
            training_epoch: AtomicU64::new(0),
            story_visible: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn story_visible(&self) -> bool {
        self.story_visible.load(Ordering::Acquire)
    }

    pub fn training_epoch(&self) -> u64 {
        self.training_epoch.load(Ordering::Acquire)
    }

    pub fn setup(&self, mode: Mode, support: Support) {
        let mut s = self.lock();
        s.support = support;
        s.scene.mode = mode;
        if matches!(mode, Mode::Unavailable | Mode::OfflineOnly) {
            s.options.reset(false);
            s.scene.training = None;
            self.training_epoch.fetch_add(1, Ordering::AcqRel);
            s.pending = None;
            s.saving = None;
            s.busy = None;
            self.feed.configure(s.options);
        }
    }

    // Called only after the normal value, scene and confirmation checks.
    // Keep the proposed state private until every copied byte is verified.
    fn defer(&self, s: &mut Shared, request: Job) {
        match backup::start(self.root.clone()) {
            Ok(rx) => s.saving = Some((request, rx)),
            Err(error) => {
                tracing::warn!(%error, "story: cannot start save worker");
                s.notice = Some((request.tool, Reply::BackupFailed, request.posted));
            }
        }
    }

    fn poll_backup(&self, s: &mut Shared, now: Instant) {
        let Some((request, rx)) = s.saving.as_ref() else {
            return;
        };
        let request = *request;
        let t = request.tool;
        if s.scene.mode != Mode::Ready
            || s.scene.player != request.scene.player
            || s.scene.car != request.scene.car
            || !s.support.has(t)
            || t.edits_training()
                && (s.scene.training != request.training()
                    || request.epoch() != self.training_epoch())
            || now.saturating_duration_since(request.posted) > Duration::from_secs(8)
        {
            s.saving = None;
            s.notice = Some((t, Reply::Stale, now));
            return;
        }
        let answer = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Err(Failure::NoSave)) => Some(Reply::SaveFirst),
            Err(TryRecvError::Disconnected) | Ok(Err(Failure::Io)) => Some(Reply::BackupFailed),
            Ok(Ok(())) => None,
        };
        s.saving = None;
        if let Some(error) = answer {
            s.notice = Some((t, error, now));
            return;
        }
        s.protected = true;
        if t.action() {
            // A slow disk must not replay an old one-shot in a new scene.
            // The next script tick still rechecks the original time and IDs.
            s.pending = Some(request);
        } else {
            s.options = request.options;
            if t.aim() {
                self.feed.configure(s.options);
            }
            tracing::info!(?t, value = s.options.at(t), "story: option after backup");
        }
    }

    pub fn begin(&self) -> (Options, Option<Job>) {
        let mut s = self.lock();
        let job = s.pending.take();
        s.busy = job.map(|j| j.tool);
        (s.options, job)
    }

    pub fn finish(&self, scene: Scene, response: Option<Reply>, now: Instant) {
        let mut s = self.lock();
        if s.scene
            .training
            .is_some_and(|old| scene.training.is_none_or(|v| !v.same_actor(old)))
        {
            s.options.clear_levels();
        }
        s.scene = scene;
        s.heartbeat = Some(now);
        self.poll_backup(&mut s, now);
        if let Some(tool) = s.busy.take() {
            let answer = response.unwrap_or(Reply::Stale);
            if tool == ClearFilter && answer == Reply::Done {
                s.options.set(Night, 0);
            }
            if tool.edits_training()
                && matches!(
                    answer,
                    Reply::Trained | Reply::PartialStat | Reply::Unchanged
                )
            {
                s.options.clear_levels();
            }
            s.notice = Some((tool, answer, now));
            drop(s);
            tracing::info!(?tool, ?answer, "story: action");
        }
    }
}

pub(crate) struct Deck {
    link: Option<Arc<Bridge>>,
    armed: Option<(Tool, Instant, Option<Readout>)>,
    refresh: Option<Instant>,
}

impl Default for Deck {
    fn default() -> Self {
        Self {
            link: super::BRIDGE.get().cloned(),
            armed: None,
            refresh: None,
        }
    }
}

impl Deck {
    #[cfg(test)]
    pub(crate) fn mock() -> Self {
        let link = Arc::new(Bridge::default());
        let scene = Scene {
            mode: Mode::Ready,
            player: Entity(1, 0),
            health: 180,
            training: Some(Readout::sample(Entity(1, 0))),
            hour: 12,
            ..Scene::default()
        };
        link.finish(scene, None, Instant::now());
        Self {
            link: Some(link),
            ..Self::default()
        }
    }

    #[cfg(all(test, feature = "diagnostics"))]
    pub(crate) fn preview_before_first_effect(&self) {
        self.link.as_ref().unwrap().lock().protected = false;
    }

    #[cfg(test)]
    pub(super) fn fixture(link: Arc<Bridge>) -> Self {
        link.story_visible.store(true, Ordering::Release);
        Self {
            link: Some(link),
            ..Self::default()
        }
    }

    pub(crate) fn show_story(&self, visible: bool) {
        if let Some(link) = &self.link
            && link.story_visible.swap(visible, Ordering::AcqRel)
            && !visible
        {
            // Cancel unclaimed training jobs immediately, even if the
            // page reopens before the next game tick. Keep active locks.
            let mut s = link.lock();
            if s.saving
                .as_ref()
                .is_some_and(|(j, _)| j.tool.edits_training())
            {
                s.saving = None;
            }
            if s.pending.is_some_and(|j| j.tool.edits_training()) {
                s.pending = None;
            }
            s.options.clear_levels();
        }
    }

    pub(crate) fn visible(&self) -> bool {
        self.link.is_some()
    }

    pub(crate) fn page_name() -> &'static str {
        tr("Cheats", "作弊", "作弊")
    }

    pub(crate) fn rows(&self) -> Vec<Tool> {
        let mut rows = vec![Group];
        rows.extend_from_slice(self.options().group());
        rows.push(Reset);
        rows
    }

    fn options(&self) -> Options {
        self.link
            .as_ref()
            .map_or_else(Options::default, |l| l.lock().options)
    }

    pub(crate) fn count(&self, t: Tool) -> usize {
        self.options().count(t)
    }
    pub(crate) fn current(&self, t: Tool) -> usize {
        self.options().at(t)
    }

    pub(crate) fn refresh_due(&mut self, now: Instant) -> bool {
        if self.refresh.is_some_and(|at| now < at) {
            return false;
        }
        self.refresh = Some(now + Duration::from_millis(180));
        true
    }

    pub(crate) fn disarm(&mut self) {
        self.armed = None;
    }

    pub(crate) fn apply(&mut self, t: Tool, value: usize) {
        self.disarm();
        let Some(link) = &self.link else { return };
        let mut s = link.lock();
        if s.saving.is_some()
            || t.training()
                && (s.scene.training.is_none_or(|v| v.special(t))
                    || s.busy.is_some()
                    || s.pending.is_some())
            || !s.support.has(t)
            || t == AimPreset && !s.support.has(Strength)
            || !s.ready(Instant::now()) && (!t.selection() || t == AimPreset) && value != 0
        {
            return;
        }
        let mut next = s.options;
        if next.set(t, value) {
            if t == Group {
                next.clear_levels();
            }
            s.notice = None;
            if !s.protected && next.active() != 0 {
                let job = Job {
                    tool: t,
                    options: next,
                    scene: s.scene,
                    posted: Instant::now(),
                };
                link.defer(&mut s, job);
                return;
            }
            s.options = next;
            if t.aim() {
                link.feed.configure(s.options);
            }
            drop(s);
            tracing::info!(?t, value, "story: option");
        }
    }

    pub(crate) fn trigger(&mut self, t: Tool) {
        self.trigger_at(t, Instant::now());
    }

    pub(super) fn trigger_at(&mut self, t: Tool, now: Instant) {
        let armed = self.armed.take();
        let Some(link) = &self.link else { return };
        if !t.action() {
            return;
        }
        let mut s = link.lock();
        if t == TrainingPage {
            if s.saving.is_none() {
                s.options.set(Group, super::catalog::TRAINING_TAB);
                s.options.clear_levels();
                s.notice = None;
            }
            return;
        }
        if matches!(t, Reset | AimReset) {
            s.options.reset(t == AimReset);
            // Drop the receiver, not the worker: no late application or
            // partially published backup if Reset is used during I/O.
            if t == Reset || s.saving.as_ref().is_some_and(|(job, _)| job.tool.aim()) {
                s.saving = None;
            }
            if t == Reset {
                self.armed = None;
                link.training_epoch.fetch_add(1, Ordering::AcqRel);
                s.pending = None;
                if let Some(v) = &mut s.scene.training {
                    v.locked = false;
                }
            }
            s.notice = None;
            link.feed.configure(s.options);
            drop(s);
            tracing::info!(?t, "story: reset");
            return;
        }
        if !s.support.has(t)
            || !s.ready(now)
            || s.pending.is_some()
            || s.busy.is_some()
            || s.saving.is_some()
        {
            return;
        }
        let mut ticket = None;
        if t.edits_training() {
            let Some(view) = s.scene.training else {
                s.notice = Some((
                    t,
                    if s.scene.training_fault {
                        Reply::CheckBackup
                    } else {
                        Reply::NoTraining
                    },
                    now,
                ));
                return;
            };
            if t == TrainHold && view.locked {
                link.training_epoch.fetch_add(1, Ordering::AcqRel);
                if let Some(v) = &mut s.scene.training {
                    v.locked = false;
                }
                s.notice = Some((t, Reply::Unlocked, now));
                return;
            }
            if let Some(reason) = view.no_op(t, s.options) {
                s.notice = Some((t, reason, now));
                return;
            }
            ticket = Some(view);
        }
        if t.confirm()
            && !armed.is_some_and(|(a, at, original)| {
                a == t && original == ticket && now.saturating_duration_since(at) <= CONFIRM_TIME
            })
        {
            self.armed = Some((t, now, ticket));
            s.notice = None;
            return;
        }
        s.notice = None;
        let job = Job {
            tool: t,
            options: s.options,
            scene: s.scene,
            posted: now,
        };
        // Mark only records a location in memory and never moves the player.
        // Each explicit training edit/lock is a new checkpoint, even if
        // another cheat already made the session's first backup.
        if t == Mark
            || s.protected
                && (!t.edits_training() || cfg!(test) && link.root.as_os_str().is_empty())
        {
            s.pending = Some(job);
        } else {
            link.defer(&mut s, job);
        }
    }

    pub(crate) fn snapshot(&self) -> View {
        let now = Instant::now();
        let Some(link) = &self.link else {
            return View::default();
        };
        let s = link.lock();
        View {
            support: s.support,
            options: s.options,
            scene: s.scene,
            ready: s.ready(now),
            protected: s.protected,
            saving: s.saving.as_ref().map(|(job, _)| job.tool),
            confirming: self
                .armed
                .filter(|(t, at, ticket)| {
                    now.saturating_duration_since(*at) <= CONFIRM_TIME
                        && (!t.edits_training() || *ticket == s.scene.training)
                })
                .map(|(t, _, _)| t),
            busy: s.busy.or_else(|| s.pending.map(|j| j.tool)),
            notice: s
                .notice
                .filter(|(_, _, at)| now.saturating_duration_since(*at) <= NOTICE_TIME)
                .map(|(t, r, _)| (t, r)),
            applied: link.feed.applied.load(Ordering::Relaxed),
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    support: Support,
    options: Options,
    scene: Scene,
    ready: bool,
    protected: bool,
    saving: Option<Tool>,
    confirming: Option<Tool>,
    busy: Option<Tool>,
    notice: Option<(Tool, Reply)>,
    applied: u64,
}

impl View {
    #[cfg(test)]
    pub(super) fn backing_up(&self) -> bool {
        self.saving.is_some()
    }

    #[cfg(test)]
    pub(super) fn backed_up(&self) -> bool {
        self.protected
    }

    pub(crate) fn row(&self, t: Tool, edit: Option<usize>) -> (String, Tone, &'static str, Tone) {
        let idx = self.options.at(t);
        let mut value = self.options.value(t, edit.unwrap_or(idx));
        if t.training() {
            if let Some(view) = self.scene.training {
                if let Some(v) = view.value(t, self.options, edit.unwrap_or(idx)) {
                    value = v;
                }
            } else {
                value = "—".into();
            }
        }
        let mut tone = if t == TrainHold && self.scene.training.is_some() {
            Tone::Switch(self.scene.training.is_some_and(|v| v.locked))
        } else if t.toggle() {
            Tone::Switch(idx != 0)
        } else {
            Tone::Value
        };
        if edit.is_some() {
            tone = Tone::ValueEdit;
        } else if self.confirming == Some(t) {
            value = tr("Confirm again", "再次确认", "再次確認").into();
            tone = Tone::Fixed;
        } else if let Some((tool, reply)) = self.notice
            && tool == t
            && reply != Reply::Requested
        {
            value = reply.text().into();
            tone = if reply.ok() { Tone::Now } else { Tone::Fixed };
        } else if t == Mark && self.scene.marked & (1 << self.options.at(Slot)) != 0 {
            value = tr("Overwrite", "更新记录", "更新記錄").into();
        } else if t == Group || !t.selection() && !t.toggle() && !t.action() && idx != 0 {
            tone = Tone::Now;
        }
        let (badge, badge_tone) = if matches!(t, Group | TrainingPage) {
            (tr("Browse", "切换", "切換"), Tone::BadgeNow)
        } else if t == Reset || t == AimReset {
            (tr("Reset", "本次", "本次"), Tone::BadgeFixed)
        } else if !self.support.has(t) || t == AimPreset && !self.support.has(Strength) {
            (tr("Unavailable", "不可用", "不可用"), Tone::BadgeFixed)
        } else if self.saving == Some(t) {
            (tr("Backing up", "备份中", "備份中"), Tone::BadgeLater)
        } else if self.busy == Some(t) {
            (tr("Working", "执行中", "執行中"), Tone::BadgeLater)
        } else if t.training() && self.scene.training_fault {
            (tr("Check save", "检查备份", "檢查備份"), Tone::BadgeFixed)
        } else if t.training() && self.scene.training.is_none() {
            (tr("Waiting", "等待中", "等候中"), Tone::BadgeLater)
        } else if self.scene.training.is_some_and(|v| v.special(t)) {
            (tr("Kept", "保留", "保留"), Tone::BadgeFixed)
        } else if t == TrainUndo && self.scene.training.is_some_and(|v| !v.undo) {
            (tr("Empty", "无记录", "無記錄"), Tone::BadgeFixed)
        } else if t == TrainApply
            && ![TrainPower, TrainCardio, TrainFocus]
                .iter()
                .any(|&k| self.options.on(k))
        {
            (tr("Pick first", "先选择", "先選擇"), Tone::BadgeFixed)
        } else if matches!(t, TrainMax | TrainCapacity)
            && self
                .scene
                .training
                .is_some_and(|v| v.no_op(t, self.options) == Some(Reply::Unchanged))
        {
            (tr("At max", "已满", "已滿"), Tone::BadgeNow)
        } else if t == TrainHold && self.scene.training.is_some_and(|v| v.locked) {
            (tr("Disable", "可解除", "可解除"), Tone::BadgeNow)
        } else if t.selection() && !t.aim() {
            (tr("Select", "选择", "選擇"), Tone::BadgeNow)
        } else if !self.ready {
            (tr("Waiting", "等待中", "等待中"), Tone::BadgeFixed)
        } else if t.for_car() && !self.scene.car.valid() {
            (tr("In vehicle", "上车后", "上車後"), Tone::BadgeLater)
        } else if t == Night && self.scene.night_busy {
            (tr("Filter busy", "滤镜占用", "濾鏡占用"), Tone::BadgeLater)
        } else if t == Return && self.scene.marked & (1 << self.options.at(Slot)) == 0
            || t == Undo && !self.scene.undo
        {
            (tr("Empty", "未记录", "未記錄"), Tone::BadgeFixed)
        } else if t.confirm() {
            (tr("Confirm", "需确认", "需確認"), Tone::BadgeLater)
        } else if t.action() {
            (tr("Once", "单次", "單次"), Tone::BadgeNow)
        } else {
            (tr("Live", "即时", "即時"), Tone::BadgeNow)
        };
        (value, tone, badge, badge_tone)
    }

    pub(crate) fn status(&self, t: Tool) -> (String, Tone) {
        if let Some(tool) = self.saving {
            let msg = tr(
                "Backing up before applying",
                "正在备份存档，完成后生效",
                "正在備份存檔，完成後生效",
            );
            return (format!("{msg}  /  {}", tool.label()), Tone::Later);
        }
        if let Some(tool) = self.busy {
            let wait = tr("Waiting for game", "等待游戏执行", "等待遊戲執行");
            return (format!("{wait}  /  {}", tool.label()), Tone::Later);
        }
        if !self.ready {
            let note = match self.scene.mode {
                Mode::Waiting => tr(
                    "Waiting for story SDK",
                    "正在等待故事模式组件",
                    "正在等候故事模式元件",
                ),
                Mode::Unavailable => tr(
                    "Story SDK unavailable. Check play.log",
                    "故事模式组件不可用，请检查 play.log",
                    "故事模式元件無法使用，請檢查 play.log",
                ),
                Mode::OfflineOnly => tr(
                    "Offline story mode only",
                    "仅限离线故事模式",
                    "僅限離線故事模式",
                ),
                _ => tr(
                    "Waiting for active gameplay",
                    "请进入游戏，退出暂停菜单后再试",
                    "請進入遊戲，離開暫停選單後再試",
                ),
            };
            return (note.into(), Tone::Fixed);
        }
        let training_page =
            t.training() || t == Group && self.options.at(Group) == super::catalog::TRAINING_TAB;
        if !self.support.has(t)
            || t == AimPreset && !self.support.has(Strength)
            || training_page && !self.support.has(TrainMax)
        {
            return (
                tr(
                    "Feature unavailable in this session",
                    "本次运行不支持此项",
                    "本次執行不支援此項",
                )
                .into(),
                Tone::Fixed,
            );
        }
        if training_page && self.scene.training_fault {
            return (Reply::CheckBackup.text().into(), Tone::Fixed);
        }
        if self.confirming == Some(t) {
            if t == ClearFilter {
                return (
                    tr(
                        "Confirm in 3s · also clears the current scene filter",
                        "3 秒内再次确认 · 也会清除当前剧情滤镜",
                        "3 秒內再次確認 · 也會清除目前劇情濾鏡",
                    )
                    .into(),
                    Tone::Fixed,
                );
            }
            if t.training()
                && let Some(view) = self.scene.training
            {
                let label = tr(
                    "Confirm in 3s · save affected",
                    "3 秒内再次确认 · 影响存档",
                    "3 秒內再次確認 · 影響存檔",
                );
                return (
                    format!("{label}  /  {}", view.preview(t, self.options)),
                    Tone::Fixed,
                );
            }
            let item = if t == Give {
                self.options.weapon().0
            } else {
                "$250,000"
            };
            let msg = tr(
                "Confirm within 3s · affects current save",
                "3 秒内再次确认 · 影响当前存档",
                "3 秒內再次確認 · 影響目前存檔",
            );
            return (format!("{msg}  /  {item}"), Tone::Fixed);
        }
        if let Some((tool, r)) = self.notice
            && tool == t
        {
            return (
                format!("{}  /  {}", tool.label(), r.text()),
                if r.ok() { Tone::Now } else { Tone::Fixed },
            );
        }
        if training_page {
            return match self.scene.training {
                Some(v) => (v.summary(), Tone::Now),
                None if self.scene.discovery.is_some() => {
                    let label = tr("Reading training data", "读取训练数据", "讀取訓練資料");
                    (
                        format!("{label}  {}%", self.scene.discovery.unwrap_or(0)),
                        Tone::Later,
                    )
                }
                None => (
                    tr(
                        "Waiting for current lead · stay in free play",
                        "等待主角训练数据，请留在可操作场景",
                        "等候主角訓練資料，請留在可操作場景",
                    )
                    .into(),
                    Tone::Later,
                ),
            };
        }
        let profile = if self.protected {
            tr("Save backed up", "当前存档 · 已备份", "目前存檔 · 已備份")
        } else {
            tr(
                "Backup on first use",
                "首次启用前自动备份",
                "首次啟用前自動備份",
            )
        };
        let info = if t.aim() || t == AimReset {
            let count = tr("Assisted frames", "本次修正帧数", "本次修正影格");
            format!(
                "{}  /  {count} {}",
                self.options.value(Strength, self.options.at(Strength)),
                self.applied
            )
        } else if t == Cash
            && let Some(n) = self.scene.wallet
        {
            format!("{}  $ {n}", tr("Wallet", "钱包", "錢包"))
        } else if matches!(t, WeaponGroup | Weapon | Give) {
            self.options.weapon().0.to_owned()
        } else if matches!(t, ModelGroup | Model | Spawn) {
            self.options.model().0.to_owned()
        } else {
            let enabled = tr("active", "项开启", "項開啟");
            let stars = tr("Wanted", "通缉", "通緝");
            format!(
                "{} {enabled}  /  HP {}  /  {stars} {}  /  {:02}:{:02}",
                self.options.active() + usize::from(self.scene.training.is_some_and(|v| v.locked)),
                self.scene.health,
                self.scene.stars,
                self.scene.hour,
                self.scene.minute
            )
        };
        (format!("{profile}  /  {info}"), Tone::Now)
    }
}
