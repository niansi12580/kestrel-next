"""Keep the game's interface in its own engine plane before FSR, including at 4K."""
from pathlib import Path

HERE = Path(__file__).resolve().parent


def adapt(change, add):
    budget = "engine/budget.rs"
    add(budget, (HERE / "kn_hud.rs").read_text(encoding="utf8"))
    sig = "fn bytes_for(width: u32, height: u32, ui: (u32, u32)) -> Option<u32> {"
    change(budget, sig, sig + """
    bytes_with_plane(width, height, ui, kn_plane((width, height)))
}

fn bytes_with_plane(width: u32, height: u32, ui: (u32, u32), separate: bool) -> Option<u32> {""")
    change(budget, "let interface = if (width, height) == INTERFACE { 0 } else { picture(ui) };",
           "let interface = if separate { picture(ui) } else { 0 };")
    change(budget, "    WIDE.store(ui != INTERFACE,", """    if (width, height) == INTERFACE && kn_hud() {
        tracing::info!("KN_NATIVE_HUD plan=separate scene={width}x{height} overlay={}x{} allocation_mib={} method=post_fg", ui.0, ui.1, bytes >> 20);
    }
    WIDE.store(ui != INTERFACE,""")
    settings = "settings/mod.rs"
    change(settings, "Target::HudScale => (width, height) == (3840, 2160),",
           "Target::HudScale => !engine::budget::kn_plane((width, height)),")
    change(settings, "    const OWN: usize = 0x638;", """    // SAFETY: same settings block. This must agree with the startup allocation.
    unsafe { kn_interface(block, output, engine::budget::kn_plane(output)) }
}

unsafe fn kn_interface(block: Block, output: (u32, u32), separate: bool) {
    const OWN: usize = 0x638;""")
    change(settings, "        if output == (3840, 2160) {", "        if !separate {")
    add(settings, """#[cfg(test)]
#[test]
fn kn_lab_4k_ui_keeps_its_own_pixels_without_changing_the_world() {
    let mut bytes = vec![0u8; BLOCK_SIZE];
    let b = Block(bytes.as_mut_ptr());
    // SAFETY: complete local test block, no game or user data.
    unsafe {
        for separate in [false, true, true, false] {
            kn_interface(b, (3840,2160), separate);
            assert_eq!(b.get(0x638,Kind::Bool), f64::from(u8::from(separate)));
            if separate {
                assert_eq!([b.get(0x63c,Kind::U32), b.get(0x640,Kind::U32)], [3840.0,2160.0]);
            }
        }
    }
    assert!(bytes[..0x638].iter().chain(&bytes[0x644..]).all(|v| *v == 0));
}""")
    key = "render/screen_generated.rs"
    # If no separate plane comes through, do not feed a baked-in map to optical flow.
    # The real picture still presents; the first frame after a change resets history.
    change(key, "        let reset = inputs.said.reset || earlier.is_none();", """        let split = crate::engine::budget::kn_hud() && of.size == [3840, 2160] && by == Generator::Fsr;
        let combined = split && of.over.is_none() && !crate::trainer::interface_hidden();
        if split {
            use std::sync::atomic::{AtomicU8, Ordering};
            static LAST: AtomicU8 = AtomicU8::new(0);
            let route = if combined { 1 } else if of.over.is_some() { 2 } else { 3 };
            if LAST.load(Ordering::Relaxed) != route && LAST.swap(route, Ordering::Relaxed) != route {
                tracing::info!("KN_NATIVE_HUD actual={} scene=3840x2160 ui={}x{}",
                    match route {1=>"combined_passthrough", 2=>"post_fg", _=>"hidden"},
                    of.over.map_or(0,|o|o.0.title.width as u32),of.over.map_or(0,|o|o.0.title.height));
            }
        }
        let reset = inputs.said.reset || earlier.is_none() || combined;""")
    change(key, "        g.earlier = Some(view);\n        if reset {",
           "        g.earlier = if combined { None } else { Some(view) };\n        if reset {")
    change("render/kn_preflight.rs", "    let ok = ready(places);","""    let ok = ready(places);
    tracing::info!("KN_NATIVE_HUD policy=split-uhd-v1 enabled={} title_started=false", crate::engine::budget::kn_hud());""")
