//! Reclaim only the LRU of *unused* mips on low-budget NVIDIA adapters.
//! Inspired by VODKA 0.7.0's target/24 retention limit; do not replace
//! Kestrel's existing live-headroom check, explicit cap or AMD policy.
use crate::cardmem::Figures;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Pressure(bool);

impl Pressure {
    pub(super) fn cap(&mut self, f: Figures, explicit: Option<u64>) -> u64 {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let enabled = kn_shader::emit::host_nvidia()
            && *ENABLED.get_or_init(|| {
                !crate::host::on_wine()
                    && !kn_core::env_var("KN_NVIDIA_CACHE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("legacy"))
            });
        let old = *self;
        let limit = self.limit(f, enabled, explicit);
        if *self != old {
            tracing::info!(
                compact = self.0,
                cap_mib = limit >> 20,
                budget_mib = f.budget >> 20,
                used_mib = f.used >> 20,
                "NVIDIA texture cache: unused mip retention"
            );
        }
        limit
    }

    fn limit(&mut self, f: Figures, enabled: bool, explicit: Option<u64>) -> u64 {
        let default = super::default_kept_cap_for_budget(f.budget);
        if !enabled || f.budget == 0 || f.budget > 9 << 30 || explicit.is_some() {
            self.0 = false;
            return explicit.unwrap_or(default);
        }
        let target = f.target();
        let room = target.saturating_sub(f.used);
        // Recover only after two streaming reserves are free. Giving up
        // one reserve must not cause the next frame to refill it.
        self.0 = room < f.reserve() * if self.0 { 2 } else { 1 };
        if self.0 {
            default.min((target / 24).clamp(128 << 20, 512 << 20))
        } else {
            default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figures(budget: u64, used: u64) -> Figures {
        Figures {
            budget: budget << 20,
            system: budget << 20,
            used: used << 20,
        }
    }

    #[test]
    fn low_budget_trims_cold_entries_only_under_pressure_and_recovers() {
        let mut pressure = Pressure::default();
        let ordinary = 512 << 20;
        let f = figures(7040, 6300);
        let reduced = f.target() / 24;
        assert_eq!(pressure.limit(figures(7040, 6000), true, None), ordinary);
        assert_eq!(pressure.limit(f, true, None), reduced);
        assert_eq!(pressure.limit(figures(7040, 6000), true, None), reduced);
        assert_eq!(pressure.limit(figures(7040, 5700), true, None), ordinary);
        assert_eq!(pressure.limit(figures(3000, 2940), true, None), 128 << 20);
        assert_eq!(pressure.limit(figures(0, 0), true, None), ordinary);
        // Even a pressure-adjusted ceiling cannot override the live target.
        assert_eq!(figures(7040, 7000).kept_limit(100 << 20, reduced), 0);
    }

    #[test]
    fn explicit_caps_other_vendors_and_large_cards_are_unchanged() {
        let mut p = Pressure(false);
        assert_eq!(p.limit(figures(7050, 7000), false, None), 512 << 20);
        assert_eq!(p.limit(figures(11500, 11250), true, None), 1536 << 20);
        assert_eq!(p.limit(figures(22000, 22000), true, None), 3072 << 20);
        for cap in [0, 64 << 20, 1024 << 20] {
            assert_eq!(p.limit(figures(7040, 6700), true, Some(cap)), cap);
        }
    }
}
