//! Kestrel-Next Native Lab / GPL-3.0-or-later.
//! Snapshot the backend's existing counters. No per-draw locks or GPU queries.
//! "calls" counts the renderer's direct/compute ExecuteCommandLists only.
//! It does not count copy DMA, present/FG or engine recording callbacks.
use super::{figures, hooks, slow};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

pub(super) const QUEUES: usize = super::submit::QUEUES;
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static GENERATED: AtomicU64 = AtomicU64::new(0);

pub(super) fn picture(generated: bool) {
    OUTPUT.fetch_add(1, Relaxed);
    if generated {
        GENERATED.fetch_add(1, Relaxed);
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Queued {
    pub calls: [u64; QUEUES],
    pub lists: [u64; QUEUES],
    pub elapsed_us: u64,
    pub signals: u64,
}

#[derive(Default, Clone, Copy)]
struct Snapshot {
    queued: Queued,
    draws: u64,
    missing: u64,
    output: u64,
    generated: u64,
    program_wait_ns: u64,
    fence_wait_ns: u64,
}
impl Snapshot {
    fn now() -> Self {
        let s = figures::counted();
        Self {
            queued: hooks::kn_queues(),
            draws: s.draws,
            missing: s.late,
            output: OUTPUT.load(Relaxed),
            generated: GENERATED.load(Relaxed),
            program_wait_ns: s.held[slow::On::Programs as usize],
            fence_wait_ns: s.held[slow::On::Card as usize],
        }
    }
    fn change(self, b: Self) -> Self {
        let delta = |v: u64, old: u64| v.saturating_sub(old);
        let (a, z) = (self.queued, b.queued);
        Self {
            queued: Queued {
                calls: std::array::from_fn(|i| delta(a.calls[i], z.calls[i])),
                lists: std::array::from_fn(|i| delta(a.lists[i], z.lists[i])),
                elapsed_us: delta(a.elapsed_us, z.elapsed_us),
                signals: delta(a.signals, z.signals),
            },
            draws: delta(self.draws, b.draws),
            missing: delta(self.missing, b.missing),
            output: delta(self.output, b.output),
            generated: delta(self.generated, b.generated),
            program_wait_ns: delta(self.program_wait_ns, b.program_wait_ns),
            fence_wait_ns: delta(self.fence_wait_ns, b.fence_wait_ns),
        }
    }
}

#[derive(Default)]
pub(super) struct Window {
    baseline: Option<Snapshot>,
    elapsed: Duration,
    samples: Vec<u32>,
}

fn percentile(sorted: &[u32], p: usize) -> u32 {
    let rank = (sorted.len() * p.clamp(1, 100)).div_ceil(100);
    sorted
        .get(rank.saturating_sub(1))
        .copied()
        .unwrap_or_default()
}

impl Window {
    // One call per *real* frame (screen::show); generated presents are counted
    // separately. The first frame has no preceding interval. The frame already
    // owns the rate lock; logging is performed after that lock is released.
    pub(super) fn push(&mut self, dt: Duration) -> Option<String> {
        self.feed(dt, Snapshot::now)
    }
    fn feed(&mut self, dt: Duration, snapshot: impl FnOnce() -> Snapshot) -> Option<String> {
        let Some(base) = self.baseline else {
            self.baseline = Some(snapshot());
            self.samples.reserve(512);
            return None;
        };
        self.samples
            .push(dt.as_micros().min(u32::MAX as u128) as u32);
        self.elapsed = self.elapsed.saturating_add(dt);
        if self.elapsed < Duration::from_secs(5) && self.samples.len() < 16384 {
            return None;
        }
        let now = snapshot();
        self.baseline = Some(now);
        let d = now.change(base);
        let seconds = std::mem::take(&mut self.elapsed).as_secs_f64();
        self.samples.sort_unstable();
        let q = d.queued;
        let n = self.samples.len();
        let each = |sum: u64| sum as f64 / n as f64;
        let per_second = |x: u64| x as f64 / seconds.max(0.000001);
        let ms = |p| f64::from(percentile(&self.samples, p)) / 1000.0;
        let sum = |counts: [u64; QUEUES]| counts.into_iter().sum::<u64>();
        let list = |a: [u64; QUEUES]| a.map(|v| v.to_string()).join(",");
        let line = format!(
            "KN_NATIVE_SAMPLE rev=1 frames={n} seconds={seconds:.6} fps={:.3} shown_fps={:.3} generated={} \
             median_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3} gt50={} draws={:.2} late={} \
             execute_calls={} command_lists={} calls_by_queue={} lists_by_queue={} signals={} submit_us_frame={:.2} pso_wait_us_frame={:.2} fence_wait_us_frame={:.2}",
            per_second(n as u64),
            per_second(d.output),
            d.generated,
            ms(50),
            ms(95),
            ms(99),
            ms(100),
            n - self.samples.partition_point(|&us| us <= 50_000),
            each(d.draws),
            d.missing,
            sum(q.calls),
            sum(q.lists),
            list(q.calls),
            list(q.lists),
            q.signals,
            each(q.elapsed_us),
            each(d.program_wait_ns) / 1000.0,
            each(d.fence_wait_ns) / 1000.0,
        );
        self.samples.clear();
        Some(line)
    }
}

#[cfg(test)]
mod kn_lab {
    use super::*;
    #[test]
    fn quantiles_are_nearest_rank_not_averages() {
        assert_eq!(percentile(&[], 99), 0);
        assert_eq!(percentile(&[7], 99), 7);
        let samples: Vec<u32> = (1..=100).collect();
        for p in [50, 95, 99, 100] {
            assert_eq!(percentile(&samples, p), p as u32);
        }
    }
    #[test]
    fn a_generated_frame_does_not_double_real_fps() {
        let mut w = Window::default();
        let sample = |n| Snapshot {
            queued: Queued {
                calls: [n * 3, n, n, 0, 0],
                lists: [n * 8, n * 2, n * 2, 0, 0],
                ..Default::default()
            },
            draws: 4500 * n,
            output: n * 2,
            generated: n,
            ..Default::default()
        };
        assert!(w.feed(Duration::ZERO, || sample(50)).is_none());
        for i in 1..=500 {
            let row = w.feed(Duration::from_millis(20), || sample(i + 50));
            if i % 250 == 0 {
                let row = row.unwrap();
                for expected in [
                    "frames=250 ",
                    "fps=50.000 shown_fps=100.000 generated=250 ",
                    "draws=4500.00 ",
                    "execute_calls=1250 command_lists=3000 ",
                    "p99_ms=20.000 ",
                ] {
                    assert!(row.contains(expected), "{row}");
                }
            } else {
                assert!(row.is_none());
            }
        }
    }
    #[test]
    fn short_and_long_windows_never_wrap() {
        let mut w = Window::default();
        let _ = w.feed(Duration::ZERO, || Snapshot {
            draws: 987,
            ..Default::default()
        });
        let r = w.feed(Duration::from_secs(6), Snapshot::default).unwrap();
        assert!(r.contains("frames=1 ") && r.contains("gt50=1 draws=0.00"));
        for _ in 1..16_384 {
            assert!(w.feed(Duration::ZERO, Snapshot::default).is_none());
        }
        assert!(w.feed(Duration::ZERO, Snapshot::default).is_some());
    }
}
