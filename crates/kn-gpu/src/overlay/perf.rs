//! F9 cycles from hidden to a single FPS counter, then full telemetry,
//! then hidden. Both views share the same history. No hardware queries,
//! percentile sorting or graph construction are needed for the counter.
//! Existing benchmark launchers that set KN_PERF_OVERLAY=1 start in Full.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    Hidden,
    Compact,
    Full,
}

impl Mode {
    fn initial(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" => Self::Hidden,
            "fps" | "compact" => Self::Compact,
            _ => Self::Full,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Hidden => Self::Compact,
            Self::Compact => Self::Full,
            Self::Full => Self::Hidden,
        }
    }
}

static MODE: LazyLock<AtomicU8> = LazyLock::new(|| {
    let value = kn_core::env_var("KN_PERF_OVERLAY").unwrap_or_default();
    AtomicU8::new(Mode::initial(&value) as u8)
});

fn mode() -> Mode {
    match MODE.load(Ordering::Acquire) {
        1 => Mode::Compact,
        2 => Mode::Full,
        _ => Mode::Hidden,
    }
}

/// Called once per key-down edge, never on auto-repeat. Serialize with frame()
/// so that an in-flight refresh cannot put back a just-hidden panel.
pub fn toggle() {
    let mut sampler = sampler::lock();
    let next = mode().next();
    MODE.store(next as u8, Ordering::Release);
    if next == Mode::Hidden {
        super::hide_corner();
        *sampler = None;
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
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, Mode, Ordering, PRESENTS, mode};

    /// The panel's width in characters (roomy enough for 4K render-to-output
    /// resolution and hardware strings), and the history length of the
    /// contiguous `2px`-column sparkline.
    pub(super) const COLUMNS: u16 = 36;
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
    /// How long after its count last moved ray tracing or the layer's
    /// upscaler counts as running.
    const LIVE: Duration = Duration::from_secs(1);

    /// A count kept elsewhere that grows while something runs, and when
    /// the panel last saw it move.
    struct Seen {
        count: u64,
        moved: Option<Instant>,
    }

    impl Seen {
        /// From the count as it stands: what moved before the panel showed
        /// does not count.
        fn new(count: u64) -> Self {
            Seen { count, moved: None }
        }

        /// Whether the count moved in the last [`LIVE`].
        fn live(&mut self, count: u64, now: Instant) -> bool {
            if count != self.count {
                (self.count, self.moved) = (count, Some(now));
            }
            self.moved.is_some_and(|at| now.duration_since(at) < LIVE)
        }
    }

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        shown: Mode,
        last_compact: Option<u32>,
        generating: bool,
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
        /// The host's builds of the title's ray-tracing structures, and
        /// the dispatches of the layer's upscaler.
        rt: Seen,
        upscales: Seen,
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        if mode() == Mode::Hidden {
            return;
        }
        let mut held = lock();
        let view = mode();
        if view == Mode::Hidden {
            return;
        }
        let now = Instant::now();
        let s = held.get_or_insert_with(|| Sampler {
            shown: Mode::Hidden,
            last_compact: None,
            generating: false,
            last: now,
            times: VecDeque::with_capacity(GRAPH + 1),
            minute: VecDeque::new(),
            minute_ms: 0.0,
            refreshed: None,
            presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
            rt: Seen::new(crate::rt::activity().0),
            upscales: Seen::new(crate::dlss::last_upscale().0),
        });
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            // Multi-second gaps (>= 1000 ms) are save-load blackouts, scene transitions,
            // or unfocused pauses rather than rendered gameplay frames; reset the rolling
            // window so loading transitions do not pin 1% / 0.1% lows at 0-2 FPS for 60s.
            const PAUSE_RESET_MS: f32 = 1000.0;
            if ms >= PAUSE_RESET_MS || crate::pipeline::holding_input() {
                s.times.clear();
                s.minute.clear();
                s.minute_ms = 0.0;
                s.presents.clear();
            } else {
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
        }
        s.last = now;
        // Switching views is immediate, but must not make a tiny sampling
        // interval (two quick F9 presses) look like a sudden FPS change.
        let due = s.refreshed.is_none_or(|at| now.duration_since(at) >= REFRESH);
        if !due && s.shown == view {
            return;
        }
        let xess = crate::xefg::generated_presents();
        let generating = crate::dlssfg::generated_each() > 0 || xess.is_some();
        if s.generating != generating {
            s.presents.clear();
            s.generating = generating;
        }
        if due || s.presents.is_empty() {
            s.refreshed = Some(now);
            // Real Presents, AMD callbacks and Streamline output are already
            // counted. For XeSS add only the extra frames the SDK reported.
            let count = PRESENTS.load(Ordering::Relaxed).wrapping_add(xess.unwrap_or(0));
            s.presents.push_back((now, count));
            if s.presents.len() > PRESENT_SAMPLES {
                s.presents.pop_front();
            }
        }
        let rates = Rates::sample(&s.times, &s.presents, generating);
        let panel = if view == Mode::Compact {
            if s.shown == view && s.last_compact == rates.primary() {
                return; // Reuse the existing upload, even across a sampler refresh.
            }
            s.last_compact = rates.primary();
            rates.compact()
        } else {
            s.panel(now, rates)
        };
        s.shown = view;
        super::super::show_in_corner(panel);
    }

    #[derive(Debug, Copy, Clone)]
    pub(super) struct Rates {
        pub(super) native: Option<u32>,
        pub(super) output: Option<u32>,
        ms: Option<f32>,
    }

    impl Rates {
        pub(super) fn sample(
            times: &VecDeque<f32>,
            presents: &VecDeque<(Instant, u64)>,
            generating: bool,
        ) -> Self {
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let ms = (n > 0 && sum > 0.0 && sum.is_finite()).then(|| sum / n as f32);
            let native = ms.map(|v| (1000.0 / v).round() as u32);
            let output = match (presents.front(), presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1)))
                    if generating && native.is_some() && c1 > c0 && t1 > t0 =>
                {
                    Some(((c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64()).round() as u32)
                }
                _ => None,
            };
            Self { native, output, ms }
        }

        pub(super) fn primary(self) -> Option<u32> {
            self.output.or(self.native)
        }

        pub(super) fn compact(self) -> Panel {
            let text = self.primary().map_or_else(|| "—".to_owned(), |fps| fps.to_string());
            Panel {
                columns: 15,
                rows: vec![Row { band: Band::Compact, spans: vec![span(0, text, Tone::Heading)] }],
            }
        }

        fn heading(self) -> Row {
            let mut spans = Vec::with_capacity(6);
            if let Some(rate) = self.output {
                spans.push(span(0, rate.to_string(), Tone::Heading));
                spans.push(span(0, kn_core::i18n::text("perf.output_fps"), Tone::Dim));
            }
            let native = self.native.map_or_else(|| "—".to_owned(), |v| v.to_string());
            spans.push(span(0, native, if self.output.is_some() { Tone::Value } else { Tone::Heading }));
            spans.push(span(0, kn_core::i18n::text("perf.native_fps"), Tone::Dim));
            let ms = self.ms.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
            spans.push(span(0, ms, Tone::Text));
            spans.push(span(0, kn_core::i18n::text("perf.frame_ms"), Tone::Dim));
            Row { band: Band::Head, spans }
        }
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
        span(COLUMNS.saturating_sub(kn_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// `text` cut to `width` display columns.
    pub(super) fn fit(text: &str, width: usize) -> String {
        let mut used = 0;
        text.chars()
            .take_while(|&c| {
                used += kn_core::i18n::char_width(c);
                used <= width
            })
            .collect()
    }

    /// A row of a label at the left and its value at the right, the label cut
    /// only if it would run into the value.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        let value = value.into();
        let room = usize::from(COLUMNS).saturating_sub(kn_core::i18n::display_width(&value) + 1);
        Row {
            band: Band::Plain,
            spans: vec![span(0, fit(label, room), Tone::Dim), right(value, tone)],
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

    /// FSR with the version AMD's runtime names, after its major version:
    /// `"FSR 4 (4.0.2)"`.
    pub(super) fn fsr(version: Option<String>) -> String {
        let Some(v) = version else { return "FSR".to_owned() };
        match v.split('.').next().filter(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit())) {
            Some(major) => format!("FSR {major} ({v})"),
            None => format!("FSR ({v})"),
        }
    }

    /// Short FSR label (`"FSR 4"` / `"FSR 3"`) used when pairing with long
    /// quality-mode names on a single 36-column row.
    fn fsr_short(version: Option<String>) -> String {
        let Some(v) = version else { return "FSR".to_owned() };
        match v.split('.').next().filter(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit())) {
            Some(major) => format!("FSR {major}"),
            None => "FSR".to_owned(),
        }
    }

    /// The settings' upscaler modes (`kn_game`'s `upscaler_mode`): the
    /// part of the output's side the title renders, and the key of each's
    /// name.
    const MODES: [(f64, &str); 5] = [
        (1.0, "menu.choice.native"),
        (2.0 / 3.0, "menu.choice.quality"),
        (0.58, "menu.choice.balanced"),
        (0.5, "menu.choice.performance"),
        (1.0 / 3.0, "menu.choice.ultra_performance"),
    ];
    /// How many pixels of the output's width the render width may lie from
    /// its mode's: half the 16 of the grid it is put on (`crate::dlss`),
    /// and a little.
    const MODE_NEAR_PIXELS: f64 = 8.5;

    /// The key of the name of the settings' mode a render width is of for
    /// an output width; `None` for another part (one asked for in the
    /// environment).
    pub(super) fn mode_key(render: u32, output: u32) -> Option<&'static str> {
        let part = f64::from(render) / f64::from(output.max(1));
        let near = MODE_NEAR_PIXELS / f64::from(output.max(1));
        MODES.iter().find(|m| (m.0 - part).abs() <= near).map(|m| m.1)
    }

    /// System memory load percentage (`GlobalMemoryStatusEx`), when on Windows.
    fn system_ram_load() -> Option<u32> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
            // SAFETY: plain data filled in by GlobalMemoryStatusEx.
            let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
                return Some(m.dwMemoryLoad);
            }
            None
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The time since the process started, as `h:mm:ss`.
    fn session() -> Option<String> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::FILETIME;
            use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
            use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
            let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            static STARTED: OnceLock<Option<u64>> = OnceLock::new();
            let started = (*STARTED.get_or_init(|| {
                let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
                // SAFETY: our own process and four valid out pointers.
                let ok = unsafe {
                    GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user)
                } != 0;
                ok.then(|| ticks(created))
            }))?;
            let mut now = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            // SAFETY: a valid out pointer.
            unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
            let s = ticks(now).saturating_sub(started) / 10_000_000;
            Some(format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60))
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn antilag_status() -> Option<(bool, u64)> {
        #[cfg(windows)]
        {
            crate::antilag::status()
        }
        #[cfg(not(windows))]
        {
            None
        }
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
        fn panel(&mut self, now: Instant, rates: Rates) -> Panel {
            let each = crate::dlssfg::generated_each();
            let xess = crate::xefg::status();
            let running_gen = crate::dlssfg::running();
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let time = session().map(|s| right(s, Tone::Text));
            let brand = Row { band: Band::Brand, spans: time.into_iter().collect() };
            let mut rows = vec![brand, rates.heading()];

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
                rows.push(line(kn_core::i18n::text("perf.1pct_low"), rate_and_time(low(0.01)), Tone::Value));
                rows.push(line(kn_core::i18n::text("perf.01pct_low"), rate_and_time(low(0.001)), Tone::Value));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low"] {
                    rows.push(line(kn_core::i18n::text(key), "—", Tone::Dim));
                }
            }

            rows.push(rule());

            // Hardware & memory telemetry.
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
                    kn_core::i18n::text("perf.gpu_load"),
                    format!("{busy:.0}% · {copied:.0} MB/f"),
                    Tone::Value,
                ));
            }
            let resident_gb = gb(crate::host::private_resident());
            let ram_str = match system_ram_load() {
                Some(load) => format!("{resident_gb:.1} GB ({load}%)"),
                None => format!("{resident_gb:.1} GB"),
            };
            rows.push(line("RAM", ram_str, Tone::Value));
            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                let vram_val = match crate::cardmem::active_auto_texture_drop() {
                    Some(drop) => format!("{:.1} / {:.1} GB · -{drop}M", gb(g[0][1]), gb(g[0][0])),
                    None => format!("{:.1} / {:.1} GB", gb(g[0][1]), gb(g[0][0])),
                };
                rows.push(line("VRAM", vram_val, over(g[0])));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        kn_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }

            rows.push(rule());

            // Live upscaler + quality + render->output resolution.
            let (dispatches, kind, [rw, rh, ow, oh]) = crate::dlss::last_upscale();
            let upscaling = self.upscales.live(dispatches, now);
            let named = |k: u32| match k {
                crate::dlss::DLSS => "DLSS".to_owned(),
                crate::dlss::FSR => fsr(crate::fsr::version()),
                _ => kn_core::i18n::text("perf.title_own").to_owned(),
            };
            let told = crate::dlss::told();
            if upscaling && rw > 0 && ow > 0 {
                let mode_str = match mode_key(rw, ow) {
                    Some(key) => kn_core::i18n::text(key).to_owned(),
                    None => format!("{:.0}%", f64::from(rw) * 100.0 / f64::from(ow)),
                };
                let full_up = format!("{} · {mode_str}", named(kind));
                let up_val = if kn_core::i18n::display_width(&full_up) <= 24 {
                    full_up
                } else {
                    let short = match kind {
                        crate::dlss::FSR => fsr_short(crate::fsr::version()),
                        _ => named(kind),
                    };
                    format!("{short} · {mode_str}")
                };
                rows.push(line(kn_core::i18n::text("perf.upscaler"), up_val, Tone::Now));
                rows.push(line(
                    kn_core::i18n::text("perf.resolution"),
                    format!("{rw}×{rh} → {ow}×{oh}"),
                    Tone::Value,
                ));
            } else {
                let tone = if told == crate::dlss::OWN { Tone::Value } else { Tone::Dim };
                rows.push(line(kn_core::i18n::text("perf.upscaler"), named(told), tone));
            }

            // Active / waiting Frame Generation detail row.
            let fg_detail = if let Some((v, shown_each)) = &xess {
                let label = if v.is_empty() {
                    format!("XeSS · {shown_each}x")
                } else {
                    format!("XeSS {v} · {shown_each}x")
                };
                Some((label, Tone::Now))
            } else if crate::xefg::presents() {
                Some(("XeSS (waiting)".to_owned(), Tone::Dim))
            } else {
                match running_gen {
                    Some(crate::dlssfg::Generator::Dlss) if each > 0 => {
                        let route = if crate::streamline::active() { "DLSS-G (SL)" } else { "DLSS" };
                        Some((format!("{route} · {}x", each + 1), Tone::Now))
                    }
                    Some(crate::dlssfg::Generator::Fsr) if each > 0 => {
                        Some((format!("{} · {}x", fsr(crate::dlssfg::fsr_version_made()), each + 1), Tone::Now))
                    }
                    _ => None,
                }
            };
            if let Some((fg_text, fg_tone)) = fg_detail {
                rows.push(line(kn_core::i18n::text("perf.frame_gen"), fg_text, fg_tone));
            }

            // Compact Ray Tracing + Low-Latency (Anti-Lag 2 / XeLL) status row.
            let (builds, host_rt) = crate::rt::activity();
            let rt_enabled = crate::rt::live_enabled();
            let rt_live = rt_enabled && self.rt.live(builds, now);
            let rt_word = if !rt_enabled {
                kn_core::i18n::text("menu.choice.off")
            } else {
                match (rt_live, host_rt) {
                    (true, _) => kn_core::i18n::text("menu.choice.on"),
                    (false, true) => kn_core::i18n::text("perf.rt_idle"),
                    (false, false) => kn_core::i18n::text("menu.choice.off"),
                }
            };
            let (lat_word, lat_live) = if crate::xefg::presents() {
                ("XeLL".to_owned(), true)
            } else {
                match antilag_status() {
                    Some((true, _)) => ("Anti-Lag 2".to_owned(), true),
                    Some((false, _)) => (kn_core::i18n::text("perf.al2_paused").to_owned(), false),
                    None => (format!("AL2 {}", kn_core::i18n::text("menu.choice.off")), false),
                }
            };
            let rt_lat_tone = if rt_live {
                Tone::Now
            } else if lat_live {
                Tone::Value
            } else {
                Tone::Dim
            };
            rows.push(line(
                kn_core::i18n::text("perf.rt_latency"),
                format!("RT {rt_word} · {lat_word}"),
                rt_lat_tone,
            ));

            // Host pipeline count (with active shader wave width), live compile badge, and session duration.
            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            let wave = crate::host::wave_badge();
            rows.push(line(
                kn_core::i18n::text("perf.pipelines"),
                format!("{wave} · {}", fmt_count(made + loaded)),
                Tone::Value,
            ));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    kn_core::i18n::text("perf.compiling"),
                    kn_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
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
        if kn_core::i18n::display_width(&text) > max_cols {
            for prefix in ["NVIDIA ", "Intel ", "AMD "] {
                if let Some(rest) = text.strip_prefix(prefix) {
                    text = rest.trim().to_owned();
                    break;
                }
            }
        }
        if kn_core::i18n::display_width(&text) <= max_cols {
            return text;
        }
        let budget = max_cols.saturating_sub(1);
        let mut out = String::new();
        let mut used = 0usize;
        for ch in text.chars() {
            let w = kn_core::i18n::char_width(ch);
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
        let s = s.split(" @").next().unwrap_or(&s);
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
            #[allow(unused_unsafe)]
            let cpuid = |leaf: u32| unsafe { core::arch::x86_64::__cpuid(leaf) };
            let max_ext = cpuid(0x8000_0000).eax;
            if max_ext < 0x8000_0004 {
                return None;
            }
            let mut bytes = [0u8; 48];
            for (i, leaf) in (0x8000_0002..=0x8000_0004).enumerate() {
                let r = cpuid(leaf);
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
        static CPU: OnceLock<String> = OnceLock::new();
        CPU.get_or_init(|| {
            query_cpuid_brand()
                .map(|raw| clean_cpu_name(&raw, MAX_HW_COLS))
                .unwrap_or_default()
        })
    }

    fn gpu_model() -> Option<&'static str> {
        static GPU: OnceLock<String> = OnceLock::new();
        if let Some(cached) = GPU.get() {
            return Some(cached.as_str());
        }
        let raw = crate::host::host()?.adapter_name();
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
    use super::sampler::{
        COLUMNS, MAX_HW_COLS, clean_cpu_name, clean_gpu_name, fit, fmt_count, fsr, mode_key, rate_and_time,
    };

    #[test]
    fn f9_cycles_and_respects_explicit_benchmark_start() {
        use super::Mode::*;
        assert_eq!(Hidden.next(), Compact);
        assert_eq!(Compact.next(), Full);
        assert_eq!(Full.next(), Hidden);
        for v in ["", " 0 ", "off"] {
            assert_eq!(super::Mode::initial(v), Hidden);
        }
        for v in ["1", "full", "2"] {
            assert_eq!(super::Mode::initial(v), Full);
        }
        assert_eq!(super::Mode::initial("FPS"), Compact);
    }

    #[test]
    fn compact_prefers_counted_output_and_keeps_native_fallback() {
        use super::sampler::Rates;
        use std::collections::VecDeque;
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let times = VecDeque::from([25.0; 40]);
        // 73 output frames, not 40 multiplied by a nominal 2×.
        let p = VecDeque::from([(t, 120), (t + Duration::from_secs(1), 193)]);
        let rates = Rates::sample(&times, &p, true);
        assert_eq!((rates.native, rates.output, rates.primary()), (Some(40), Some(73), Some(73)));
        let compact = rates.compact();
        assert_eq!(compact.rows.len(), 1);
        assert_eq!(compact.rows[0].spans.len(), 1);
        assert_eq!(compact.rows[0].spans[0].text, "73");
        assert_eq!(Rates::sample(&times, &p, false).primary(), Some(40));
        assert_eq!(Rates::sample(&times, &VecDeque::new(), true).primary(), Some(40));
        let idle = VecDeque::from([(t, 120), (t + Duration::from_secs(1), 120)]);
        assert_eq!(Rates::sample(&times, &idle, true).primary(), Some(40));
        assert_eq!(Rates::sample(&VecDeque::new(), &p, true).primary(), None);
    }

    #[test]
    fn formats_counts_and_frame_lows_cleanly() {
        assert_eq!(COLUMNS, 36);
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(842), "842");
        assert_eq!(fmt_count(51_159), "51,159");
        assert_eq!(fmt_count(1_234_567), "1,234_567".replace('_', ","));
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
            clean_cpu_name("AMD Ryzen 7 5700G with Radeon Graphics", MAX_HW_COLS),
            "AMD Ryzen 7 5700G"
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
            "NVIDIA GeForce RTX 4070 Ti SUPER"
                .strip_prefix("NVIDIA ")
                .filter(|_| "NVIDIA GeForce RTX 4070 Ti SUPER".len() > MAX_HW_COLS)
                .unwrap_or("NVIDIA GeForce RTX 4070 Ti SUPER")
        );
    }

    #[test]
    fn fsr_names_its_major_version() {
        assert_eq!(fsr(Some("4.0.2".to_owned())), "FSR 4 (4.0.2)");
        assert_eq!(fsr(Some("3.1.6".to_owned())), "FSR 3 (3.1.6)");
        assert_eq!(fsr(Some("unknown".to_owned())), "FSR (unknown)");
        assert_eq!(fsr(None), "FSR");
    }

    #[test]
    fn modes_by_the_render_width_on_the_grid() {
        assert_eq!(mode_key(1280, 1920), Some("menu.choice.quality"));
        assert_eq!(mode_key(1120, 1920), Some("menu.choice.balanced"));
        assert_eq!(mode_key(960, 1920), Some("menu.choice.performance"));
        assert_eq!(mode_key(640, 1920), Some("menu.choice.ultra_performance"));
        assert_eq!(mode_key(1488, 2560), Some("menu.choice.balanced"));
        assert_eq!(mode_key(848, 2560), Some("menu.choice.ultra_performance"));
        assert_eq!(mode_key(2224, 3840), Some("menu.choice.balanced"));
        assert_eq!(mode_key(736, 1280), Some("menu.choice.balanced"));
        assert_eq!(mode_key(432, 1280), Some("menu.choice.ultra_performance"));
        assert_eq!(mode_key(1152, 1920), None);
        assert_eq!(mode_key(1920, 1920), Some("menu.choice.native"));
    }

    #[test]
    fn fit_counts_wide_characters_twice() {
        assert_eq!(fit("resolution", 3), "res");
        assert_eq!(fit("分辨率", 3), "分");
        assert_eq!(fit("RT", 10), "RT");
    }
}
