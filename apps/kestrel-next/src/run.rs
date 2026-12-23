use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    vr: bool,
    console: Console,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: &[String],
) -> Result<()> {
    use std::sync::Arc;
    use kn_hle::{HleResolver, HostPolicy};
    use kn_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    if vr {
        // SAFETY: set at the very beginning of `run()` before any GPU/HLE initialization runs.
        unsafe {
            std::env::set_var("KN_VR", "1");
        }
    }

    // A title that relaunched itself: the old process must be gone first.
    kn_hle::modules::lifecycle::wait_for_previous();
    let cfg = kn_core::Config::load()?;
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let prepared = kn_loader::prepare(&original)?;
    let hash = prepared.original_hash.to_hex();
    let build = kn_game::identify(&hash);
    match build {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    let images = cfg.cache_subdir("images")?;
    kn_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    // Our replacement shaders, before the title starts.
    kn_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    // DirectStorage's decoded results, beside the translations.
    kn_hle::modules::dstorage::use_cache(cfg.cache_subdir("dstorage")?);
    let image = kn_loader::load(&prepared, &images)?;
    // The title's watchdog is fed while a draw or dispatch waits for its
    // pipeline (`kn_gpu::pipeline`, "wait for every pipeline").
    if let Some(heartbeat) = kn_loader::watchdog_heartbeat(image.base(), &prepared.original_hash) {
        kn_hle::modules::d3d12x::feed_watchdog_at(heartbeat);
    }
    quiet_title_watchdog(image.base(), &prepared.original_hash);
    // The program is mapped from the copy `load` wrote: the file's bytes
    // and their patched copy are not read again, and were held for the
    // whole run (two blocks of 114.7 MB each for the title, in
    // physical memory: one run's memory map).
    drop(prepared);
    drop(original);
    kn_hle::runtime::set_main_image(image.base());
    kn_hle::runtime::set_image_path(image.base(), exe);
    kn_hle::modules::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    // A missing manifest leaves id 0 and no storage quota.
    let manifest =
        std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = kn_hle::runtime::Title::from_manifest(&manifest);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    kn_hle::modules::files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    kn_hle::modules::files::mount_at('T', &temp);
    kn_hle::runtime::set_title(kn_hle::runtime::Title { storage, ..title });
    kn_hle::console::set(match console {
        Console::SeriesX => kn_hle::console::Console::SeriesX,
        Console::SeriesS => kn_hle::console::Console::SeriesS,
    });
    println!("console        {}", kn_hle::console::current().name());
    kn_hle::cardmem::ask(card_budget.map(|mb| mb << 20));
    let dlls = kn_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        kn_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    // Change only this executable's video scheduling, never the DLLs'
    // own imports or another game's dynamically loaded modules.
    let video = crate::video::VideoImports::new(&with_dlls, &image, &dlls, vr || kn_gpu::vr::enabled());
    show(&exe_name, image.bind_imports(&video, policy)?);
    if kn_recomp::Config::from_env().any() {
        kn_recomp::verify_prologues(image.base(), image.info().size_of_image as usize);
    }
    if !execute {
        kn_hle::story::check(&cfg.data_dir, kn_hle::runtime::title().id, &hash, vr)
            .map_err(anyhow::Error::msg)?;
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    // Reserve a virtual-only cushion below 4 GiB before the host D3D12 device
    // (e.g. AMD `amdxc64.dll`) is created, so the title's 32-bit descriptor
    // heap reservation always fits.
    kn_hle::modules::xmem::reserve_low4g_cushion();
    // Which processors title threads run on, before anything starts one.
    kn_hle::modules::placement::start();
    // An optional integration must not prevent normal gameplay on another
    // build, a redirected profile or a machine with a missing component.
    let story = kn_hle::story::prepare(&cfg.data_dir, kn_hle::runtime::title().id, &hash, vr)
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "story: disabled; continuing normal play");
            None
        });
    // The settings file before the hooks that read it.
    kn_hle::settings::load(kn_hle::runtime::title().settings_file());
    if let Some(res) = kn_hle::settings::requested_resolution() {
        crate::hooks::ui_pool_for_resolution(
            &hash,
            image.base(),
            matches!(console, Console::SeriesS),
            res,
        );
    }
    // Native PlayStation button prompts (Cross / Circle / Square / Triangle / L1-R2 / Touchpad)
    // and PC Keyboard key-cap prompts:
    //   KN_PROMPTS=auto (default): live-switches between KB+M, Xbox, and PlayStation by last input
    //   KN_PROMPTS=playstation|ps|dualsense: force PlayStation prompts
    //   KN_PROMPTS=keys|keycaps|keyboard|kb: force PC keyboard key-cap prompts
    //   KN_PROMPTS=xbox: keep stock Xbox prompts
    {
        use kn_game::prompts::{Style, hook::Mode};
        let prompts_env = kn_core::env_var("PROMPTS").ok();
        let env_lc = prompts_env.as_deref().map(|s| s.trim().to_ascii_lowercase());
        let mode = match env_lc.as_deref() {
            Some("xbox") => None,
            Some("playstation" | "ps" | "dualsense") => Some(Mode::Fixed(Style::PlayStation)),
            Some("keys" | "keycaps" | "keyboard" | "kb") => Some(Mode::Fixed(Style::KeyCaps)),
            _ => Some(Mode::Dynamic(auto_prompt_style())),
        };
        if let Some(mode) = mode {
            if matches!(mode, Mode::Dynamic(_) | Mode::Fixed(Style::KeyCaps)) {
                kn_game::prompts::use_printed_letters(
                    kn_hle::modules::gameinput::mnk::printed_letters(),
                );
                if let Some(keys) = kn_hle::modules::gameinput::mnk::prompt_keys() {
                    kn_game::prompts::use_bound_keys(keys);
                    kn_game::prompts::use_driver_horn_keys(
                        &kn_hle::modules::gameinput::mnk::driver_horn_keys(),
                    );
                }
            }
            let label = match mode {
                Mode::Dynamic(_) => "auto (live)",
                Mode::Fixed(Style::PlayStation) => "PlayStation symbols",
                Mode::Fixed(Style::KeyCaps) => "Keyboard key caps",
                Mode::Fixed(Style::Xbox) => "Xbox",
            };
            if let Some(b) = build {
                match unsafe { kn_game::prompts::hook::install(&image, b.key_prompts, mode) } {
                    Ok(()) => println!("prompts        {label}: hook placed"),
                    Err(refused) => println!("prompts        {label}: {refused}"),
                }
            }
        }
        kn_hle::modules::gameinput::install_dualsense_triggers();
    }
    kn_loader::report_crashes();
    kn_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    kn_hle::modules::kernel::report_host_aborts();
    kn_hle::runtime::use_console_timers();
    // Every thread's stack when the title stops for good (the stall observer).
    kn_hle::modules::d3d12x::stacks_at_stall(kn_loader::dump_stacks);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    // Before any hook: it aims the title's instructions at moved arrays, and a detour's copy of some would not follow.
    crate::subrender::recording_threads(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::hooks::fence_wait(&hash, image.base());
    crate::hooks::audio_mix_unlock(&hash, image.base());
    crate::hooks::capacities(&hash, image.base());
    crate::hooks::range_allocator(&hash, image.base());
    crate::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    dlss(&hash, &image)?;
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    crate::hooks::settings(&hash, image.base());
    crate::display_menu::install(&hash, image.base());
    crate::hooks::lod_scale(&hash, image.base());
    crate::hooks::first_person(&hash, image.base());
    crate::hooks::population(&hash, image.base());
    // The gameplay camera's field of view (F10), before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { kn_hle::fov::install(&hash, image.base()) };
    // The vignette switch (F10), before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { kn_hle::screenfx::install(&hash, image.base()) };
    crate::hooks::turn_limit(&hash, image.base());
    crate::hooks::rain_height_range(&hash, image.base());
    crate::hooks::weather_progression_unlock(&hash, image.base());
    crate::copyback::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    #[cfg(feature = "diagnostics")]
    crate::hooks::mip_counts(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::heap_events::heap_events(&hash, image.base());
    // Mouse and keyboard (`KN_MNK=1`): the mouse camera hook, before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { kn_hle::mousehook::install(image.base()) };
    if let Some(dir) = story
        && let Err(error) = kn_hle::story::start(&dir)
    {
        tracing::warn!(%error, "story: SDK unavailable; continuing without tools");
    }
    if let Some(tables) = build.and_then(|b| b.wheel_tables) {
        kn_hle::modules::gameinput::mnk::configure_wheel(image.base(), tables);
    }
    fn apply_adaptive_lod(scale: f32) {
        kn_hle::settings::set_adaptive_lod_dist_scale(scale);
        kn_recomp::lod::set_adaptive_dist_scale(scale);
    }
    kn_hle::modules::d3d12x::set_adaptive_lod_sink(apply_adaptive_lod);
    if kn_recomp::Config::from_env().any() {
        // SAFETY: the mapped title image after all Kestrel-Next hooks are placed; no title thread runs yet.
        let _ = unsafe {
            kn_recomp::apply_safe(image.base(), image.info().size_of_image as usize)
        };
    }
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    kn_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe { Arc::new(image).spawn_main(dlls, kn_hle::modules::placement::title_thread)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    println!("title exited with {code}");
    Ok(())
}

/// The title's calls into the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`) go to `kn_gpu::bvh`, which answers the prebuild with the host's
/// sizes and the build, rehydrate and copy calls with host structures alone (the prebuild with
/// the DLL's own when the host has no ray tracing), and the title's structure memory is the
/// layer's buffers (`crate::hooks::bvh_memory`). Only if all four imports are there and both
/// memory functions are detoured; else no import is touched (a detour placed runs the function
/// as it was), and nothing builds the title's structures.
fn bvh_builder(image: &kn_loader::LoadedImage, hash: &str) -> Result<()> {
    use kn_hle::bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    // All four first: one missing, or bound to nothing (the prebuild's is called without host
    // ray tracing), leaves every slot as it was.
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

/// Unless `KN_UPSCALER=off`: the title's FidelityFX upscaler is answered
/// by DLSS or FSR (`kn_gpu::dlss`, `kn_gpu::fsr`): the four
/// FidelityFX imports go to the layer and the title's upscaler pick is
/// detoured to the FidelityFX path. Everything is checked first (the build's
/// hooks, the imports, NGX and AMD's runtime on the host device); each of
/// the two missing is said, and with neither the title is left as it is.
fn dlss(hash: &str, image: &kn_loader::LoadedImage) -> Result<()> {
    use kn_hle::dlss;
    if !dlss::wanted() {
        return Ok(());
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
    };
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let Some(mode) = kn_game::hooks::hooks(hash).and_then(|h| h.upscaler_mode) else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }
    // Each upscaler readied by itself: one missing leaves the other.
    let mut ready = false;
    for (upscaler, name, prepared) in [(dlss::DLSS, "DLSS", dlss::prepare()), (dlss::FSR, "FSR", kn_hle::fsr::prepare())] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        not_used("neither DLSS nor FSR is there");
        return Ok(());
    }
    // The imports first: only the FidelityFX path calls them, and it is not
    // taken until the pick is detoured. The console's FidelityFX code is
    // never called.
    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (KN_UPSCALER)");
    }
    if crate::hooks::upscaler_mode(image.base(), &mode) {
        // Frame generation goes by the upscaler dispatch's inputs.
        crate::hooks::camera_source(hash, image.base());
        // Each generator's answer: NGX's where DLSS's prepare made it
        // ready, AMD's where its runtime loads (`kn_hle::ffx::prepare`).
        for line in kn_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
    }
    Ok(())
}

