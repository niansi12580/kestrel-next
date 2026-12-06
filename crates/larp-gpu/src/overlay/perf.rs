//! The performance HUD, in the output's top left corner
//! ([`super::show_in_corner`]): native FPS, Frame Generation badge, frame time,
//! smooth frame-time sparkline, 1% and 0.1% lows, GPU busy / copy bandwidth,
//! RAM and VRAM (`used / budget`) with a stacked VRAM meter and up to the top
//! three named GPU memory pools (`>= 128 MiB`), and host pipeline counts.
//! Toggled with F9 (`larp_hle`'s gameinput), or shown from startup with
//! `LARP_PERF_OVERLAY=1`.
//!
//! Hidden, a present reads one atomic here. Shown, each of the title's
//! frames at the host's present notes its time ([`frame`]), and four times a
//! second the panel is made anew from counts kept elsewhere: atomics, the
//! frame line's per-second figures ([`second`]) and the system's memory
//! queries; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Toggles of the panel so far, odd while it shows; [`UNREAD`] until the
/// environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let on = std::env::var("LARP_PERF_OVERLAY").is_ok_and(|v| !matches!(v.trim(), "" | "0"));
    let _ = TOGGLES.compare_exchange(UNREAD, u32::from(on), Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// Shows the panel if it is hidden, hides it if it shows.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    if TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1) % 2 == 0 {
        super::hide_corner();
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent, and the megabytes of title
/// memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: f64, copied_mb: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::frame;

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, Ordering, PRESENTS, TOGGLES, toggles};

    /// The panel's width in characters, and the history length of the
    /// contiguous `2px`-column sparkline.
    const COLUMNS: u16 = 34;
    const GRAPH: usize = COLUMNS as usize * 6;
    /// Maximum display columns for a right-aligned hardware model name so it
    /// leaves comfortable breathing room next to `"CPU"` / `"GPU"` on the left.
    pub(super) const MAX_HW_COLS: usize = (COLUMNS - 6) as usize;
    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The lows have a figure from this many frames on.
    const LOWS_LEAST: usize = 100;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`TOGGLES`] it was started at: shown again, it starts anew.
        toggles: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        if toggles() % 2 == 0 {
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if t % 2 == 0 {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.toggles != t) {
            *held = Some(Sampler {
                toggles: t,
                last: now,
                times: VecDeque::with_capacity(GRAPH + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            if s.times.len() > GRAPH {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        super::super::show_in_corner(s.panel());
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(larp_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    fn rule() -> Row {
        Row { band: Band::Rule, spans: Vec::new() }
    }

    /// Formats a low-percentile frame time as `"<fps> FPS · <ms> ms"`.
    pub(super) fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:.0} FPS · {time} ms", 1000.0 / ms.max(0.001))
    }

    /// Formats an integer count with thousands separators (`51159` -> `"51,159"`).
    pub(super) fn fmt_count(n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// Vibrant modern palette for GPU memory pools on the dark slate card.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [56, 189, 248],
            Pool::Textures => [251, 146, 60],
            Pool::Copies => [74, 222, 128],
            Pool::FedHeap => [250, 204, 21],
            Pool::Geometry => [167, 139, 250],
            Pool::RayTracing => [244, 114, 182],
            Pool::Bind => [45, 212, 191],
            Pool::FrameGen => [232, 121, 249],
            Pool::Sharpen => [110, 231, 183],
            Pool::Upload => [163, 230, 53],
            Pool::ReadBack => [253, 186, 116],
            Pool::Diagnostics => [148, 163, 184],
            Pool::AliasPool => [129, 140, 248],
        }
    }

    /// Remaining VRAM outside named pools (driver, swap chain, DLSS, heap slack) in the stacked meter.
    const UNNAMED_METER: [u8; 3] = [64, 78, 104];

    /// Only real named pools at or above 128 MiB appear as text rows (at most top 3).
    const ROW_LEAST: u64 = 128 << 20;

    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let named = a.largest(Place::Card);
        let pools_sum: u64 = named.iter().map(|&(_, b)| b).sum();
        let other_used = used.saturating_sub(pools_sum);
        let scale = budget.max(used).max(pools_sum).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;

        let mut stacked: Vec<(u16, [u8; 3])> = named
            .iter()
            .map(|&(p, bytes)| (share(bytes), colour(p)))
            .collect();
        if other_used > 0 {
            stacked.push((share(other_used), UNNAMED_METER));
        }
        let mark = (used > budget && budget > 0).then(|| share(budget));
        rows.push(Row {
            band: Band::Meter { parts: stacked, mark, thick: 6 },
            spans: Vec::new(),
        });

        for (pool, bytes) in named.into_iter().filter(|&(_, b)| b >= ROW_LEAST).take(3) {
            rows.push(Row {
                band: Band::Plain,
                spans: vec![span(0, pool.name(), Tone::Rgb(colour(pool))), right(size(bytes), Tone::Text)],
            });
        }
    }

    impl Sampler {
        fn panel(&self) -> Panel {
            let each = crate::dlssfg::generated_each();
            let shown = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if each > 0 && t1 > t0 => {
                    Some((c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64())
                }
                _ => None,
            };
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let mut head = Vec::new();
            if n > 0 {
                let rate = format!("{:.0}", n as f32 * 1000.0 / sum);
                let mut after = rate.chars().count() as u16 * 2 + 1;
                head.push(span(0, rate, Tone::Heading));
                if let Some(shown) = shown {
                    let badge = format!("FG {shown:.0}");
                    let width = badge.chars().count() as u16;
                    head.push(span(after, badge, Tone::BadgeNow));
                    after += width + 2;
                }
                head.push(span(after, "FPS", Tone::Dim));
                head.push(right(format!("{:.1} ms", sum / n as f32), Tone::Value));
            } else {
                head.push(span(0, "—", Tone::Dim));
                head.push(span(3, "FPS", Tone::Dim));
            }
            let mut rows = vec![Row { band: Band::Head, spans: head }];

            // Frame-time sparkline: > 1.5x median highlighted in amber.
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let top = longest.max(1000.0 / 30.0);
            let bars = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row { band: Band::Bars(bars), spans: Vec::new() });

            // 1% and 0.1% lows over the last minute.
            let mut slowest: Vec<f32> = self.minute.iter().copied().collect();
            slowest.sort_by(|a, b| b.total_cmp(a));
            let low = |share: f32| {
                let k = ((slowest.len() as f32 * share).ceil() as usize).max(1);
                slowest[..k].iter().sum::<f32>() / k as f32
            };
            if slowest.len() >= LOWS_LEAST {
                rows.push(line(larp_core::i18n::text("perf.1pct_low"), rate_and_time(low(0.01)), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.01pct_low"), rate_and_time(low(0.001)), Tone::Value));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low"] {
                    rows.push(line(larp_core::i18n::text(key), "—", Tone::Dim));
                }
            }

            rows.push(rule());

            let cpu = cpu_model();
            if !cpu.is_empty() {
                rows.push(line("CPU", cpu, Tone::Text));
            }
            if let Some(gpu) = gpu_model() {
                rows.push(line("GPU", gpu, Tone::Text));
            }
            let [busy, copied] = [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            if !busy.is_nan() {
                rows.push(line(
                    larp_core::i18n::text("perf.gpu_load"),
                    format!("{busy:.0}% · {copied:.0} MB/f"),
                    Tone::Value,
                ));
            }
            rows.push(line("RAM", format!("{:.1} GB", gb(crate::host::private_resident())), Tone::Value));
            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                rows.push(line("VRAM", format!("{:.1} / {:.1} GB", gb(g[0][1]), gb(g[0][0])), over(g[0])));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        larp_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }

            rows.push(rule());

            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            rows.push(line(larp_core::i18n::text("perf.pipelines"), fmt_count(made + loaded), Tone::Value));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    larp_core::i18n::text("perf.compiling"),
                    larp_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                    Tone::BadgeLater,
                ));
            }

            Panel { columns: COLUMNS, rows }
        }
    }

    fn strip_trademarks(raw: &str) -> String {
        raw.replace("(R)", "")
            .replace("(r)", "")
            .replace("(TM)", "")
            .replace("(tm)", "")
            .replace('®', "")
            .replace('™', "")
    }

    fn fit_model_width(mut text: String, max_cols: usize) -> String {
        if larp_core::i18n::display_width(&text) > max_cols {
            for prefix in ["NVIDIA ", "Intel ", "AMD "] {
                if let Some(rest) = text.strip_prefix(prefix) {
                    text = rest.trim().to_owned();
                    break;
                }
            }
        }
        if larp_core::i18n::display_width(&text) <= max_cols {
            return text;
        }
        let budget = max_cols.saturating_sub(1);
        let mut out = String::new();
        let mut used = 0usize;
        for ch in text.chars() {
            let w = larp_core::i18n::char_width(ch);
            if used + w > budget {
                break;
            }
            out.push(ch);
            used += w;
        }
        let mut result = out.trim_end().to_owned();
        result.push('…');
        result
    }

    fn is_ordinal_gen(token: &str) -> bool {
        for suffix in ["th", "st", "nd", "rd"] {
            if let Some(digits) = token.strip_suffix(suffix)
                && !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
        false
    }

    /// Condenses a raw CPUID processor brand string into a crisp model label
    /// (e.g. `"Intel(R) Xeon(R) CPU W-2195 @ 2.30GHz"` -> `"Intel Xeon W-2195"`).
    pub(super) fn clean_cpu_name(raw: &str, max_cols: usize) -> String {
        let s = strip_trademarks(raw);
        let s = s.split(" @ ").next().unwrap_or(&s);
        let s = s.split(" w/ ").next().unwrap_or(s);
        let s = s.split(" with ").next().unwrap_or(s);
        let mut tokens: Vec<&str> = s.split_whitespace().collect();
        if tokens.len() >= 3 && tokens[1].eq_ignore_ascii_case("Gen") && is_ordinal_gen(tokens[0]) {
            tokens.drain(..2);
        }
        if tokens.last().is_some_and(|t| t.eq_ignore_ascii_case("Processor")) {
            tokens.pop();
            if tokens.last().is_some_and(|t| {
                t.split_once('-').is_some_and(|(n, rest)| {
                    !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && rest.eq_ignore_ascii_case("Core")
                })
            }) {
                tokens.pop();
            }
        }
        tokens.retain(|t| !t.eq_ignore_ascii_case("CPU"));
        fit_model_width(tokens.join(" "), max_cols)
    }

    /// Condenses a DXGI adapter description into a crisp GPU model label.
    pub(super) fn clean_gpu_name(raw: &str, max_cols: usize) -> String {
        let s = strip_trademarks(raw);
        let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
        fit_model_width(joined, max_cols)
    }

    fn query_cpuid_brand() -> Option<String> {
        #[cfg(target_arch = "x86_64")]
        {
            let max_ext = core::arch::x86_64::__cpuid(0x8000_0000).eax;
            if max_ext < 0x8000_0004 {
                return None;
            }
            let mut bytes = [0u8; 48];
            for (i, leaf) in (0x8000_0002..=0x8000_0004).enumerate() {
                let r = core::arch::x86_64::__cpuid(leaf);
                let base = i * 16;
                bytes[base..base + 4].copy_from_slice(&r.eax.to_le_bytes());
                bytes[base + 4..base + 8].copy_from_slice(&r.ebx.to_le_bytes());
                bytes[base + 8..base + 12].copy_from_slice(&r.ecx.to_le_bytes());
                bytes[base + 12..base + 16].copy_from_slice(&r.edx.to_le_bytes());
            }
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            let s = String::from_utf8_lossy(&bytes[..end]).trim().to_owned();
            return (!s.is_empty()).then_some(s);
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            None
        }
    }

    fn cpu_model() -> &'static str {
        static CPU: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        CPU.get_or_init(|| {
            query_cpuid_brand()
                .map(|raw| clean_cpu_name(&raw, MAX_HW_COLS))
                .unwrap_or_default()
        })
    }

    fn gpu_model() -> Option<&'static str> {
        static GPU: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        if let Some(cached) = GPU.get() {
            return Some(cached.as_str());
        }
        let raw = crate::host::host().and_then(|h| h.adapter_name())?;
        let cleaned = clean_gpu_name(&raw, MAX_HW_COLS);
        if cleaned.is_empty() {
            return None;
        }
        let _ = GPU.set(cleaned);
        GPU.get().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::sampler::{MAX_HW_COLS, clean_cpu_name, clean_gpu_name, fmt_count, rate_and_time};

    #[test]
    fn formats_counts_and_frame_lows_cleanly() {
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(842), "842");
        assert_eq!(fmt_count(51_159), "51,159");
        assert_eq!(fmt_count(1_234_567), "1,234,567");
        assert_eq!(rate_and_time(16.6667), "60 FPS · 16.7 ms");
        assert_eq!(rate_and_time(125.0), "8 FPS · 125 ms");
    }

    #[test]
    fn condenses_cpu_and_gpu_model_names_within_hud_width() {
        assert_eq!(
            clean_cpu_name("Intel(R) Xeon(R) CPU W-2195 @ 2.30GHz", MAX_HW_COLS),
            "Intel Xeon W-2195"
        );
        assert_eq!(
            clean_cpu_name("AMD Ryzen 9 9900X 12-Core Processor", MAX_HW_COLS),
            "AMD Ryzen 9 9900X"
        );
        assert_eq!(
            clean_cpu_name("13th Gen Intel(R) Core(TM) i7-13700K", MAX_HW_COLS),
            "Intel Core i7-13700K"
        );
        assert_eq!(
            clean_gpu_name("AMD Radeon RX 7900 XTX", MAX_HW_COLS),
            "AMD Radeon RX 7900 XTX"
        );
        assert_eq!(
            clean_gpu_name("AMD Radeon(TM) RX 6700 XT", MAX_HW_COLS),
            "AMD Radeon RX 6700 XT"
        );
        assert_eq!(
            clean_gpu_name("NVIDIA GeForce RTX 4070 Ti SUPER", MAX_HW_COLS),
            "GeForce RTX 4070 Ti SUPER"
        );
    }
}
