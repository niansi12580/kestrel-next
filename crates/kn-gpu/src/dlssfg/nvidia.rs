// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted for Kestrel-Next (2026-12-13) from VODKA v0.7.0 by the VODKA
// and Larp contributors, https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d
// See THIRD-PARTY-NOTICES.md for attribution, changes and SDK terms.
//! DLSS-G is attached to the host's *one* normal Present. Never run
//! the internal NGX evaluation or the CPU display worker for these frames.
//! FSR and the legacy NGX fallback still have their own path in the parent.
use super::*;
use crate::streamline as sl;
use windows::Win32::Foundation::HWND;

// Slots are allocated on demand. A title may record several dispatches ahead
// of submission. Exhaustion passes through a real picture, not stale inputs.
pub(super) const COPY_SLOTS: usize = 12;
static CAP: AtomicU32 = AtomicU32::new(0);
static OWNER: AtomicBool = AtomicBool::new(false);
static HISTORY: Mutex<History> = Mutex::new(History::new());
static EXTRA: AtomicU64 = AtomicU64::new(0);

pub(super) fn take_extra() -> u64 {
    EXTRA.swap(0, Relaxed)
}

pub(crate) fn owns_frame() -> bool {
    OWNER.load(std::sync::atomic::Ordering::Acquire)
}

pub(super) fn prepare() -> u32 {
    let cap = sl::dlssg_state().map_or(1, |(_, _, n)| n.clamp(1, MOST_GENERATED));
    CAP.store(cap, Relaxed);
    cap
}

pub(super) fn limit() -> Option<u32> {
    let cap = CAP.load(Relaxed);
    if cap == 0 || !sl::ready() {
        return None;
    }
    Some(sl::stepped_down_max().map_or(cap, |max| max.min(cap)))
}

#[derive(Default)]
struct Recovery {
    consecutive: u32,
    retries: u8,
    rearm: bool,
}

impl Recovery {
    const EMPTY: Self = Self {
        consecutive: 0,
        retries: 0,
        rearm: false,
    };

    // Only continuous, focused frames with valid inputs count toward a
    // stuck provider. Menus, loading and Alt-Tab never spend retries.
    fn observe(&mut self, extras: u32, continuous: bool) -> bool {
        if !continuous {
            self.consecutive = 0;
        } else if extras != 0 {
            *self = Self::EMPTY;
        } else {
            self.consecutive += 1;
            if self.consecutive >= 90 {
                if self.retries >= 2 {
                    return false;
                }
                self.consecutive = 0;
                self.retries += 1;
                self.rearm = true;
            }
        }
        true
    }
}

struct History {
    previous: Option<View>,
    // Only used for a rescaled or format-converted pre-UI scene.
    scene: Option<ID3D12Resource>,
    generating: bool,
    retained: bool,
    continuous: bool,
    baseline: bool,
    failures: u8,
    recovery: Recovery,
}

impl History {
    const fn new() -> Self {
        Self {
            previous: None,
            scene: None,
            generating: false,
            retained: false,
            continuous: false,
            baseline: false,
            failures: 0,
            recovery: Recovery::EMPTY,
        }
    }

    fn pause(&mut self) {
        self.previous = None;
        self.continuous = false;
        self.recovery.consecutive = 0;
        if self.generating && sl::dlssg(false, 1).is_some() {
            self.generating = false;
        }
    }

    // A refused Off is not permission to start another pacer. Retry
    // exclusively from the presenter, never from the settings thread.
    fn stop(&mut self) -> bool {
        self.pause();
        if self.generating {
            return false;
        }
        if self.retained {
            crate::host::settle_for_fg();
            sl::release_resources();
        }
        *self = Self::new();
        true
    }

    fn fail(&mut self, reason: &'static str) {
        self.pause();
        FAILED[Generator::Dlss.index()].fetch_add(1, Relaxed);
        self.failures = self.failures.saturating_add(1);
        if self.failures == 1 {
            tracing::warn!(reason, "Streamline: presenting the real frame");
        }
        if self.failures >= FAILURES_TO_GIVE_UP as u8 {
            give_up(
                Generator::Dlss,
                format_args!("Streamline: {reason}; restart with -NvidiaFG ngx for the legacy path"),
            );
        }
    }
}

