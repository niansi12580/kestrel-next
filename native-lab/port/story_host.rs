#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Value,
    ValueEdit,
    Switch(bool),
    BadgeNow,
    BadgeLater,
    BadgeFixed,
    Fixed,
    Later,
    Now,
}

static IMAGE: OnceLock<usize> = OnceLock::new();

fn main_image() -> Option<usize> {
    IMAGE.get().copied().filter(|v| *v != 0)
}
#[cfg(test)]
pub(crate) fn count_for_test() -> usize {
    Tool::ALL.len()
}

pub(crate) fn preflight(data: &Path) -> Result<(), String> {
    let vr = crate::kn_vr_requested();
    if requested() {
        if vr {
            return Err("VR cannot start story tools".into());
        }
        check(data, TITLE, crate::title::BUILD, vr)?;
    }
    tracing::info!(
        "KN_NATIVE_STORY build=deck9 requested={} vr={vr} rows={} sdk_loaded=false title_started=false",
        requested(),
        catalog::Tool::ALL.len()
    );
    Ok(())
}

pub(crate) fn begin(data: &Path, base: usize) -> Option<PathBuf> {
    if !requested() || crate::kn_vr_requested() {
        return None;
    }
    match prepare(data, TITLE, crate::title::BUILD, false) {
        Ok(Some(dir)) => {
            let _ = IMAGE.set(base);
            darner_input::kn_register(darner_input::KnAim {
                enabled: aim_enabled,
                poll: poll_aim,
                turn: camera_turn,
            });
            Some(dir)
        }
        Ok(None) => None,
        Err(why) => {
            tracing::warn!("KN_NATIVE_STORY unavailable: {why}");
            None
        }
    }
}
