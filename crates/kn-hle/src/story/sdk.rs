//! Optional Windows client of the public ViceHook 0.15.0 script SDK.
//! No general console, script, plugin or raw memory interfaces are bound.
use std::ffi::c_char;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::bridge::{Mode, Support};
use super::catalog::Tool::*;
use super::engine::{Engine, without};
use super::native::{Args, Entity, Game, Op, Point};

const SDK_DIGEST: &str = "d3b66f4ef1b769d78204c7bb4c983fae9992f3839360e8dbb0f8b3db9b6df3c7";
const SETTINGS: &str =
    "[keys]\nconsole_key=none\nreload_key=none\n[pipe]\non=0\n[overlay]\nin_frame=0\n";
const BUILD: u32 = 1794606036;
const VERSION: u32 = 0x000F00;

fn file(path: &Path, limit: u64) -> Result<(File, Vec<u8>), String> {
    let err = |e| format!("{}: {e}", path.display());
    let mut f = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(err)?;
    let len = f.metadata().map_err(err)?.len();
    if len > limit {
        return Err("unexpected story component size".into());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    f.read_to_end(&mut bytes).map_err(err)?;
    Ok((f, bytes))
}

/// Keep this in sync with Test-StoryKit. ViceHook creates ViceConsole.log
/// even when the console key is disabled. Only numeric log rotations are
/// valid: a file such as ViceHook.log.asi is still a plugin.
fn story_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "vicehook.dll" | "vicehook.ini" | "vicehook-crash.txt" | "license" | "notice.md"
    ) {
        return true;
    }
    let log = match name.rsplit_once('.') {
        Some((base, ext)) if !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => name.as_str(),
    };
    matches!(log, "vicehook.log" | "viceconsole.log" | "vicetrace.log")
}

/// Keep the SDK and its exact configuration open read-only during loading.
/// The process retains the module until exit. No changing or rescanning mods.
fn verify(dir: &Path) -> Result<[File; 2], String> {
    let attrs = |path: &Path| {
        fs::symlink_metadata(path)
            .map(|m| m.file_attributes())
            .map_err(|e| e.to_string())
    };
    if attrs(dir)? & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("story-tools must be a local directory".into());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !entry.file_name().to_str().is_some_and(story_file)
            || attrs(&path)? & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !path.is_file()
        {
            return Err(format!(
                "Unexpected file in story-tools: {}",
                path.display()
            ));
        }
    }
    let (ini, source) = file(&dir.join("ViceHook.ini"), 256)?;
    if String::from_utf8_lossy(&source).replace("\r\n", "\n") != SETTINGS {
        return Err("unexpected story SDK configuration".into());
    }
    let (dll, bytes) = file(&dir.join("ViceHook.dll"), 1_628_672)?;
    if blake3::hash(&bytes).to_hex().as_str() != SDK_DIGEST {
        return Err("ViceHook.dll is not the pinned 0.15.0 build".into());
    }
    // Bind-only checks validate the public interface without starting the
    // SDK or the game. Forwarded exports are not part of the pinned ABI.
    let info = kn_pe::ImageInfo::parse(&bytes).map_err(|e| e.to_string())?;
    for name in Api::NAMES {
        if !info
            .exports
            .iter()
            .any(|e| e.name.as_deref() == Some(*name) && e.rva.is_some())
        {
            return Err(format!("missing public SDK export {name}"));
        }
    }
    Ok([ini, dll])
}

type Main = extern "C" fn();
type Register = unsafe extern "C" fn(HMODULE, Main);

macro_rules! sdk {
    ($($name:ident : $ty:ty),+ $(,)?) => {
        #[allow(non_snake_case)]
        struct Api { $($name: $ty,)+ }

        impl Api {
            const NAMES: &[&str] = &[$(stringify!($name),)+];
            fn resolve(module: HMODULE) -> Result<Self, String> {
                Ok(Self {
                    $($name: {
                        let entry = unsafe {
                            GetProcAddress(module, concat!(stringify!($name), "\0").as_ptr())
                        }.ok_or_else(|| format!("missing story SDK export {}", stringify!($name)))?;
                        // SAFETY: exact 0.15.0 binary verified before load; these
                        // signatures match sdk/inc/main.h on Windows x64.
                        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(entry) }
                    },)+
                })
            }
        }
    }
}

sdk! {
    scriptRegister: Register,
    scriptWait: unsafe extern "C" fn(u32),
    getHookVersion: unsafe extern "C" fn() -> u32,
    getGameVersion: unsafe extern "C" fn() -> u32,
    gameStoryKnown: unsafe extern "C" fn() -> bool,
    getHookFeature: unsafe extern "C" fn(*const c_char) -> i32,
    nativeExists: unsafe extern "C" fn(u64) -> i32,
    nativeInit: unsafe extern "C" fn(u64),
    nativePush64: unsafe extern "C" fn(u64),
    nativeCall: unsafe extern "C" fn() -> *const u64,
    worldGetAll: unsafe extern "C" fn(i32, *mut Entity, i32) -> i32,
    spawnVehicle: unsafe extern "C" fn(u64, Point, f32, *mut Entity) -> i32,
    giveWeapon: unsafe extern "C" fn(Entity, u32) -> i32,
    addStoryCash: unsafe extern "C" fn() -> i32,
}

