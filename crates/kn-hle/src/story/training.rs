//! Offline single-player training. The phone record is authoritative, not
//! the HUD charge or the secondary CurrentLevel stat. See training/NOTICE.txt.
mod apply;
mod roster;
#[cfg(test)]
mod tests;

use super::bridge::{Job, Reply};
use super::catalog::{Options, Tool, Tool::*, tr};
use super::native::{Calls, Entity, Game};
pub(super) use roster::Region;
use std::time::{Duration, Instant};

#[used]
static NOTICE: &str = include_str!("training/NOTICE.txt");

const TOP: u8 = 4;
const SKILLS: [Tool; 3] = [TrainPower, TrainCardio, TrainFocus];
const RANK: [i32; 4] = [30, 31, 33, 29]; // health, stamina, focus capacity, muscle
const LEVEL_ITEM: [u32; 3] = [0xba36_579a, 0x151f_a137, 0xe391_e9e5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Lead {
    Jason,
    Lucia,
}

impl Lead {
    fn key(self) -> u32 {
        match self {
            Self::Jason => 0x072b_3ff4,
            Self::Lucia => 0xd058_819f,
        }
    }

    fn scope(self) -> u32 {
        match self {
            Self::Jason => 0x2535_0e5c,
            Self::Lucia => 0xb363_4b85,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Jason => tr("Jason", "杰森", "傑森"),
            Self::Lucia => tr("Lucia", "露西亚", "露西亞"),
        }
    }

    fn stat(self, skill: usize) -> [u32; 4] {
        [0x29bf_0dee, LEVEL_ITEM[skill], self.scope(), u32::MAX]
    }
}

pub(super) fn known_stat(key: [u32; 4]) -> bool {
    [Lead::Jason, Lead::Lucia]
        .into_iter()
        .any(|lead| (0..3).any(|i| lead.stat(i) == key))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Actor {
    player: Entity,
    lead: Lead,
    id: i32,
}

impl Actor {
    fn current(g: &impl Game, player: Entity) -> Option<Self> {
        let index = g.get_player_index();
        if !(0..32).contains(&index) {
            return None;
        }
        let key = g.vi_player_character(index);
        let lead = [Lead::Jason, Lead::Lucia].into_iter().find(|l| l.key() == key)?;
        let id = g.character_id(key);
        (id >= 0).then_some(Self { player, lead, id })
    }

    fn still_current(self, g: &impl Game) -> bool {
        !g.is_player_online()
            && !g.is_player_switch_in_progress()
            && g.is_screen_faded_in()
            && g.player_ped_id() == self.player
            && g.does_entity_exist(self.player)
            && !g.is_entity_dead(self.player)
            && Self::current(g, self.player) == Some(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Progress {
    level: [u8; 3], // phone levels, one-based throughout except at the guest boundary
    points: [i32; 3],
    sessions: [i32; 2],
    body: i32,
    weight: i32,
}

impl Progress {
    fn valid(self, lead: Lead) -> bool {
        let ceiling = if lead == Lead::Lucia { 5 } else { 4 };
        (1..=ceiling).contains(&self.level[0])
            && (1..=TOP).contains(&self.level[1])
            && (1..=TOP).contains(&self.level[2])
            && self.points.iter().all(|&v| v >= 0)
            && self.sessions.iter().all(|v| (0..=3).contains(v))
            && (0..4).contains(&self.weight)
            && (0..=if lead == Lead::Lucia { 16 } else { 15 }).contains(&self.body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    actor: Actor,
    serial: u64,
    data: Progress,
    rank: [i32; 4],
}

impl Snapshot {
    fn valid(self) -> bool {
        self.data.valid(self.actor.lead)
            && self.rank[..2].iter().all(|n| (1..=1000).contains(n))
            && (0..=1000).contains(&self.rank[2])
            && (0..=100).contains(&self.rank[3])
    }

    fn same_lead(self, other: Self) -> bool {
        self.actor == other.actor && self.serial == other.serial
    }

    fn set_strength_shape(&mut self, level: u8) {
        self.data.body = 4 * i32::from(level - 1) + self.data.weight;
        self.rank[3] = match self.actor.lead {
            Lead::Jason => [40, 60, 80, 100],
            Lead::Lucia => [40, 60, 80, 90],
        }[usize::from(level - 1)];
    }

    fn plan(self, target: [u8; 3]) -> Option<Self> {
        if !self.valid() || target.iter().any(|&l| l > TOP) {
            return None;
        }
        let mut next = self;
        for (i, &level) in target.iter().enumerate() {
            let old = self.data.level[i];
            if level == 0 || level == old || old > TOP {
                continue;
            }
            next.data.level[i] = level;
            next.data.points[i] = 0;
            if i < 2 {
                next.data.sessions[i] = 0;
                next.rank[i] += 10 * (i32::from(level) - i32::from(old));
            }
            if i == 0 {
                next.set_strength_shape(level);
            }
        }
        next.valid().then_some(next)
    }

    // Don't charge a lost level twice if the game already adjusted its
    // reward, or if the reward has not been removed yet.
    fn restore_floor(self, floor: Self) -> Option<Self> {
        if !self.same_lead(floor) {
            return None;
        }
        let mut desired = [0; 3];
        for (i, v) in desired.iter_mut().enumerate() {
            if self.data.level[i] < floor.data.level[i].min(TOP) {
                *v = floor.data.level[i].min(TOP);
            }
        }
        let mut next = self;
        for (i, &level) in desired.iter().enumerate() {
            if level == 0 {
                continue;
            }
            next.data.level[i] = level;
            next.data.points[i] = 0;
            if i < 2 {
                next.data.sessions[i] = 0;
                next.rank[i] = self.rank[i].max(floor.rank[i]);
            }
            if i == 0 {
                next.set_strength_shape(level);
            }
        }
        next.valid().then_some(next)
    }
}

fn selected(o: Options) -> [u8; 3] {
    SKILLS.map(|t| o.at(t) as u8)
}

// Copied to the UI: no guest pointer, no script APIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Readout {
    snap: Snapshot,
    pub locked: bool,
    pub undo: bool,
}
impl Readout {
    pub fn actor(self) -> &'static str {
        self.snap.actor.lead.name()
    }
    pub fn same_actor(self, other: Self) -> bool {
        self.snap.same_lead(other.snap)
    }
    pub fn summary(self) -> String {
        let [hp, stamina, focus, _] = self.snap.rank;
        let label = tr("Max ranks", "上限属性", "上限屬性");
        let sta = tr("STA", "体力", "體力");
        let foc = tr("FOC", "专注", "專注");
        let hp_label = tr("HP", "生命", "生命");
        format!(
            "{}  /  {label}  {hp_label} {hp}   {sta} {stamina}   {foc} {focus}",
            self.actor()
        )
    }
    pub fn preview(self, t: Tool, o: Options) -> String {
        let from = self.snap.data.level;
        let to = match t {
            TrainCapacity => return format!("{}   {} → 100", self.actor(), self.snap.rank[2]),
            TrainUndo => return format!("{} · {}", self.actor(), tr("Undo", "撤销", "復原")),
            TrainHold => return format!("{} · {}", self.actor(), tr("Lock levels", "防衰退", "防衰退")),
            TrainMax => [TOP; 3],
            _ => selected(o),
        };
        let [a, b, c] = from;
        let [x, y, z] = std::array::from_fn(|i| {
            if to[i] == 0 || from[i] > TOP {
                from[i]
            } else {
                to[i]
            }
        });
        format!("{}  {a}/{b}/{c} → {x}/{y}/{z}", self.actor())
    }
    pub fn special(self, t: Tool) -> bool {
        t == TrainPower && self.snap.data.level[0] > TOP
    }
    pub fn value(self, t: Tool, o: Options, index: usize) -> Option<String> {
        if let Some(i) = SKILLS.iter().position(|&s| t == s) {
            let was = self.snap.data.level[i];
            return Some(if was > TOP {
                format!("Lv. {was} · {}", tr("Special", "特殊", "特殊"))
            } else if index == 0 {
                format!("Lv. {was} · {}", tr("Keep", "不改", "不改"))
            } else {
                format!("Lv. {was} → {index}")
            });
        }
        let [a, b, c] = self.snap.data.level;
        Some(match t {
            TrainMax => format!("{} · {a}/{b}/{c}", self.actor()),
            TrainHold => if self.locked {
                tr("On", "开启", "開啟")
            } else {
                tr("Off", "关闭", "關閉")
            }
            .into(),
            TrainCapacity => {
                if self.snap.rank[2] >= 100 {
                    format!("{} · {}", self.snap.rank[2], tr("Max", "已满", "已滿"))
                } else {
                    format!("{} → 100", self.snap.rank[2])
                }
            }
            TrainUndo if !self.undo => tr("No edit", "无可撤销项", "無可復原項").into(),
            TrainApply => format!("{} / 3", selected(o).iter().filter(|&&v| v != 0).count()),
            _ => return None,
        })
    }
    pub fn no_op(self, t: Tool, o: Options) -> Option<Reply> {
        match t {
            TrainApply if selected(o) == [0; 3] => Some(Reply::PickLevels),
            TrainMax | TrainApply => {
                let target = if t == TrainMax { [TOP; 3] } else { selected(o) };
                match self.snap.plan(target) {
                    None => Some(Reply::Refused),
                    Some(v) if v == self.snap => Some(Reply::Unchanged),
                    _ => None,
                }
            }
            TrainCapacity if self.snap.rank[2] >= 100 => Some(Reply::Unchanged),
            TrainUndo if !self.undo => Some(Reply::Stale),
            _ => None,
        }
    }
    #[cfg(test)]
    pub fn sample(player: Entity) -> Self {
        Self {
            snap: Snapshot {
                actor: Actor {
                    player,
                    lead: Lead::Jason,
                    id: 1,
                },
                serial: 1,
                data: Progress {
                    level: [2, 3, 1],
                    points: [45, 7, 12],
                    sessions: [2, 0],
                    body: 5,
                    weight: 1,
                },
                rank: [80, 90, 60, 60],
            },
            locked: false,
            undo: false,
        }
    }
}

#[derive(Clone, Copy)]
struct LastEdit {
    before: Snapshot,
    after: Snapshot,
    stats: apply::Stats,
}

#[derive(Default)]
pub(super) struct Desk {
    roster: roster::Roster,
    actor: Option<Actor>,
    floor: Option<Snapshot>,
    undo: Option<LastEdit>,
    current: Option<Snapshot>,
    // No per-frame work when the page and the floor are both off.
    next: Option<Instant>,
    epoch: u64,
    fault: bool,
}

impl Desk {
    pub fn clear(&mut self) {
        self.roster.forget();
        self.floor = None;
        self.current = None;
        self.undo = None;
        self.actor = None;
        self.next = None;
    }

    pub fn suspend(&mut self) {
        self.next = None;
    }
    pub fn check_player(&mut self, player: Entity) {
        if self.actor.is_some_and(|a| a.player != player) {
            self.clear();
        }
    }
    pub fn locked(&self) -> bool {
        self.floor.is_some()
    }

    fn view(&self) -> Option<Readout> {
        let snap = self.current?;
        Some(Readout {
            snap,
            locked: self.locked(),
            undo: self.undo.is_some_and(|edit| edit.after == snap),
        })
    }

    fn invalidate(&mut self, error: Reply) {
        self.clear();
        self.fault |= error == Reply::CheckBackup;
    }

    fn refresh(&mut self, g: &impl Game, player: Entity, now: Instant, discover: bool) -> Option<Region> {
        let actor = Actor::current(g, player)?;
        let region = g.fitness_region()?;
        if self.actor != Some(actor) {
            self.clear();
            self.actor = Some(actor);
        }
        let token = self.roster.serial;
        let prior = self.current;
        let record = self.roster.read(region, actor.lead, now, discover);
        if token != self.roster.serial {
            self.undo = None;
            self.floor = None;
        }
        self.current = record.and_then(|data| apply::snapshot(g, actor, self.roster.serial, data));
        if let Some(v) = self.current
            && (prior.is_none() || prior.is_some_and(|p| p.data.level != v.data.level))
        {
            tracing::info!(lead=?actor.lead,levels=?v.data.level, ranks=?v.rank, "training: current levels ready");
        }
        if self.current.is_none() {
            self.floor = None;
            self.undo = None;
        }
        if self.undo.is_some_and(|edit| Some(edit.after) != self.current) {
            self.undo = None;
        }
        Some(region)
    }

    fn lock_step(&mut self, g: &impl Game, region: Region, now: Instant) {
        let (Some(old), Some(floor)) = (self.current, self.floor) else {
            return;
        };
        let Some(next) = old.restore_floor(floor) else {
            self.floor = None;
            return;
        };
        if old != next {
            // A failed write always disables the lock. Never spin on a
            // refusing game, repeat a reward, or restore stale progress.
            if let Err(err) = apply::change(g, &mut self.roster, region, now, old, next, None) {
                tracing::warn!(?err, "training: level floor released");
                self.invalidate(err);
                return;
            }
            self.current = Some(next);
            self.undo = None;
        }
        let mut raised = floor;
        for i in 0..3 {
            if next.data.level[i] > floor.data.level[i] {
                raised.data.level[i] = next.data.level[i];
                if i < 2 {
                    raised.rank[i] = next.rank[i];
                }
            }
        }
        self.floor = Some(raised);
    }

    fn execute(&mut self, g: &impl Game, region: Region, now: Instant, request: Job) -> Reply {
        let Some(view) = self.view() else {
            return Reply::NoTraining;
        };
        if request.training() != Some(view) {
            return Reply::Stale;
        }
        let old = view.snap;
        let tool = request.tool;
        if let Some(reply) = view.no_op(tool, request.options) {
            return reply;
        }
        let undo = self.undo.filter(|edit| tool == TrainUndo && edit.after == old);
        let target = match tool {
            TrainHold => {
                self.floor = if self.locked() { None } else { Some(old) };
                tracing::info!(lead=?old.actor.lead,locked=self.locked(),levels=?old.data.level,"training: level floor");
                return if self.locked() {
                    Reply::Locked
                } else {
                    Reply::Unlocked
                };
            }
            TrainMax => old.plan([TOP; 3]),
            TrainApply => old.plan(selected(request.options)),
            TrainCapacity => {
                let mut changed = old;
                changed.rank[2] = changed.rank[2].max(100);
                Some(changed)
            }
            TrainUndo => undo.map(|edit| edit.before),
            _ => None,
        };
        let Some(next) = target else {
            return Reply::Refused;
        };
        match apply::change(
            g,
            &mut self.roster,
            region,
            now,
            old,
            next,
            undo.map(|edit| edit.stats),
        ) {
            Ok((reply, stats)) => {
                self.current = Some(next);
                if tool == TrainUndo {
                    self.floor = None;
                    self.undo = None;
                } else {
                    self.undo = Some(LastEdit {
                        before: old,
                        after: next,
                        stats,
                    });
                    if self.locked() {
                        self.floor = Some(next);
                    }
                }
                reply
            }
            Err(err) => {
                tracing::warn!(?tool, ?err, "training: request rejected");
                self.invalidate(err);
                err
            }
        }
    }

    pub fn tick(
        &mut self,
        g: &impl Game,
        player: Entity,
        page: bool,
        job: Option<Job>,
        epoch: u64,
        now: Instant,
    ) -> (Option<Readout>, Option<Reply>) {
        if self.epoch != epoch {
            self.floor = None;
            self.epoch = epoch;
        }
        if self.fault {
            return (None, job.map(|_| Reply::CheckBackup));
        }
        if !page && !self.locked() && job.is_none() {
            if self.actor.is_some() && self.current.is_none() {
                // A partial discovery never spans a close/reopen or load.
                self.clear();
            }
            self.next = None;
            return (None, None);
        }
        self.check_player(player);
        if job.is_none() && self.next.is_some_and(|next| now < next) {
            return (self.view(), None);
        }
        let Some(region) = self.refresh(g, player, now, page) else {
            self.clear();
            self.next = Some(now + Duration::from_millis(500));
            return (None, job.map(|_| Reply::Stale));
        };
        self.next = self
            .current
            .map(|_| now + Duration::from_millis(if page { 200 } else { 750 }));
        let answer = if let Some(request) = job {
            Some(if page && request.epoch() == epoch {
                self.execute(g, region, now, request)
            } else {
                Reply::Stale
            })
        } else {
            self.lock_step(g, region, now);
            None
        };
        (self.view(), answer)
    }
    pub fn discovery(&self) -> Option<u8> {
        self.roster.discovery()
    }

    pub fn faulted(&self) -> bool {
        self.fault
    }
}
