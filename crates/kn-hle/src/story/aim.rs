//! Small, additive camera corrections for single-player aim. Only the SDK
//! script computes a target; the input path receives angles, never entities.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::catalog::{ANGLES, GAIN, HEIGHT_CM, Options, RANGES, TURN_DPS, Tool::*};
use super::native::{Calls, Entity, Game, Point};

const MAX_PEDS: usize = 384;
const BUDGET: usize = 24;
const SCAN_PERIOD: Duration = Duration::from_millis(120);
const INPUT_TIMEOUT: Duration = Duration::from_millis(90);
const FRAME_TIMEOUT: Duration = Duration::from_millis(45);
const BLEND: Duration = Duration::from_micros(1500);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Delta {
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy)]
struct View {
    eye: Point,
    rotation: Point,
    radius: f32,
    range: f32,
    height: f32,
}

impl View {
    fn new(g: &impl Game, o: Options) -> Option<Self> {
        let eye = g.get_gameplay_cam_coord();
        let rotation = g.get_gameplay_cam_rot(2);
        let fov = g.get_gameplay_cam_fov();
        if !eye.sane()
            || !rotation.sane()
            || rotation.x.abs() > 88.0
            || !fov.is_finite()
            || !(0.1..=179.0).contains(&fov)
        {
            return None;
        }
        Some(Self {
            eye,
            rotation,
            radius: (ANGLES[o.at(Cone)] as f32).min(fov * 0.16),
            range: RANGES[o.at(Distance)] as f32,
            height: HEIGHT_CM[o.at(Height)] as f32 * 0.01,
        })
    }

    // The title uses +Y forward, +Z up, and clockwise negative heading.
    fn error(self, pos: Point) -> Option<Delta> {
        if !pos.sane() {
            return None;
        }
        let x = pos.x - self.eye.x;
        let y = pos.y - self.eye.y;
        let z = pos.z - self.eye.z + self.height;
        let flat = x.hypot(y);
        let distance = flat.hypot(z);
        if flat < 0.25 || distance < 1.25 || distance > self.range {
            return None;
        }
        let yaw = ((-x).atan2(y).to_degrees() - self.rotation.z + 180.0).rem_euclid(360.0) - 180.0;
        let pitch = z.atan2(flat).to_degrees() - self.rotation.x;
        let error = Delta { yaw, pitch };
        (error.len() < self.radius).then_some(error)
    }

    fn candidate(
        self,
        g: &impl Game,
        player: Entity,
        ped: Entity,
        stats: &mut Checks,
    ) -> Option<Delta> {
        if !ped.valid() || ped == player || !g.does_entity_exist(ped) || !g.is_entity_on_screen(ped)
        {
            return None;
        }
        stats.on_screen += 1;
        // Most of the population is outside the cone. Do the more expensive
        // combat and visibility queries only on candidates inside it.
        let error = self.error(g.get_entity_coords(ped, false))?;
        stats.in_cone += 1;
        if g.is_ped_a_player(ped)
            || g.is_entity_dead(ped)
            || !g.is_ped_human(ped)
            || !g.is_entity_visible(ped)
        {
            return None;
        }
        stats.visible_npc += 1;
        if !g.is_ped_in_combat(ped, player) {
            return None;
        }
        stats.in_combat += 1;
        if !g.has_entity_clear_los_to_entity(player, ped, true, false) {
            return None;
        }
        stats.clear_los += 1;
        Some(error)
    }
}

impl Delta {
    fn len(self) -> f32 {
        self.yaw.hypot(self.pitch)
    }

    // Error in degrees, output in radians. Integrate a first-order response
    // over actual elapsed time; never integrate through a loading hitch.
    fn steer(self, radius: f32, o: Options, elapsed: Duration) -> Option<Self> {
        let length = self.len();
        let gain = f32::from(GAIN[o.at(Strength)]) / 100.0;
        if gain == 0.0 || !length.is_finite() || length <= 0.025 || length >= radius {
            return None;
        }
        let dt = elapsed.as_secs_f32().min(1.0 / 30.0);
        let edge = ((radius - length) / (radius * 0.3)).clamp(0.0, 1.0);
        let response = 1.0 - (-7.0 * gain * dt * edge).exp();
        let max = f32::from(TURN_DPS[o.at(Response)]) * dt;
        let scale = response.min(max / length).to_radians();
        let angle = Self {
            yaw: self.yaw * scale,
            pitch: self.pitch * scale,
        };
        (scale > 0.0).then_some(angle)
    }
}

