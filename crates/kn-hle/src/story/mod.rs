//! F10 tools for an opt-in, separate offline story profile. The usual
//! launcher never starts the SDK or allocates a bridge. No settings or
//! entity handles from this page are written to the title's settings file.

mod actions;
mod aim;
mod bridge;
mod catalog;
mod effects;
mod engine;
mod inventory;
mod native;
#[cfg(windows)]
mod sdk;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use bridge::Bridge;
pub(crate) use bridge::Deck;
pub(crate) use catalog::Tool;

static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();
const TITLE: u32 = 0x7952987A;
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const MARKER: &str = "Kestrel story save copy v1";

pub fn requested() -> bool {
    std::env::var("KN_STORY_TOOLS").as_deref() == Ok("1")
}

fn profile(root: &Path, data: &Path, title: u32, hash: &str, vr: bool) -> Result<PathBuf, String> {
    if vr || title != TITLE || !hash.eq_ignore_ascii_case(BUILD) {
        return Err("story tools require the supported non-VR story build".into());
    }
    let expected = root.join("story-data");
    if expected != data
        || expected.canonicalize().ok().as_deref() != Some(expected.as_path())
        || !std::fs::read_to_string(data.join(".story-copy-v1")).is_ok_and(|s| s.trim() == MARKER)
    {
        return Err("story tools require an isolated save copy from the story launcher".into());
    }
    Ok(root.join("story-tools"))
}

fn root() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| e.to_string())?;
    exe.parent()
        .and_then(Path::parent)
        .map(Path::to_owned)
        .ok_or_else(|| "missing story root".into())
}

/// File and ABI validation only. This never loads the optional SDK.
pub fn check(title: u32, hash: &str, vr: bool) -> Result<(), String> {
    if !requested() {
        return Ok(());
    }
    if vr || title != TITLE || !hash.eq_ignore_ascii_case(BUILD) {
        return Err("unsupported story build".into());
    }
    #[cfg(windows)]
    {
        let found = sdk::check(&root()?.join("story-tools"))?;
        println!(
            "story          offline / ViceHook 0.15.0 verified, {found} exports; no SDK loaded"
        );
        Ok(())
    }
    #[cfg(not(windows))]
    Err("story SDK requires Windows x64".into())
}

/// Call before loading F10 state. Do not use on the doctor or bind-only path.
pub fn prepare(data: &Path, title: u32, hash: &str, vr: bool) -> Result<Option<PathBuf>, String> {
    if !requested() {
        return Ok(None);
    }
    let root = root()?;
    let data = data.canonicalize().map_err(|e| e.to_string())?;
    let dir = profile(&root, &data, title, hash, vr || crate::vr::enabled())?;
    BRIDGE
        .set(Arc::new(Bridge::default()))
        .map_err(|_| "duplicate story setup")?;
    Ok(Some(dir))
}

/// Start after input setup, before the first title thread runs.
pub fn start(dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        if BRIDGE.get().is_none() {
            return Err("missing story process".into());
        }
        sdk::start(dir)?;
        tracing::info!("story: registered offline F10 script; isolated saves; all options off");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err("story SDK requires Windows x64".into())
    }
}

#[inline]
pub(crate) fn aim_enabled() -> bool {
    BRIDGE.get().is_some_and(|b| b.feed.active())
}

pub(crate) fn poll_aim(mouse: bool, pad: bool, free: bool) {
    if let Some(link) = BRIDGE.get() {
        if !free
            || crate::settings::is_open()
            || crate::mousehook::is_menu_or_paused()
            || crate::mousehook::is_map_active()
            || crate::mousehook::cached_radial_wheel_active()
            || crate::modules::gameinput::mnk::mouse_right_stick_override_active()
        {
            link.feed.cancel();
        } else {
            link.feed.poll(Instant::now(), mouse, pad);
        }
    }
}

pub(crate) fn camera_turn(block: usize, rmb: bool, motion: (f32, f32)) -> Option<(f32, f32)> {
    let manual = motion.0.abs().max(motion.1.abs()) >= 65.0;
    let d = BRIDGE
        .get()?
        .feed
        .take(Instant::now(), block, rmb, manual)?;
    Some((d.yaw, d.pitch))
}