/// Called at the same present boundary as the legacy generator switch.
pub(super) fn select(host: &Host, swap: &IDXGISwapChain3, window: [u32; 2], format: DXGI_FORMAT) -> bool {
    let (generator, count) = wanted();
    if generator != Generator::Dlss || count == 0 {
        if owns_frame() {
            let mut history = held(&HISTORY);
            GENERATED_EACH.store(0, Relaxed);
            RUNNING.store(0, Relaxed);
            if !history.stop() {
                return true;
            }
            OWNER.store(false, std::sync::atomic::Ordering::Release);
            forget_inputs();
            tracing::info!("Streamline: DLSS-G off; frame generation selection changed");
        }
        return false;
    }
    if !owns_frame() {
        // Respect the legacy lock order. Drain the old FSR pacer before
        // starting another provider; never compete for the back buffer.
        let _showing = held(&SHOWING);
        let mut side = held(&PRESENTING);
        if side.is_some() {
            switch(&mut side, host, swap, (window, format), (Generator::Fsr, 0));
        }
        forget_inputs();
        OWNER.store(true, std::sync::atomic::Ordering::Release);
    }
    if generated_each() != count || running() != Some(Generator::Dlss) {
        held(&HISTORY).previous = None;
        GENERATED_EACH.store(count, Relaxed);
        RUNNING.store(Generator::Dlss.index() as u32 + 1, Relaxed);
        tracing::info!(
            generated_each = count,
            "DLSS frame generation: on, NVIDIA Streamline owns presentation"
        );
    }
    true
}

pub(crate) fn before_resize() -> bool {
    if owns_frame() {
        if !held(&HISTORY).stop() {
            return false;
        }
        forget_inputs();
    }
    true
}

fn scale(factor: f32, extent: u32) -> f32 {
    (if factor == 0.0 { 1.0 } else { factor }) / extent.max(1) as f32
}

fn valid_size(extent: [u32; 2], desc: (u64, u32, i32)) -> bool {
    extent[0] != 0 && extent[1] != 0 && u64::from(extent[0]) <= desc.0 && extent[1] <= desc.1
}

fn constants(inputs: &Inputs, view: &View, before: Option<&View>) -> sl::Constants {
    let previous = before.unwrap_or(view);
    let [right, up, forward, position] = view.axes();
    let mut c = sl::Constants::default();
    c.view_to_clip = single(&view.to_clip);
    c.clip_to_view = single(&view.from_clip);
    c.clip_to_prev_clip = single(&view.clip_to_clip_of(previous));
    c.prev_clip_to_clip = single(&previous.clip_to_clip_of(view));
    c.jitter = inputs.jitter;
    c.mvec_scale = [0, 1].map(|i| scale(inputs.vectors_scale[i], inputs.vectors_size[i]));
    c.position = position;
    c.up = up;
    c.right = right;
    c.forward = forward;
    c.near = view.near;
    c.far = view.far;
    c.fov = view.fov;
    c.aspect = view.aspect;
    c.depth_inverted = u8::from(inputs.depth_inverted);
    c.reset = u8::from(inputs.reset || before.is_none());
    c.motion_vectors_jittered = u8::from(inputs.vectors_jittered);
    c
}

fn extent([width, height]: [u32; 2]) -> sl::Extent {
    sl::Extent {
        top: 0,
        left: 0,
        width,
        height,
    }
}