// Cumulative checks, not unique entities. No identifiers or coordinates.
#[derive(Default)]
pub(super) struct Checks {
    pub on_screen: u64,
    pub in_cone: u64,
    pub visible_npc: u64,
    pub in_combat: u64,
    pub clear_los: u64,
}

#[derive(Default)]
pub(super) struct Tracker {
    pool: Vec<Entity>,
    cursor: usize,
    // Only a numeric offset survives a release, never a handle or a turn.
    next_start: usize,
    pub checks: Checks,
    scan: Option<Instant>,
    previous: Option<Instant>,
    epoch: Option<u64>,
    target: Entity,
    pub acquired: u64,
    pub scans: u64,
    pub frames: u64,
}

impl Tracker {
    pub fn clear(&mut self) {
        self.target = Entity::default();
        self.pool.clear();
        self.cursor = 0;
        self.scan = None;
        self.previous = None;
        self.epoch = None;
    }

    pub fn track(
        &mut self,
        g: &impl Game,
        player: Entity,
        o: Options,
        epoch: u64,
        now: Instant,
    ) -> Option<Delta> {
        if !o.on(Strength)
            || !g.is_ped_on_foot(player)
            || !g.is_aim_cam_active()
            || !g.is_gameplay_cam_rendering()
            || g.is_cinematic_cam_rendering()
        {
            self.clear();
            return None;
        }
        let Some(view) = View::new(g, o) else {
            self.clear();
            return None;
        };
        if self.epoch != Some(epoch)
            || self
                .previous
                .is_some_and(|at| now.saturating_duration_since(at) > INPUT_TIMEOUT)
        {
            self.clear();
            self.epoch = Some(epoch);
        }
        self.frames += 1;
        let dt = self
            .previous
            .replace(now)
            .map_or(Duration::from_secs_f32(1.0 / 60.0), |at| {
                now.saturating_duration_since(at)
            });

        // Even a held target must pass all filters again every frame.
        let mut best = view
            .candidate(g, player, self.target, &mut self.checks)
            .map(|error| (self.target, error));
        if best.is_none() || o.on(Lock) {
            if self.cursor >= self.pool.len() && self.scan.is_none_or(|at| now >= at) {
                self.pool.resize(MAX_PEDS, Entity::default());
                let n = g.peds(&mut self.pool);
                let count = n.min(MAX_PEDS);
                self.pool.truncate(count);
                // Short holds used to inspect only the first 24 handles.
                // Resume in a fresh list; the list can shrink or be empty.
                if count > 0 {
                    self.pool.rotate_left(self.next_start % count);
                }
                self.cursor = 0;
                self.scan = Some(now + SCAN_PERIOD);
                self.scans += 1;
            }
            let end = (self.cursor + BUDGET).min(self.pool.len());
            for &ped in &self.pool[self.cursor..end] {
                if ped == self.target {
                    continue;
                }
                if let Some(error) = view.candidate(g, player, ped, &mut self.checks)
                    && best.is_none_or(|(_, current)| error.len() + 0.05 < current.len())
                {
                    best = Some((ped, error));
                }
            }
            if !self.pool.is_empty() {
                self.next_start = (self.next_start + end - self.cursor) % self.pool.len();
            }
            self.cursor = end;
        }
        let Some((ped, error)) = best else {
            self.target = Entity::default();
            return None;
        };
        if ped != self.target {
            self.acquired += 1;
            self.target = ped;
        }
        error.steer(view.radius, o, dt)
    }
}

// A camera pull may happen more than once for the same rendered frame.
// A correction belongs to one physical hold and can be consumed once, plus
// one copy for a second camera in a short blend. Never accumulate a backlog.
#[derive(Default)]
struct Mailbox {
    epoch: u64,
    sources: u8,
    allowed: u8,
    polled: Option<Instant>,
    pending: Option<(Instant, Delta)>,
    blend: Option<(Instant, usize, Delta)>,
}

