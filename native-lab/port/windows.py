"""Portable v0.40.0 entry points. Kept separate from the two local lab profiles."""
from .migrate import PC, ROOT, HERE, read, edit

APP = "native/apps/game/"


def repeatable_build(out):
    # These three Cargo path dependencies live *outside* the nested Native
    # workspace. Cargo salts their crate IDs with the absolute directory.
    # Keep the pinned sources and MIT notices, but give them workspace-local
    # names in the disposable build tree. No new runtime dependencies.
    manifest = out["native/Cargo.toml"].decode()
    for dep in ("darner-mp", "darner-mp-relay", "darner-coop"):
        key = f"crates/{dep}/"
        if dep != "darner-mp-relay":
            manifest = edit(manifest, f'path = "../crates/{dep}"',
                            f'path = "crates/{dep}"')
        for name, data in list(out.items()):
            if not name.startswith(key):
                continue
            if "native/" + name in out:
                raise ValueError("Upstream already vendored " + name)
            if name == key + "Cargo.toml":
                # Do not pull the other workspace's test-only tempfile crate
                # into the locked Native release graph.
                data = data.split(b"[dev-dependencies]")[0].rstrip() + b"\n"
            out["native/" + name] = data
    out["native/Cargo.toml"] = manifest.encode()
    # The renderer embeds a separate DLL produced by a nested rustc call.
    # It does not inherit Cargo's linker flags.
    name = "native/crates/darner-pc/build.rs"
    out[name] = edit(out[name].decode(), '.args(["-C", "link-arg=/DEBUG:NONE"])',
                     '.args(["-C", "link-arg=/DEBUG:NONE", "-C", "link-arg=/Brepro"])').encode()