/// The debugging aids (README): scheduled stack dumps.
#[cfg(feature = "diagnostics")]
fn diagnostics() {
    kn_loader::dump_stacks_on_schedule();
    kn_hle::modules::audio::timing_probe();
}

/// DLLs the host or our runtime provide are never taken from the title.
fn title_dll(host: &kn_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !kn_hle::registry().iter().any(|m| m.serves(dll))
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
struct LateDlls {
    host: kn_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: kn_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, kn_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, kn_loader::BindReport),
    ) -> Result<Option<usize>> {
        use kn_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = kn_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = kn_hle::HleResolver::new(self.host.clone());
                let old = kn_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = kn_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}

/// `KN_TITLE_WATCHDOG=0`: the title's watchdog is told to quit. It ends
/// the process when its heartbeat has not changed for 30 one-second ticks,
/// by writing to address 0 (`+0x23cf683`, which reads as a crash); the layer
/// feeds the heartbeat while a draw waits for its pipeline, but a stall
/// elsewhere (stream-in, a long driver call) still trips it, ending at
/// `+0x23cf683` after 30 s with frames stopped first. The flag is
/// set again every half second, as the title may clear it while it starts.
/// Off by default: with it a real hang stays a hang instead of ending.
fn quiet_title_watchdog(base: usize, hash: &blake3::Hash) {
    if !kn_core::env_var("TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    let Some(flag) = kn_loader::watchdog_quit_flag(base, hash) else {
        eprintln!("KN_TITLE_WATCHDOG=0: the title's watchdog is not where it is in 1.0.2.1; left alone");
        return;
    };
    eprintln!("KN_TITLE_WATCHDOG=0: the title's 30 s watchdog is told to quit");
    let started = std::thread::Builder::new().name("kn-watchdog-off".to_owned()).spawn(move || loop {
        // SAFETY: a byte of the image's writable data (the flag the
        // watchdog reads), found by `watchdog_quit_flag`.
        let byte = unsafe { &*(flag as *const std::sync::atomic::AtomicU8) };
        byte.fetch_or(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
    if let Err(error) = started {
        eprintln!("KN_TITLE_WATCHDOG=0: the title's watchdog could not be told to quit: {error}");
    }
}

fn pick_auto_prompt_style(
    mode: kn_hle::modules::gameinput::mouse::ControlsMode,
    mnk_setting_on: bool,
    ps_pad: impl FnOnce() -> bool,
    vr_pad: impl FnOnce() -> bool,
) -> kn_game::prompts::Style {
    use kn_game::prompts::Style;
    use kn_hle::modules::gameinput::mouse::ControlsMode;

    match mode {
        ControlsMode::Mnk => Style::KeyCaps,
        ControlsMode::Pad => {
            if ps_pad() {
                Style::PlayStation
            } else {
                Style::Xbox
            }
        }
        ControlsMode::Auto => {
            if ps_pad() {
                Style::PlayStation
            } else if vr_pad() {
                Style::Xbox
            } else if mnk_setting_on || mode != ControlsMode::Pad {
                Style::KeyCaps
            } else {
                Style::Xbox
            }
        }
    }
}

/// The initial prompt style `KN_PROMPTS=auto` picks at start: key caps when
/// mouse & keyboard is explicitly asked for (`KN_CONTROLS=mnk`) or no controller
/// is active, PlayStation symbols for a DualSense/DS4, else Xbox prompts. The
/// VR headset's controllers (`KN_VR_CONTROLLERS`) act as an Xbox gamepad.
fn auto_prompt_style() -> kn_game::prompts::Style {
    use kn_hle::modules::gameinput::{self, mouse::ControlsMode};
    let mode = gameinput::mouse::controls_mode();
    let style = pick_auto_prompt_style(
        mode,
        gameinput::mnk::enabled(),
        gameinput::playstation_pad_present,
        kn_hle::vr::pad::wanted,
    );
    tracing::info!(
        controls = match mode {
            ControlsMode::Mnk => "mnk",
            ControlsMode::Pad => "pad",
            ControlsMode::Auto => "auto",
        },
        ?style,
        "prompts: initial auto prompt style"
    );
    style
}

#[cfg(test)]
mod prompt_style_tests {
    use kn_game::prompts::Style;
    use kn_hle::modules::gameinput::mouse::ControlsMode;

    use super::pick_auto_prompt_style;

    #[test]
    fn vr_controllers_select_xbox_prompts_unless_mnk_is_forced_or_ps_pad_present() {
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Auto, false, || false, || true),
            Style::Xbox
        );
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Auto, true, || false, || true),
            Style::Xbox
        );
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Auto, false, || true, || true),
            Style::PlayStation
        );
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Mnk, false, || false, || true),
            Style::KeyCaps
        );
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Auto, false, || false, || false),
            Style::KeyCaps
        );
        assert_eq!(
            pick_auto_prompt_style(ControlsMode::Pad, false, || false, || false),
            Style::Xbox
        );
    }
}