impl Mailbox {
    fn cancel(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.sources = 0;
        self.polled = None;
        self.pending = None;
        self.blend = None;
    }

    fn held(&self, now: Instant) -> bool {
        self.sources != 0
            && self
                .polled
                .is_some_and(|t| now.saturating_duration_since(t) <= INPUT_TIMEOUT)
    }
}

#[derive(Default)]
pub(super) struct Feed {
    active: AtomicBool,
    state: Mutex<Mailbox>,
    pub applied: AtomicU64,
}

impl Feed {
    fn lock(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn configure(&self, o: Options) {
        let mut m = self.lock();
        m.cancel();
        m.allowed = [3, 1, 2][o.at(Input)];
        self.active.store(o.on(Strength), Ordering::Release);
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn poll(&self, now: Instant, mouse: bool, pad: bool) {
        let mut m = self.lock();
        let sources = (u8::from(mouse) | (u8::from(pad) << 1)) & m.allowed;
        if sources != m.sources || !m.held(now) && m.sources != 0 {
            m.cancel();
            m.sources = sources;
        }
        m.polled = Some(now);
    }

    pub fn epoch(&self, now: Instant) -> Option<u64> {
        let m = self.lock();
        m.held(now).then_some(m.epoch)
    }

    pub fn send(&self, now: Instant, epoch: u64, delta: Option<Delta>) {
        let mut m = self.lock();
        if m.epoch == epoch && m.held(now) {
            m.pending = delta.map(|v| (now, v));
            m.blend = None;
        }
    }

    pub fn cancel(&self) {
        if self.active() {
            self.lock().cancel();
        }
    }

    pub fn take(
        &self,
        now: Instant,
        camera: usize,
        rmb: bool,
        override_look: bool,
    ) -> Option<Delta> {
        let mut m = self.lock();
        if !m.held(now) || m.sources == 1 && !rmb || override_look {
            m.cancel();
            return None;
        }
        if let Some((at, delta)) = m.pending.take() {
            if now.saturating_duration_since(at) > FRAME_TIMEOUT {
                return None;
            }
            self.applied.fetch_add(1, Ordering::Relaxed);
            m.blend = Some((now, camera, delta));
            return Some(delta);
        }
        let (at, first, delta) = m.blend.take()?;
        (camera != first && camera != 0 && first != 0 && now.saturating_duration_since(at) < BLEND)
            .then_some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_is_frame_rate_independent_and_never_overshoots() {
        for level in [1, 4, 8, 12] {
            let mut o = Options::default();
            o.set(Strength, level);
            let mut remaining = Vec::new();
            for fps in [30, 60, 120, 240] {
                let mut error = Delta {
                    yaw: -2.0,
                    pitch: 1.0,
                };
                let dt = Duration::from_secs_f32(1.0 / fps as f32);
                for _ in 0..fps / 10 {
                    let step = error.steer(6.0, o, dt).unwrap();
                    assert!(step.yaw < 0.0 && step.pitch > 0.0);
                    assert!(step.len().to_degrees() < error.len());
                    error.yaw -= step.yaw.to_degrees();
                    error.pitch -= step.pitch.to_degrees();
                }
                remaining.push(error.len());
            }
            println!(
                "extra {}%: error after 100ms at 30/60/120/240 Hz = {remaining:.5?} deg",
                GAIN[level]
            );
            assert!(remaining.iter().all(|v| (*v - remaining[0]).abs() < 0.0001));
        }
    }

    #[test]
    fn turn_speed_cap_works_through_a_long_hitch() {
        let mut o = Options::default();
        o.set(Strength, 12);
        o.set(Response, 0);
        let d = Delta {
            yaw: -2.4,
            pitch: 2.0,
        };
        let step = d.steer(6.0, o, Duration::from_secs(1)).unwrap();
        assert!(step.len().to_degrees() <= 20.0 / 30.0 + 0.0001);
        assert_eq!(d.steer(3.0, o, Duration::from_millis(8)), None);
        assert_eq!(
            Delta::default().steer(6.0, o, Duration::from_millis(8)),
            None
        );
    }
}