/// Tag before the title's separate UI planes and our overlay. The SDK
/// copies eOnlyValidNow inputs on this list. The host already orders the
/// present list after the scene; retain its inputs until its fence lands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tag(
    copy: &HostList,
    shown: &ID3D12Resource,
    back: &ID3D12Resource,
    state: D3D12_RESOURCE_STATES,
    whole: bool,
    size: [u32; 2],
    frame: u64,
    plain: bool,
    hwnd: HWND,
) {
    if generated_each() == 0 {
        return;
    }
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let inputs = held(&SUBMITTED).take();
    let hudless = crate::hudless::presented(shown).map(|h| h.bare);
    let mut history = held(&HISTORY);
    // SAFETY: read-only query; no window ownership transfer.
    let focused = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
        let focus = GetForegroundWindow();
        !IsIconic(hwnd).as_bool() && (focus.0.is_null() || focus == hwnd)
    };
    if plain || !focused || !sl::resolution_ok(size) {
        history.pause();
        history.recovery = Recovery::EMPTY;
        STEPPED_ASIDE.fetch_add(1, Relaxed);
        return;
    }
    let Some(inputs) = inputs else {
        history.pause();
        NO_INPUTS.fetch_add(1, Relaxed);
        return;
    };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        history.pause();
        NO_CAMERA.fetch_add(1, Relaxed);
        return;
    };
    if frame == 0 {
        history.fail("missing Reflex frame");
        return;
    }
    if !valid_size(inputs.render, inputs.copies.made_for[0])
        || !valid_size(inputs.vectors_size, inputs.copies.made_for[1])
        || !inputs
            .vectors_scale
            .into_iter()
            .chain(inputs.jitter)
            .all(f32::is_finite)
    {
        history.fail("invalid depth or motion-vector extent");
        return;
    }
    if std::mem::take(&mut history.recovery.rearm) {
        // One explicit OFF present, then ON on the next good frame.
        history.pause();
        STEPPED_ASIDE.fetch_add(1, Relaxed);
        return;
    }
    let reset = history.previous.is_none() || inputs.reset;
    let c = constants(&inputs, &view, history.previous.as_ref());
    if !sl::set_constants(frame, &c) {
        history.fail("camera constants");
        return;
    }
    // Do not tag a DXGI back buffer, even as eOnlyValidNow. The common
    // plugin can retain a reference across Present, blocking ResizeBuffers
    // with DXGI_ERROR_INVALID_CALL. Prefer the original pre-HUD capture or
    // the already bracketed first plane. Only scaling needs another copy.
    let list = &copy.list;
    let output = describe(back).1;
    let (image, transition_image) = if let Some(scene) = hudless.filter(|r| whole && describe(r).1 == output) {
        (scene, true)
    } else if whole && describe(shown).1 == output {
        // The host has already made this plane readable as a copy source.
        (shown.clone(), false)
    } else {
        if history.scene.as_ref().is_none_or(|s| describe(s).1 != output) {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: output.0,
                Height: output.1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT(output.2),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            history.scene = texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST);
        }
        let Some(scene) = history.scene.clone() else {
            history.fail("pre-UI scene allocation");
            return;
        };
        // SAFETY: one graphics queue; the cached texture always rests in
        // COPY_DEST and the back buffer is returned in its original state.
        unsafe {
            list.ResourceBarrier(&[transition(back, state, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyResource(&scene, back);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, state)]);
        }
        (scene, true)
    };
    if transition_image {
        // SAFETY: pre-HUD captures and our cached scene both rest in COPY_DEST.
        unsafe {
            list.ResourceBarrier(&[transition(
                &image,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )])
        };
    }
    let tagged = sl::tag(
        frame,
        list,
        sl::Tag {
            texture: &inputs.copies.depth,
            state: INPUT_REST.0 as u32,
            extent: extent(inputs.render),
        },
        sl::Tag {
            texture: &inputs.copies.vectors,
            state: INPUT_REST.0 as u32,
            extent: extent(inputs.vectors_size),
        },
        Some(sl::Tag {
            texture: &image,
            state: D3D12_RESOURCE_STATE_COPY_SOURCE.0 as u32,
            extent: extent(size),
        }),
    );
    // SAFETY: pair the transition above on all return paths, including a refused tag.
    if transition_image {
        unsafe {
            list.ResourceBarrier(&[transition(
                &image,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )])
        };
    }
    copy.hold(Box::new((inputs.copies, image)));
    if !tagged {
        history.fail("resource tagging");
        return;
    }
    if !history.generating {
        // Never attribute time spent in menus to the first DLSS-G frame.
        history.baseline = sl::dlssg_state().is_some();
    }
    let Some(each) = sl::dlssg(true, generated_each()) else {
        history.fail("DLSS-G options");
        return;
    };
    GENERATED_EACH.store(each, Relaxed);
    history.generating = true;
    history.retained = true;
    history.continuous = !reset;
    history.previous = Some(view);
    history.failures = 0;
    RESETS.fetch_add(u64::from(reset), Relaxed);
}

