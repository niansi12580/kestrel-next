#[test]
#[ignore = "isolated Radeon F9 state and raster test"]
fn kn_amd_f9_actual_not_requested() {
    use crate::render::{kn_latency as al, reflex};
    darner_core::i18n::initialize(None);
    crate::render::card().unwrap();
    assert!(al::available() && !al::active());
    let mut sample = facts();
    sample.reflex = None;
    sample.made.reflex = 0;
    sample.made.upscaler = Some(("FSR", [2224, 1248]));
    sample.made.output = [3840, 2160];
    sample.size = [3840, 2160];
    sample.specs.clear();
    sample.build = "Kestrel-Next 0.40.0-native.1";
    let look = Look::default();
    let mut overlay = Overlay::default();
    let mut last = None;
    for (n, should) in [(0, "WAITING"), (1, "ON"), (2, "OFF"), (3, "ON")] {
        al::request(n != 2);
        if n > 0 {
            reflex::a_tick(true);
        }
        let stats = sample.stats(&look);
        let rows = values(&stats.rows);
        assert!(!rows.iter().any(|(k, _)| k.contains("REFLEX")));
        let actual = rows.iter().find(|(k, _)| *k == "ANTI-LAG 2").unwrap().1;
        if n == 0 {
            assert!(matches!(actual, "WAITING" | "等待输入"));
        } else {
            assert_eq!(actual, should);
        }
        let pane = overlay
            .painted(Says::All(stats), Look::default(), [2560, 1440], 1., false)
            .unwrap();
        let pixels = pane
            .texels
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>();
        if let Some(prev) = last.as_ref() {
            assert!(
                prev != &pixels,
                "last image reused despite driver state change"
            );
        }
        if n == 1
            && let Some(out) = std::env::var_os("KN_LAB_PREVIEW_DIR")
        {
            std::fs::write(
                std::path::PathBuf::from(out)
                    .join(format!("al-panel-{}x{}.bgra", pane.size[0], pane.size[1])),
                &pixels,
            )
            .unwrap();
        }
        last = Some(pixels);
    }
    al::shutdown();
    println!("KN_AL2_PANEL actual=waiting,on,off,on redraw=true errors=0");
}