def adapt(out, change, add):
    repeatable_build(out)
    from . import kbm
    kbm.adapt(out,change,add)
    # The development build knows its own workspace. Installed programs
    # instead check both source markers on *all* destination ancestors,
    # including the resolved build root. Don't embed a developer path.
    key="native/crates/darner-core/src/policy.rs"
    policy=out[key].decode()
    policy=edit(policy,"fn compiled_workspace_root() -> PathBuf {",
                "#[cfg(test)]\nfn compiled_workspace_root() -> PathBuf {")
    policy=edit(policy,"    if let Ok(root) = std::fs::canonicalize(compiled_workspace_root())",
                "    #[cfg(test)]\n    if let Ok(root) = std::fs::canonicalize(compiled_workspace_root())")
    policy=edit(policy,"if ancestor.join(ROOT_MARKER).is_file() {",
                'if ancestor.join(ROOT_MARKER).is_file() || ancestor.join(".kestrel-next-root").is_file() {')
    out[key]=policy.encode()
    out[PC + "render/kn_boot.rs"] = read(HERE / "win_boot.rs").encode()
    change("render/mod.rs", "pub(crate) mod kn_preflight;",
           "pub(crate) mod kn_preflight;\npub mod kn_boot;")
    change("render/kn_preflight.rs", "fn inspect(pack:", "pub(super) fn inspect(pack:")
    # A portable launch is not an installer. Don't offer buttons which would
    # ask for elevation or run the upstream downloader in the user's folder.
    change("panels/f1/look.rs", "return Some(Item::Heap);",
           'return std::env::var_os("KN_NATIVE_LAB").is_none().then_some(Item::Heap);')
    change("panels/f1/extra.rs", "pub(super) fn set_heap(mb: u32) -> bool {",
           '''pub(super) fn set_heap(mb: u32) -> bool {
    if std::env::var_os("KN_NATIVE_LAB").is_some() { return false; }''')
    change("render/xess.rs", "fn fetcher() -> Option<PathBuf> {",
           '''fn fetcher() -> Option<PathBuf> {
    if std::env::var_os("KN_NATIVE_LAB").is_some() { return None; }''')
    # Same adapter order, feature test and AMD family map as actual startup.
    # No OpenXR calls, title execution or system profile writes in a probe.
    add("render/card.rs", """
pub(super) fn kn_probe() -> Result<(&'static str, u32, u32, u64), String> {
    let mut refused = Vec::new();
    for (card, desc) in in_turn()? {
        let kind = Radeon::of(desc.VendorId, desc.DeviceId);
        let Some(pack) = super::kn_preflight::target(desc.VendorId,kind) else {continue};
        let device = match device_of(&card) {
            Ok(dev) => dev,
            Err(err) => {refused.push(err);continue}
        };
        let mut needs = Can::of(&device, desc.VendorId).lacks();
        if rays_of(&device) < D3D12_RAYTRACING_TIER_1_1.0 {needs.push("DXR 1.1");}
        if needs.is_empty() {
            return Ok((pack,desc.VendorId,desc.DeviceId,desc.DedicatedVideoMemory as u64));
        }
        refused.push(format!("{} needs {}",name_of(&desc),needs.join(", ")));
    }
    Err(if refused.is_empty() {"Native needs a supported AMD or NVIDIA D3D12 adapter".into()}
        else {refused.join("; ")})
}""")
    change("render/card.rs",'''        if said.VendorId == driver_profile::NVIDIA {
            driver_profile::ask_for_room();
        }''','''        // Include the actual HMD adapter in this check. A different
        // shader ABI requires a new pack, never silently reuse this one.
        if let Ok(expected)=std::env::var("KN_NATIVE_PACK") {
            let actual=super::kn_preflight::target(said.VendorId,Radeon::of(said.VendorId,said.DeviceId));
            if actual!=Some(expected.as_str()) {
                refused.push(format!("{name}: incompatible with the selected {expected} pack"));
                continue;
            }
        }''')
    change("render/card.rs","        let lacks = can.lacks();",
           '''        let mut lacks = can.lacks();
        if std::env::var_os("KN_NATIVE_PACK").is_some() && rays_of(&device)<D3D12_RAYTRACING_TIER_1_1.0 {
            lacks.push("DXR 1.1");
        }''')
    # The renderer can change FG live. Allocate two UI planes at 4K so
    # switching it on never requires rewriting or locking the F10 profile.
    change("engine/budget.rs","        crate::kn_vr_requested() || kn_hud_requested(",
           """        crate::kn_vr_requested() || std::env::var_os("KN_NATIVE_PACK").is_some() || kn_hud_requested(""")
    # Kestrel desktop tools are optional. Declining them is not permission
    # to load the upstream trainer or multiplayer engine instead.
    for key in ("start.rs","panels/f1/look.rs"):
        name=PC+key
        data=out[name].decode()
        data=data.replace("!crate::story::requested() && !crate::kn_vr_requested()",
                          'std::env::var_os("KN_NATIVE_LAB").is_none() && !crate::story::requested() && !crate::kn_vr_requested()')
        out[name]=data.encode()
    for key,content in list(out.items()):
        if key.startswith(PC) and key.endswith(".rs"):
            for before,after in [
                (b"KN_NATIVE_LAB", b"KN_NATIVE_MODE"),
                (b"0.40.0-native.2", b"0.40.0"),
                (b"0.40.0-native.1", b"0.40.0"),
                (b".kn-native-lab", b".kn-native"),
                (b"No lab root", b"No portable root"),
                (b"the lab launcher", b"start-kestrel-next.cmd"),
                (b"disabled in the lab", b"disabled in this release"),
                (b"Offline Kestrel lab", b"Offline Kestrel-Next"),
            ]:
                content=content.replace(before,after)
            out[key]=content
    tool=APP+"src/main.rs"
    body=out[tool].decode()
    anchor='    let (what, exe, out, name) = match &arguments[..] {'
    body=edit(body,anchor,'''    let setup = match &arguments[..] {
        [op] if op=="adapter" => Some(darner_pc::render::kn_boot::adapter()),
        [op,exe] if op=="verify" => Some(check_build(Path::new(exe)).map(|_| {
            println!("KN_BUILD supported=true version=1.0.2.1 title_started=false");
        })),
        [op,pack,out,rest @ ..] if op=="inventory" && rest.len()<=1 => Some(
            darner_pc::render::kn_boot::inventory(
                Path::new(pack),Path::new(out),rest.first().map(Path::new))),
        _ => None,
    };
    if let Some(result)=setup {
        return match result {
            Ok(())=>ExitCode::SUCCESS,
            Err(why)=>{eprintln!("Kestrel-Next setup: {why}"); ExitCode::FAILURE},
        }
    }
'''+anchor)
    body=edit(body,'''    let bytes = std::fs::read(exe).map_err(|e| of(exe, e))?;
    let hash = blake3::hash(&bytes);
    if hash.to_hex().as_str() != title::BUILD {
        return Err(format!("{} is not the build of the game this is for (its BLAKE3 is {hash}, not {})", exe.display(), title::BUILD));
    }''','''    let (bytes, hash) = check_build(exe)?;''')
    out[tool]=(body+'''
fn check_build(exe: &Path) -> Result<(Vec<u8>, blake3::Hash), String> {
    let bytes = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let hash = blake3::hash(&bytes);
    if hash.to_hex().as_str() != title::BUILD {
        return Err("Native requires the supported 1.0.2.1 build. Check your own game folder.".into());
    }
    Ok((bytes, hash))
}

mod agility;
''').encode()
    out[APP+"src/agility.rs"]=read(ROOT/"apps/kestrel-next/src/agility.rs").encode()
    if APP+"build.rs" in out:
        raise ValueError("review Native build script")
    out[APP+"build.rs"]=b'''fn main() {
    println!("cargo:rustc-link-arg-bin=darner-native=/EXPORT:D3D12SDKVersion,DATA");
    println!("cargo:rustc-link-arg-bin=darner-native=/EXPORT:D3D12SDKPath,DATA");
}
'''