fn extra_pictures(state: Option<(u32, u32, u32)>, expected: u32) -> u32 {
    // State is sampled immediately after every Present. Never substitute
    // the configured multiplier for an absent/failed measurement.
    match state {
        Some((0, actual, _)) => actual.saturating_sub(1).min(expected),
        _ => 0,
    }
}

// The SDK reports cumulative output since the last successful call.
// After a failed read the next result can include several *real* frames;
// re-establish the baseline instead of mistaking them for interpolations.
fn sample(baseline: &mut bool, state: Option<(u32, u32, u32)>, expected: u32) -> u32 {
    if std::mem::replace(baseline, state.is_some()) {
        extra_pictures(state, expected)
    } else {
        0
    }
}

pub(crate) fn presented(success: bool, elapsed: Duration) {
    let mut history = held(&HISTORY);
    if !success {
        history.pause();
        return;
    }
    if generated_each() == 0 {
        return;
    }
    note_wait(0, elapsed);
    PRESENTED.fetch_add(1, Relaxed);
    if !history.generating {
        return;
    }
    let state = sl::dlssg_state();
    if let Some((_, _, cap)) = state
        && cap > 0
    {
        CAP.store(cap.min(MOST_GENERATED), Relaxed);
    }
    let extra = sample(&mut history.baseline, state, generated_each());
    GENERATED[Generator::Dlss.index()].fetch_add(u64::from(extra), Relaxed);
    EXTRA.fetch_add(u64::from(extra), Relaxed);
    // Host::presented counted the real picture once.
    for _ in 0..extra {
        crate::overlay::perf::presented();
    }
    let continuous = history.continuous;
    if !history.recovery.observe(extra, continuous) {
        give_up(
            Generator::Dlss,
            format_args!(
                "Streamline reported no generated pictures after two recovery cycles; restart with -NvidiaFG ngx"
            ),
        );
    } else if history.recovery.rearm {
        tracing::warn!(?state, "Streamline: no generated output; scheduling an off/on cycle");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_motion_vectors_without_changing_their_sign() {
        assert_eq!(scale(-1280., 1280), -1.);
        assert_eq!(scale(0., 720), 1. / 720.);
        assert!(valid_size([1280, 720], (1920, 1080, 42)));
        assert!(!valid_size([0, 720], (1920, 1080, 42)));
        assert!(!valid_size([1280, 1081], (1920, 1080, 42)));
    }

    #[test]
    fn measures_real_extras_and_never_invents_output() {
        assert_eq!(extra_pictures(None, 3), 0);
        assert_eq!(extra_pictures(Some((0, 0, 3)), 3), 0);
        assert_eq!(extra_pictures(Some((0, 1, 3)), 3), 0);
        assert_eq!(extra_pictures(Some((0, 2, 3)), 3), 1);
        assert_eq!(extra_pictures(Some((0, 4, 3)), 3), 3);
        assert_eq!(extra_pictures(Some((0, 4, 3)), 1), 1);
        assert_eq!(extra_pictures(Some((4, 4, 3)), 3), 0);
    }

    #[test]
    fn after_a_failed_sample_rebase_instead_of_counting_older_real_frames() {
        let mut base = true;
        assert_eq!(sample(&mut base, None, 1), 0);
        assert_eq!(sample(&mut base, Some((0, 2, 1)), 1), 0);
        assert_eq!(sample(&mut base, Some((0, 2, 1)), 1), 1);
    }

    #[test]
    fn bounded_recovery_skips_inactive_frames_and_resets_on_success() {
        let mut r = Recovery::EMPTY;
        for _ in 0..500 {
            assert!(r.observe(0, false));
        }
        assert!(!r.rearm);
        for _ in 0..89 {
            assert!(r.observe(0, true));
        }
        assert!(!r.rearm);
        assert!(r.observe(0, true) && r.rearm);
        assert!(r.observe(1, true) && !r.rearm);
        for _ in 0..2 {
            for _ in 0..90 {
                assert!(r.observe(0, true));
            }
            assert!(std::mem::take(&mut r.rearm));
            assert!(r.observe(0, false));
        }
        for _ in 0..89 {
            assert!(r.observe(0, true));
        }
        assert!(!r.observe(0, true));
    }
}