static API: OnceLock<Api> = OnceLock::new();

pub(super) fn check(dir: &Path) -> Result<usize, String> {
    verify(dir)?;
    Ok(Api::NAMES.len())
}

pub(super) fn start(dir: &Path) -> Result<(), String> {
    let _verified = verify(dir)?;
    let dll = dir.join("ViceHook.dll");
    let wide: Vec<_> = dll.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: absolute path, checked bytes, lifetime of this process. The
    // SDK's dependencies are system libraries, never current-dir plugins.
    let module = unsafe {
        if !GetModuleHandleW(windows_sys::w!("ViceHook.dll")).is_null() {
            return Err("story SDK already present in another loader".into());
        }
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let api = Api::resolve(module)?;
    if unsafe { (api.getHookVersion)() } != VERSION {
        return Err("incompatible story SDK".into());
    }
    let register = api.scriptRegister;
    API.set(api).map_err(|_| "story SDK already registered")?;
    // SAFETY: registration is allowed on the startup thread. The callback
    // and its module live for the process, and API is already initialized.
    unsafe {
        register(GetModuleHandleW(std::ptr::null()), script);
    }
    Ok(())
}

struct Fiber<'a>(&'a Api);

impl Fiber<'_> {
    fn capabilities(&self) -> Option<Support> {
        let api = self.0;
        // SAFETY: called on the SDK script thread after native binding.
        unsafe {
            if (api.getGameVersion)() != BUILD || !(api.gameStoryKnown)() {
                tracing::error!("story: SDK could not identify the story build");
                return None;
            }
            let mut support = Support::default();
            let mut missing = 0;
            for &op in Op::ALL {
                if (api.nativeExists)(op as u64) == 0 {
                    tracing::warn!(?op, "story: native unavailable");
                    if !without(&mut support, op) {
                        return None;
                    }
                    missing += 1;
                }
            }
            for (name, tool) in [
                (c"spawnVehicle", Spawn),
                (c"giveWeapon", Give),
                (c"addStoryCash", Cash),
                (c"worldGetAll", Strength),
            ] {
                if (api.getHookFeature)(name.as_ptr()) != 1 {
                    support.block(&[tool]);
                    tracing::warn!(?tool, "story: SDK feature unavailable");
                }
            }
            if !crate::mousehook::active() {
                support.block(&[Strength]);
            }
            tracing::info!(
                sdk = "0.15.0",
                native_count = Op::ALL.len(),
                missing,
                assist = support.has(Strength),
                training = support.has(TrainMax),
                "story: SDK script ready"
            );
            Some(support)
        }
    }
}

