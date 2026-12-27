"""Kestrel-Next Native Lab, GPL-3.0-or-later; build-time overlay for Darner v2026.12.26.01.
Takes a verified *source* zip and a new, private build directory. Does not download,
run or package the title. Overlay inputs and upstream bytes stay separately attributable.
"""
from pathlib import Path, PurePosixPath
import argparse, hashlib, json, os, zlib, zipfile

HERE = Path(__file__).resolve().parent
PIN = "dfd050240dc9271c846865db71269375d1160a9e9580cdf9624ddee84dce55ee"
REF = "152ae6a23800b91e039241df7e32b7eddcfc1a79"
LIB = "native/crates/darner-pc/src/"
HASH = lambda b: hashlib.sha256(b).hexdigest()


def prepare(archive, root, *, menu_test=False, parity=False, windows_release=False):
    if HASH(archive.read_bytes()) != PIN:
        raise ValueError("Wrong source archive, expected Darner tag v2026.12.26.01")
    if root.absolute() != root.resolve() or root.name != "upstream":
        raise ValueError("Use an isolated build folder named upstream")
    src = {}
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            if info.is_dir():
                continue
            outer, name = info.filename.split("/", 1)
            p = PurePosixPath(name)
            if (outer != "darner" or not name or name != str(p) or ".." in p.parts or p.is_absolute()
                    or "\\" in name or ":" in name or info.file_size > 8 << 20):
                raise ValueError("Unexpected upstream path")
            if p.parts[0] not in ("native", "crates", "shaders", "locales", "apps", "Cargo.toml", "Cargo.lock",
                                  "NOTICE.md", "LICENSE", "README.md", "THIRD-PARTY-NOTICES.md", "CREDITS.md",
                                  "rust-toolchain.toml", ".darner-root"):
                continue
            if name.startswith(("apps/darner/scripts/", "native/.cargo/")):
                continue
            src[name] = z.read(info)
    prev = root.parent / "overlay-manifest.json"
    known = {}
    if prev.is_file():
        last=json.loads(prev.read_bytes())
        if last.get("source")!=PIN or last.get("revision")!=REF:
            raise ValueError("Build root belongs to another upstream revision")
        known={**last.get("inactive",{}), **last["changes"]}
    result = dict(src)

    def change(file, old, new):
        key = LIB + file
        data = result[key].decode()
        if data.count(old) != 1:
            raise ValueError(f"{file}: anchor does not match pinned source: {old[:55]}")
        result[key] = data.replace(old, new, 1).encode()

    def add(file, text):
        result[LIB+file] += ("\n"+text+"\n").encode()

    for name in ("kn_meter", "kn_preflight"):
        key = name + ".rs"
        result[LIB+"render/"+key] = (HERE/key).read_bytes()
    change("render/mod.rs", "pub mod frames;", "pub mod frames;\nmod kn_meter;\npub(crate) mod kn_preflight;")
    add("render/submit.rs", """impl Submission {
    pub(super) fn kn_stats(&self) -> super::kn_meter::Queued {
        let c = &self.counts;
        super::kn_meter::Queued {
            calls: c.calls.each_ref().map(|n| n.load(Relaxed)),
            lists: c.ran.each_ref().map(|n| n.load(Relaxed)),
            elapsed_us: c.microseconds.load(Relaxed),
            signals: c.signals.load(Relaxed),
        }
    }
}""")
    add("render/hooks.rs", """pub(super) fn kn_queues() -> super::kn_meter::Queued {
    STATE.get().map(|s| s.lists.kn_stats()).unwrap_or_default()
}""")
    f = "render/frames.rs"
    change(f,"pub(super) fn given(generated: bool) {","pub(super) fn given(generated: bool) {\n    super::kn_meter::picture(generated);")
    change(f,"    meanwhile: Meanwhile,\n}", "    meanwhile: Meanwhile,\n    kn: super::kn_meter::Window,\n}")
    change(f,"meanwhile: Meanwhile::default() }", "meanwhile: Meanwhile::default(), kn: Default::default() }")
    change(f,"*self = Rate { slow, meanwhile, ..Rate::from(", "let kn = std::mem::take(&mut self.kn);\n        *self = Rate { slow, meanwhile, kn, ..Rate::from(")
    change(f,"let (past, slow, felt) = {","let (past, slow, felt, kn) = {")
    change(f,"        (past, slow, felt)\n    };","""        (past, slow, felt, rate.kn.push(took))
    };
    if let Some(kn) = kn {
        let state = super::figures::made([0,0]);
        let (up, size) = state.upscaler.unwrap_or(("off",state.output));
        tracing::info!("{kn} rt={} output={}x{} render={}x{} up={up}", state.rays, state.output[0], state.output[1], size[0], size[1]);
    }""")
    # The lab never removes the machine's driver files, adjusts a driver profile, imports mods or goes online.
    change("render/driver.rs", "pub(super) fn forget(names: &[String]) -> u64 {", """pub(super) fn forget(names: &[String]) -> u64 {
    if std::env::var_os("KN_NATIVE_LAB").is_some() {return 0;}""")
    change("render/prepare.rs","work(pipelines, &pack, &known(places), drawn, threads, ByGame::handed())",
           "work_in(pipelines, &pack, &known(places), drawn, threads, ByGame::handed(), Some(places))")
    sig="fn work(pipelines: Pipelines, pack: &Pack, lists: &[PathBuf], drawn: Vec<Wanted>, threads: usize, game: Option<ByGame>) -> Result<(), String> {"
    change("render/prepare.rs",sig,"#[cfg(test)]\n"+sig+"""
    work_in(pipelines, pack, lists, drawn, threads, game, None)
}

"""+sig.replace("fn work(", "fn work_in(").replace("game: Option<ByGame>", "game: Option<ByGame>, context: Option<&Places>"))
    add("render/prepare.rs", """pub(super) fn kn_ready(places: &Places, folder: &Path, program: &Path, head: &[u8]) -> bool {
    Ready::new(folder, program, head, &depends(places)).is()
}""")
    # Complete standalone preparation at the same image path as subsequent play.
    # Only a complete, successful walk can issue a ready receipt.
    change("render/prepare.rs","    if let Some(game) = &game {\n        game.sheet.write(&files);", """    if game.is_none() && std::env::var("KN_NATIVE_LAB").as_deref() == Ok("prepare") {
        if !whole { return Err("KN: incomplete pipeline preparation; restart to continue".into()); }
        let places = context.ok_or("KN: missing compile context")?;
        let card = card::get().ok_or("KN: missing active adapter")?;
        let device = &card.device;
        let folder = folder(places).ok_or("KN: pipeline cache disabled")?;
        let head = compiled::card(device)?;
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let ready = Ready::new(&folder, &program, &head, &depends(places));
        ready.say(Place::among(&files).as_ref()).map_err(|e| e.to_string())?;
        tracing::info!("KN_NATIVE_PREPARED ready={} title_started=false", ready.is());
    }
    if let Some(game) = &game {
        game.sheet.write(&files);""")
    change("render/prepare.rs","    Ok((said(at), whole && has_list))","""    if std::env::var("KN_NATIVE_LAB").as_deref() == Ok("prepare") &&
        (!lock(&failed).is_empty() || never != 0 || pipelines.not_kept() != 0) {
        return Err(format!("KN: pipeline inventory did not pass: {}", said(at)));
    }
    Ok((said(at), whole && has_list))""")
    change("start.rs","    if let Some(mib) = asks_for_room(std::env::args().skip(1)) {","""    let mode = std::env::var("KN_NATIVE_LAB").unwrap_or_default();
    if !matches!(mode.as_str(), "check" | "prepare" | "play") {
        return Err("Start Kestrel Native with the lab launcher, not the generated image.".into());
    }
    if let Some(mib) = asks_for_room(std::env::args().skip(1)) {
        if !mode.is_empty() {return Err("System driver changes are disabled in the lab.".into());}""")
    change("start.rs","    if let Some(threads) = render::only_compiles() {","""    let root = at.program.parent().ok_or("No lab root")?;
    if !root.join(".kn-native-lab").is_file() || at.cache.data_dir != root.join("data") ||
        at.cache.cache_dir != root.join("cache") || places.programs != at.program.join("render.pack") {
        return Err("KN: data, cache and pack must belong to this isolated native profile".into());
    }
    if mode == "check" || mode == "prepare" {
        settings::of_the_card(&at.data.join("settings.ini"));
        render::card()?;
        render::kn_preflight::check(&places)?;
        if mode == "prepare" {
            let threads = render::only_compiles().filter(|n| (1..=12).contains(n)).ok_or("KN: no valid compiler thread count")?;
            render::compile_everything(&places, threads)?;
        }
        return Ok(None);
    }
    if let Some(threads) = render::only_compiles() {""")
    change("start.rs","    mods::load_mods();",'    if std::env::var_os("KN_NATIVE_LAB").is_none() { mods::load_mods(); } // No third-party plugins in the isolated lab.')
    change("start.rs","        update_check::start();",'        if std::env::var_os("KN_NATIVE_LAB").is_none() { update_check::start(); }')
    change("online/mod.rs","pub fn attach(settings: &Path) -> Result<(), String> {",
           'pub fn attach(settings: &Path) -> Result<(), String> {\n    if std::env::var_os("KN_NATIVE_LAB").is_some() { return Err("Offline Kestrel lab".to_owned()); }')
    # No UI for starting multiplayer in a single-player A/B build.
    key="panels/f1/look.rs"
    row=next(r for r in result[LIB+key].decode().splitlines() if "tabs.insert(after_trainer, Tab { name: ONLINE," in r)
    change(key, row, '    if std::env::var_os("KN_NATIVE_LAB").is_none() { '+row.strip()+" }")
    # Keep Darner's documented F10/F1 and F9/F3 aliases, changing the first F9 view only.
    key="panels/overlay/small.rs"
    add(key,(HERE/"kn_eagle.rs").read_text(encoding="utf-8"))
    change(key,"(PAD, None, Vec::new());","(PAD + 31.0, None, Vec::new());")
    change(key,"        laid.shade(strength, colours);","        laid.eagle();\n        laid.shade(strength, colours);")
    change(key,"[253, 116, 175]","[86, 232, 208]")
    change(key,"[213, 162, 212]","[193, 214, 227]")
    change("panels/overlay/mod.rs","""            let slow = numbers.slow.filter(|_| numbers.last.len() >= ENOUGH).map(|s| s[0]);
            Says::Little(Said::of(numbers.frame, slow, numbers.shown, look.detail))""",
            """            Says::Little(Said::kestrel(numbers.frame, numbers.shown))""")
    art=zlib.decompress((HERE.parent/"crates/kn-gpu/src/overlay/kestrel.rgba.z").read_bytes())
    assert len(art)==(144*120+432*48)*4
    result[LIB+"panels/overlay/kn-eagle.rgba"]=art[:144*120*4]
    result[LIB+"panels/f1/overlay/kn-eagle.rgba"]=art[:144*120*4]
    from design import adapt
    adapt(result,LIB,change,add)
    from hud import adapt as separate_hud
    separate_hud(change,add)
    from car import adapt as vehicle
    vehicle(result,LIB,change)
    from skin import adapt as skin
    skin(result,LIB,change,add,art)
    from kn_shade import adapt as shade
    shade(result,change,add)
    from latency import adapt as latency
    latency(result,LIB,change,add)
    if menu_test:
        add('panels/f1/look.rs', (HERE / 'kn_menu_test.rs').read_text(encoding='utf8'))
        add('panels/f1/look.rs', (HERE / 'kn_latency_menu_test.rs').read_text(encoding='utf8'))
        add('panels/f1/studio.rs', '''#[cfg(test)]
pub(super) fn kn_tools_preview(s:&mut State, page:usize) {
    // Synthetic identity: do not inspect the player's system or profiles.
    edit(s).gpu="GPU unknown".to_owned();
    if let Some(&p)=PAGES.get(page) {open(s,p)} else {leave(s)}
}''')
    if parity or windows_release:
        from port import migrate
        migrate.adapt(result, LIB, change, add, menu_test)
    if windows_release:
        from port import windows
        windows.adapt(result,change,add)
    changes={k:HASH(v)for k,v in result.items() if src.get(k)!=v}
    for k,v in result.items():
        path=root/k
        if path.resolve()!=path or not path.is_relative_to(root): raise ValueError(k)
        if path.exists():
            if path.stat().st_nlink!=1:raise ValueError(k)
            current=path.read_bytes()
            if current==v:continue
            if current!=src.get(k) and HASH(current)!=known.get(k):raise ValueError("Unexpected local edit: "+k)
        path.parent.mkdir(exist_ok=True,parents=True)
        path.write_bytes(v)
    if prev.is_symlink() or prev.resolve()!=prev or (prev.exists() and prev.stat().st_nlink!=1):raise ValueError(prev)
    # A test-only file may disappear from the module tree on the shipping
    # pass. Keep its previous hash, not its contents, so a later test build
    # can refresh that file while still rejecting unexpected local edits.
    inactive={k:h for k,h in known.items() if k not in result}
    record=dict(revision=REF,source=PIN,changes=changes)
    if inactive:
        record["inactive"]=inactive
    prev.write_text(json.dumps(record,indent=2)+"\n",encoding="utf8")
    print("Overlay:",len(changes),"local changes on top of",REF)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("archive",type=Path)
    p.add_argument("root",type=Path)
    p.add_argument('--menu-test', action='store_true', help='Include the opt-in F10 interaction fixture in a test build')
    p.add_argument('--parity', action='store_true', help='Build the Native desktop story and OpenXR ports in their own test root')
    p.add_argument('--windows-release', action='store_true', help='Portable Windows frontend, including story tools and OpenXR')
    args=p.parse_args()
    prepare(args.archive,args.root.absolute(),menu_test=args.menu_test,parity=args.parity,windows_release=args.windows_release)
