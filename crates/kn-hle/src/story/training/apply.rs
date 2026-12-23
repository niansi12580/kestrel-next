//! Synchronous, current-lead only. Never count a submitted write as
//! success: verify the primary record, available level stats and ranks.
use super::*;

fn ranks(g: &impl Game, actor: Actor) -> [i32; 4] {
    RANK.map(|attr| g.character_rank(actor.id, attr))
}

pub(super) fn snapshot(g: &impl Game, actor: Actor, serial: u64, data: Progress) -> Option<Snapshot> {
    let state = Snapshot {
        actor,
        serial,
        data,
        rank: ranks(g, actor),
    };
    state.valid().then_some(state)
}

/// The phone record is authoritative, but some saves have a stale or
/// unavailable secondary stat. Undo must preserve that distinction.
pub(super) type Stats = [Option<i32>; 3];

struct Tx {
    // Update only the ranks actually affected by this edit. Keep the
    // character's saved base and the active ped separate when verifying.
    before: Snapshot,
    after: Snapshot,
    stats: Stats,
    targets: Stats,
    touched_stat: [bool; 3],
    touched_rank: [bool; 4],
    missing: bool,
}

impl Tx {
    fn prepare(g: &impl Game, before: Snapshot, after: Snapshot, undo: Option<Stats>) -> Option<Self> {
        if !before.same_lead(after) || !before.valid() || !after.valid() {
            return None;
        }
        let actor = before.actor;
        let mut tx = Self {
            before,
            after,
            stats: [None; 3],
            targets: [None; 3],
            touched_stat: [false; 3],
            touched_rank: [false; 4],
            missing: false,
        };
        for i in 0..3 {
            if before.data.level[i] == after.data.level[i] {
                continue;
            }
            let old = g.fitness_stat(actor.lead.stat(i), None);
            if old.is_some_and(|n| !(0..=4).contains(&n)) {
                return None;
            }
            tx.targets[i] = match undo {
                Some(saved) => {
                    // Revert only the exact values we left. Never write
                    // a stat unavailable at the original checkpoint.
                    if old != saved[i].map(|_| i32::from(before.data.level[i]) - 1) {
                        return None;
                    }
                    saved[i]
                }
                None => old.map(|_| i32::from(after.data.level[i]) - 1),
            };
            tx.stats[i] = old;
            tx.missing |= old.is_none();
        }
        for (i, &k) in RANK.iter().enumerate() {
            if before.rank[i] != after.rank[i] {
                let live = g.get_attribute_rank(actor.player, k);
                // A temporary buff can mask a base rank. Do not freeze it
                // as the new base or undo an edit using the wrong value.
                if live != before.rank[i] {
                    tracing::warn!(
                        field = k,
                        base = before.rank[i],
                        live,
                        "training: rank differs on active lead"
                    );
                    return None;
                }
            }
        }
        Some(tx)
    }

    fn sync(&mut self, g: &impl Game) -> bool {
        let actor = self.before.actor;
        for i in 0..3 {
            let (Some(old), Some(desired)) = (self.stats[i], self.targets[i]) else {
                continue;
            };
            let key = actor.lead.stat(i);
            if old == desired {
                continue;
            }
            if g.fitness_stat(key, None) != Some(old) {
                return false;
            }
            self.touched_stat[i] = true;
            if g.fitness_stat(key, Some(desired)) != Some(desired) {
                return false;
            }
        }
        for (i, &k) in RANK.iter().enumerate() {
            let target = self.after.rank[i];
            if self.before.rank[i] == target {
                continue;
            }
            if g.character_rank(actor.id, k) != self.before.rank[i] {
                return false;
            }
            self.touched_rank[i] = true;
            g.set_character_rank(actor.id, k, target);
            if g.character_rank(actor.id, k) != target {
                return false;
            }
            if g.get_attribute_rank(actor.player, k) != target {
                g.set_attribute_base_rank(actor.player, k, target);
            }
            if g.get_attribute_rank(actor.player, k) != target {
                return false;
            }
        }
        self.check(g, self.after)
    }

    fn check(&self, g: &impl Game, snapshot: Snapshot) -> bool {
        let actor = self.before.actor;
        ranks(g, actor) == snapshot.rank
            && (0..4).all(|i| {
                !self.touched_rank[i] || g.get_attribute_rank(actor.player, RANK[i]) == snapshot.rank[i]
            })
            && (0..3).all(|i| {
                let expected = if snapshot == self.before {
                    self.stats[i]
                } else {
                    self.targets[i]
                };
                expected.is_none_or(|n| g.fitness_stat(actor.lead.stat(i), None) == Some(n))
            })
    }

    fn revert(&self, g: &impl Game) -> bool {
        let actor = self.before.actor;
        for (i, &k) in RANK.iter().enumerate().rev() {
            if !self.touched_rank[i] {
                continue;
            }
            let old = self.before.rank[i];
            if g.character_rank(actor.id, k) == self.after.rank[i] {
                g.set_character_rank(actor.id, k, old);
            }
            if g.get_attribute_rank(actor.player, k) == self.after.rank[i] {
                g.set_attribute_base_rank(actor.player, k, old);
            }
        }
        for i in (0..3).rev() {
            if self.touched_stat[i]
                && let Some(old) = self.stats[i]
            {
                let key = actor.lead.stat(i);
                if g.fitness_stat(key, None) == self.targets[i] {
                    let _ = g.fitness_stat(key, Some(old));
                }
            }
        }
        self.check(g, self.before)
    }
}

pub(super) fn change(
    g: &impl Game,
    roster: &mut roster::Roster,
    region: Region,
    now: Instant,
    before: Snapshot,
    after: Snapshot,
    undo: Option<Stats>,
) -> Result<(Reply, Stats), Reply> {
    let actor = before.actor;
    let lead = actor.lead;
    if before == after {
        return Ok((Reply::Unchanged, [None; 3]));
    }
    if !actor.still_current(g)
        || g.fitness_region() != Some(region)
        || before.serial != roster.serial
        || ranks(g, actor) != before.rank
    {
        return Err(Reply::Stale);
    }
    let mut tx = Tx::prepare(g, before, after, undo).ok_or(Reply::RankConflict)?;
    if !actor.still_current(g)
        || g.fitness_region() != Some(region)
        || roster.read(region, lead, now, false) != Some(before.data)
        || before.serial != roster.serial
    {
        return Err(Reply::Stale);
    }
    if !roster.commit(region, lead, before.data, after.data) {
        return Err(if roster.read(region, lead, now, false) == Some(before.data) {
            Reply::Stale
        } else {
            Reply::CheckBackup
        });
    }
    let ok = tx.sync(g);
    if !actor.still_current(g) || g.fitness_region() != Some(region) {
        return Err(Reply::CheckBackup);
    }
    let actual = roster.read(region, lead, now, false);
    if !ok || actual != Some(after.data) || before.serial != roster.serial {
        let restored = actual == Some(after.data)
            && before.serial == roster.serial
            && roster.commit(region, lead, after.data, before.data);
        let ranks_restored = restored && tx.revert(g);
        tracing::warn!(?lead, restored, ranks_restored, "training: failed verification");
        return Err(if restored && ranks_restored {
            Reply::RolledBack
        } else {
            Reply::CheckBackup
        });
    }
    tracing::info!(?lead, levels_before=?before.data.level, levels_after=?after.data.level,
        ranks_before=?before.rank,ranks_after=?after.rank,missing_stat=tx.missing,
        "training: verified current character");
    let response = if tx.missing {
        Reply::PartialStat
    } else {
        Reply::Trained
    };
    Ok((response, tx.stats))
}