impl Game for Fiber<'_> {
    fn invoke(&self, op: Op, args: &Args) -> [u64; 2] {
        let api = self.0;
        let mut out = [0; 2];
        // SAFETY: the private Fiber is created on the registered script.
        // The caller provides typed arguments for one allow-listed operation;
        // copy the returned cells immediately, before the next SDK call.
        unsafe {
            (api.nativeInit)(op as u64);
            for &cell in args.cells() {
                (api.nativePush64)(cell);
            }
            let result = (api.nativeCall)();
            if !result.is_null() {
                for (i, word) in out.iter_mut().take(op.results()).enumerate() {
                    *word = result.add(i).read_unaligned();
                }
            } else if matches!(op, Op::IsPlayerOnline | Op::IsPedRunningMobilePhoneTask) {
                out[0] = 1; // Defer automatic work when a guard cannot be read.
            } else if matches!(
                op,
                Op::GetVehicleBodyHealth | Op::GetVehicleEngineHealth | Op::GetVehiclePetrolTankHealth
            ) {
                out[0] = u64::from(f32::NAN.to_bits()); // unknown, not a destroyed part
            } else if matches!(
                op,
                Op::CharacterRank | Op::GetAttributeRank | Op::GetPlayerIndex | Op::CharacterId
            ) {
                out[0] = u64::from(u32::MAX); // never mistake a failed call for rank or ID zero
            }
        }
        out
    }

    fn fitness_region(&self) -> Option<super::training::Region> {
        super::training::Region::current()
    }

    fn fitness_stat(&self, id: [u32; 4], set: Option<i32>) -> Option<i32> {
        // Only the three CurrentLevel integer stats. Do not assume an
        // unloaded stat is zero. The SDK's pointer parameters live for
        // the synchronous native call only; reserve two aligned cells.
        if !super::training::known_stat(id) || set.is_some_and(|n| !(0..=4).contains(&n)) {
            return None;
        }
        #[repr(align(16))]
        struct Aligned<T>(T);
        let key = Aligned(id);
        let mut args = Args::default();
        args.push(key.0.as_ptr() as u64);
        if self.invoke(Op::StatIdValid, &args)[0] as u32 == 0 {
            return None;
        }
        if let Some(n) = set {
            args.push(n as u64);
            if self.invoke(Op::StatIdSetInt, &args)[0] as u32 == 0 {
                return None;
            }
            return self.fitness_stat(id, None);
        }
        let mut value = Aligned([-1i64; 2]);
        args.push(value.0.as_mut_ptr() as u64);
        (self.invoke(Op::StatIdGetInt, &args)[0] as u32 != 0).then_some(value.0[0] as i32)
    }

    fn peds(&self, dst: &mut [Entity]) -> usize {
        let cap = dst.len().min(i32::MAX as usize) as i32;
        // SDK returns the total, not the number written. -1 means unavailable.
        unsafe { (self.0.worldGetAll)(0, dst.as_mut_ptr(), cap) }.clamp(0, cap) as usize
    }

    fn spawn(&self, key: u64, pos: Point, heading: f32) -> bool {
        let mut created = Entity::default();
        unsafe { (self.0.spawnVehicle)(key, pos, heading, &mut created) != 0 && created.valid() }
    }

    fn give(&self, player: Entity, key: u32) -> bool {
        unsafe { (self.0.giveWeapon)(player, key) != 0 }
    }

    fn cash(&self) -> bool {
        unsafe { (self.0.addStoryCash)() != 0 }
    }

    fn ground(&self, mut point: Point) -> Option<f32> {
        // SDK output vectors must be aligned to sixteen bytes even for the
        // scalar height. Both buffers remain alive through the synchronous call.
        #[repr(align(16))]
        struct Output([f32; 4]);
        let mut height = Output([f32::NAN; 4]);
        let mut normal = Output([0.0; 4]);
        point.z = 1000.0;
        let mut args = Args::with_point(point);
        args.push(height.0.as_mut_ptr() as u64);
        args.push(normal.0.as_mut_ptr() as u64);
        let ok = self.invoke(Op::Ground, &args)[0] as u32 != 0;
        (ok && height.0[0].is_finite()).then_some(height.0[0])
    }
}

extern "C" fn script() {
    let (Some(api), Some(link)) = (API.get(), super::BRIDGE.get()) else {
        return;
    };
    let g = Fiber(api);
    let mut engine = Engine::default();
    let mut support = g.capabilities();
    if let Some(s) = support {
        link.setup(Mode::Loading, s);
    } else {
        link.setup(Mode::Unavailable, Support::default());
    }
    loop {
        if let Some(s) = support {
            // A plugin panic must not cross the C callback boundary.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let live =
                    !crate::mousehook::is_menu_or_paused() && !crate::mousehook::is_map_active();
                engine.tick(
                    &g,
                    link,
                    s,
                    live,
                    crate::settings::is_open(),
                    Instant::now(),
                );
            }));
            if result.is_err() {
                tracing::error!("story: script stopped; disabling tools");
                support = None;
                link.setup(Mode::Unavailable, Support::default());
            }
        }
        // SAFETY: this is a script fiber; no menu/input lock crosses a wait.
        unsafe {
            (api.scriptWait)(if support.is_some() { 0 } else { 1000 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::story_file;

    #[test]
    fn story_directory_accepts_the_second_boot_and_numeric_rotations() {
        for name in [
            "ViceHook.dll",
            "ViceHook.ini",
            "LICENSE",
            "NOTICE.md",
            "ViceHook.log",
            "ViceHook-crash.txt",
            "ViceConsole.log",
            "ViceTrace.log",
            "ViceHook.log.1",
            "ViceConsole.log.20",
            "VICETRACE.LOG.3",
        ] {
            assert!(story_file(name), "{name}");
        }
    }

    #[test]
    fn story_directory_rejects_extra_modules_and_disguised_suffixes() {
        for name in [
            "plugin.asi",
            "OTHER.DLL",
            "ViceHook.log.asi",
            "ViceHook.log.1.dll",
            "ViceHook.log.",
            "ViceHook.log.old",
            "ViceHook.log.1.2",
            "ViceConsole.ini",
            "ViceConsole.dll",
            "ViceConsole.log.exe",
            "ViceTrace.log.0.asi",
            "ViceHook.dll.1",
            "ViceHook.ini.1",
            "LICENSE.1",
            "NOTICE.md.asi",
            "Other.log",
            "ViceHookExtra.log",
            "ViceHook.log.٣",
            "scripts",
            "",
        ] {
            assert!(!story_file(name), "{name}");
        }
    }
}
