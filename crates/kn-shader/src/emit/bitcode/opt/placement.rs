// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-program value placement. Adapted for Kestrel-Next from the
//! LarpCity contributors' #6596 (38e9c32ae87c14cd51aaf171ab74b21b5cd1aa8a).
//! Only for the profiled ActivateRays translation on eligible devices.
//! The ordinary global mask, third-party shader replacements, and every
//! graphics program keep exactly their original keys and behavior.
use super::*;

pub(super) const VALUES: u32 = 2048;
const VALUES_MIN_SHARE: usize = 20;
pub(super) const VALUES_MIN_MERGED: usize = 3000;

/// This bit cannot be set via the general KN_SHADER_OPT mask.
pub(crate) fn rays_pass(compute: bool, passes: u32) -> u32 {
    if compute
        && passes == MODULE
        && crate::emit::by_hash::drive_rays(crate::emit::by_hash::current_hash())
    {
        VALUES
    } else {
        0
    }
}

fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    loop {
        if b == a {
            return true;
        }
        if b == 0 {
            return false;
        }
        let d = idom[b];
        if d == b || d == usize::MAX {
            return false;
        }
        b = d;
    }
}

impl Module {
    fn is_speculatable_pure_call(&self, name: &str, args: &[V]) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        let const_opcode = || match args.first() {
            Some(&V::Const(c)) => match self.consts.get(c as usize) {
                Some((_, Const::Int(op))) => Some(*op),
                _ => None,
            },
            _ => None,
        };
        match base {
            // Allow only pure per-lane math opcodes (6..=30); screen
            // derivatives (`DerivCoarseX/Y` = 83..=84, `DerivFineX/Y` = 85..=86)
            // read neighbor quad lanes and must not unwrap guarded operands.
            "unary" => matches!(const_opcode(), Some(6..=30)),
            // Allow only verified non-trapping `dx.op.binary` opcodes:
            // `FMax` (35), `FMin` (36), `IMax` (37), `IMin` (38), `UMax` (39), `UMin` (40).
            // Fail closed on any unknown or non-constant opcode.
            "binary" => matches!(const_opcode(), Some(35..=40)),
            "unaryBits" | "tertiary" | "quaternary" | "isSpecialFloat" | "legacyF16ToF32"
            | "legacyF32ToF16" | "bitcastI16toF16" | "bitcastF16toI16" | "makeDouble"
            | "splitDouble" | "dot2AddHalf" | "dot2" | "dot3" | "dot4" => true,
            _ => false,
        }
    }
}

impl Module {
    /// Whether instruction `i` gives the same value wherever it runs and
    /// cannot trap there: arithmetic but integer division and remainder (a
    /// divisor a branch kept from zero would no longer be), compares,
    /// selects, field extracts, casts but a float to integer one (not
    /// defined out of range, so it stays behind the branch that guards it)
    /// and the math calls [`Self::is_speculatable_pure_call`] takes. No
    /// memory, no handle, no wave operation, no derivative. A shift by the
    /// width or more has no defined result but does not trap, and each
    /// reader reads it where it read it before.
    fn placeable(&self, effects: &[Effect], i: u32) -> bool {
        if self.class(effects, i) != Effect::Pure {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Bin(b, ..) => !matches!(b, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(c, _) => !matches!(c, Cast::FpToUi | Cast::FpToSi),
            Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, args) => {
                let full = self.funcs[*f as usize].name.as_str();
                full.strip_prefix("dx.op.")
                    .is_some_and(|name| self.is_speculatable_pure_call(name, args))
            }
            _ => false,
        }
    }

    /// Whether the call of `f` reads each operand in the lane that runs it
    /// and in no other, so that an operand may be made in the call's own
    /// block: the math calls of [`Self::is_speculatable_pure_call`], the
    /// reads and writes of memory and of textures at a place or an
    /// explicit level, handles, ray queries, and the wave operations over
    /// the lanes that run the call. Any other call is taken to read other
    /// lanes: a read of a named lane or of the quad, a sample or a level
    /// of detail that takes derivatives, a derivative, and every call not
    /// named here.
    fn reads_own_lane(&self, f: u32, args: &[V]) -> bool {
        let Some(name) = self.funcs[f as usize].name.strip_prefix("dx.op.") else {
            return false;
        };
        if self.is_speculatable_pure_call(name, args) {
            return true;
        }
        let base = name.split('.').next().unwrap_or(name);
        matches!(
            base,
            "bufferLoad"
                | "bufferStore"
                | "rawBufferLoad"
                | "rawBufferStore"
                | "textureLoad"
                | "textureStore"
                | "sampleLevel"
                | "sampleGrad"
                | "sampleCmpLevelZero"
                | "sampleCmpLevel"
                | "getDimensions"
                | "cbufferLoadLegacy"
                | "createHandle"
                | "createHandleFromHeap"
                | "createHandleFromBinding"
                | "annotateHandle"
                | "atomicBinOp"
                | "atomicCompareExchange"
                | "waveReadLaneFirst"
                | "waveActiveOp"
                | "waveActiveBit"
                | "waveActiveAllEqual"
                | "waveActiveBallot"
                | "waveAllTrue"
                | "waveAnyTrue"
                | "waveAllOp"
                | "wavePrefixOp"
                | "allocateRayQuery"
                | "barrier"
        ) || base.starts_with("rayQuery_")
    }

    /// How many instructions have an effect or are read by one that has,
    /// transitively: what [`DEAD`] keeps. The module is left as it was.
    fn live_count(&mut self, effects: &[Effect]) -> usize {
        let saved = self.blocks.clone();
        self.drop_dead_insts(effects);
        let count = self.blocks.iter().map(|b| b.body.len()).sum();
        self.blocks = saved;
        count
    }

    /// [`VALUES`]: [`Self::place_values`] and the [`REUSE`] that follows
    /// it, kept only where they make at least [`VALUES_MIN_SHARE`] percent
    /// of the program's instructions one with another, and at least
    /// `least_merged` instructions ([`VALUES_MIN_MERGED`]). A program below
    /// the share repeats little across its branches: placing its values
    /// would move them over more blocks and share next to nothing. A
    /// program below the number is small enough for the host's registers
    /// as it is. Either is put back as it was (only instructions and
    /// blocks change up to there). Returns whether the module changed.
    pub(super) fn place_shared_values(
        &mut self,
        passes: u32,
        effects: &[Effect],
        least_merged: usize,
    ) -> bool {
        if passes & REUSE == 0 {
            return false;
        }
        if self.insts.len() < least_merged {
            return false;
        }
        let before = self.live_count(effects);
        let saved = (self.insts.clone(), self.blocks.clone());
        if !self.place_values(passes, effects) {
            return false;
        }
        // What came to stand below an equal instruction is that one.
        self.merge(passes & (REUSE | FIXED), effects);
        let after = self.live_count(effects);
        let merged = before.saturating_sub(after);
        if merged < least_merged || merged * 100 < before * VALUES_MIN_SHARE {
            (self.insts, self.blocks) = saved;
            return false;
        }
        // Kept: the whole merge walk once more, as in the rounds before. A
        // select that now stands under the branch that tests its condition
        // folds there ([`FACTS`], [`FOLD`]), and what it kept alive across
        // the branches dies. Not before the share is known: these make
        // constants, and a module put back must have none it did not have.
        self.merge(passes, effects);
        true
    }

    /// Places every [`Self::placeable`] instruction once, between its
    /// operands and its readers. First up, to the block that makes the
    /// last of its operands (never into a loop it was not in): the same
    /// arithmetic made again in sibling branches then stands in one block,
    /// and [`REUSE`] makes it one value. Then down, to the lowest block
    /// that dominates every reader, or the one above that in the fewest
    /// loops (never into a loop the upper place was not in): a value one
    /// branch reads is made in that branch and crosses no other block.
    /// What a call reads does not go down unless the call is known to
    /// read its operands in its own lane alone ([`Self::reads_own_lane`]):
    /// a read of another lane (`waveReadLaneAt`, the quad reads) and a
    /// call that takes a derivative of its operand (`sample`,
    /// `sampleCmp`, `calculateLOD`, the derivatives) read it in lanes
    /// that may not run the reader's block, and those have the value only
    /// where every lane made it.
    ///
    /// Exact: only moves, of instructions whose value does not depend on
    /// where they run and that cannot trap; each stays below its operands
    /// and above its readers, so every reader gets the value it got.
    /// After C. Click, "Global code motion / global value numbering"
    /// (PLDI 1995). Returns whether anything moved.
    fn place_values(&mut self, passes: u32, effects: &[Effect]) -> bool {
        let n = self.blocks.len();
        let tree = self.dominator_tree();
        let mut depth = vec![0usize; n];
        for &b in tree.order.iter().skip(1) {
            depth[b] = depth[tree.idom[b]] + 1;
        }
        // The lowest block that dominates both (reached blocks).
        let common = |mut a: usize, mut b: usize| {
            while a != b {
                if depth[a] >= depth[b] {
                    a = tree.idom[a];
                } else {
                    b = tree.idom[b];
                }
            }
            a
        };
        // Per block: the natural loops it is in, one bit each.
        let mut loops = vec![0u64; n];
        let mut count = 0u32;
        for &h in &tree.order {
            let mut stack: Vec<usize> = tree.preds[h]
                .iter()
                .copied()
                .filter(|&p| dominates(&tree.idom, h, p))
                .collect();
            if stack.is_empty() {
                continue;
            }
            if count == u64::BITS {
                return false;
            }
            let bit = 1u64 << count;
            count += 1;
            loops[h] |= bit;
            while let Some(b) = stack.pop() {
                if loops[b] & bit == 0 {
                    loops[b] |= bit;
                    stack.extend(&tree.preds[b]);
                }
            }
        }
        let placeable: Vec<bool> = (0..self.insts.len() as u32)
            .map(|i| self.placeable(effects, i))
            .collect();
        let block_of = |m: &Self| {
            let mut def_block = vec![usize::MAX; m.insts.len()];
            for &b in &tree.order {
                for &i in m.blocks[b].phis.iter().chain(&m.blocks[b].body) {
                    def_block[i as usize] = b;
                }
            }
            def_block
        };
        // Up: to the block of the operand made last.
        let mut def_block = block_of(self);
        let mut changed = false;
        for &b in &tree.order[1..] {
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut keep = Vec::with_capacity(body.len());
            for i in body {
                let mut target = None::<usize>;
                let mut ok = placeable[i as usize];
                if ok {
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(d) = v {
                            let db = def_block[d as usize];
                            if db == usize::MAX {
                                ok = false;
                            } else if target.is_none_or(|t| depth[db] > depth[t]) {
                                target = Some(db);
                            }
                        }
                    });
                }
                match target {
                    Some(to) if ok && to != b && loops[to] & !loops[b] == 0 => {
                        def_block[i as usize] = to;
                        // After everything there: its operands, and what
                        // moved up before it.
                        self.blocks[to].body.push(i);
                        changed = true;
                    }
                    _ => keep.push(i),
                }
            }
            self.blocks[b].body = keep;
        }
        // Equal instructions that now stand in one block, or one above the
        // other, are one.
        if changed {
            self.merge(passes & (REUSE | FIXED), effects);
        }
        // Down: per instruction, the instructions that read it, and the
        // blocks that read it at their end (a branch, or a join of a block
        // below).
        let mut def_block = block_of(self);
        let mut readers: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut ends: Vec<Vec<usize>> = vec![Vec::new(); self.insts.len()];
        let mut stays = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &p in &self.blocks[b].phis {
                if let Op::Phi(incoming) = &self.insts[p as usize].op {
                    for &(v, from) in incoming {
                        if let V::Inst(d) = v {
                            ends[d as usize].push(from);
                        }
                    }
                }
            }
            for &i in &self.blocks[b].body {
                let across = matches!(&self.insts[i as usize].op, Op::Call(f, args)
                    if !self.reads_own_lane(*f, args));
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(d) = v {
                        readers[d as usize].push(i);
                        if across {
                            stays[d as usize] = true;
                        }
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                ends[c as usize].push(b);
            }
        }
        // Blocks from the bottom, instructions from the end: a reader has
        // its new place before what it reads looks for its own.
        for &b in tree.order.iter().rev() {
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut keep = Vec::with_capacity(body.len());
            for &i in body.iter().rev() {
                let mut low = None::<usize>;
                let mut ok = placeable[i as usize] && !stays[i as usize];
                if ok {
                    let read_in = readers[i as usize].iter().map(|&r| def_block[r as usize]);
                    for u in ends[i as usize].iter().copied().chain(read_in) {
                        if u == usize::MAX || tree.idom[u] == usize::MAX {
                            ok = false;
                            break;
                        }
                        low = Some(low.map_or(u, |l| common(l, u)));
                    }
                }
                let Some(low) = low.filter(|_| ok) else {
                    keep.push(i);
                    continue;
                };
                // From there up to the old place: the lowest block in the
                // fewest loops.
                let (mut best, mut at) = (low, low);
                while at != b {
                    let up = tree.idom[at];
                    if up == at {
                        // The old place is not above the readers: it stays.
                        best = b;
                        break;
                    }
                    at = up;
                    if loops[at].count_ones() < loops[best].count_ones() {
                        best = at;
                    }
                }
                if best == b || loops[best] & !loops[b] != 0 {
                    keep.push(i);
                } else {
                    def_block[i as usize] = best;
                    // That block is done: the value goes first there,
                    // before its readers and before the readers that came
                    // down ahead of it.
                    self.blocks[best].body.insert(0, i);
                    changed = true;
                }
            }
            keep.reverse();
            self.blocks[b].body = keep;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Kit, kit};
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn never_globally_enabled() {
        assert_eq!(crate::emit::parse_shader_opt(None), 127);
        assert_eq!(crate::emit::parse_shader_opt(Some("2175")), 127);
        assert_eq!(rays_pass(false, MODULE), 0);
        assert_eq!(rays_pass(true, MODULE), 0);
        assert_eq!(rays_pass(true, 0), 0);
    }
    /// The block whose body holds `v` (`usize::MAX`: none).
    fn values_block_of(m: &Module, v: V) -> usize {
        let V::Inst(id) = v else { return usize::MAX };
        (0..m.blocks.len())
            .find(|&b| m.blocks[b].body.contains(&id))
            .unwrap_or(usize::MAX)
    }

    /// `m` after [`Module::place_values`] and the [`REUSE`] that follows
    /// it, whatever share of it they make one.
    fn values_placed(mut m: Module) -> Module {
        let effects = m.effects();
        m.place_values(REUSE, &effects);
        m.merge(REUSE, &effects);
        m.drop_dead_insts(&effects);
        m
    }

    /// Runs `m` from its entry with every load reading `input`, and gives
    /// what the stores wrote, in order. Integer code only; a value read
    /// before it is made and a division by zero panic.
    fn values_run(m: &Module, input: u32) -> Vec<u32> {
        let mut val: HashMap<u32, u32> = HashMap::new();
        let mut stored = Vec::new();
        let (mut at, mut from) = (0usize, usize::MAX);
        for _ in 0..10_000 {
            let get = |val: &HashMap<u32, u32>, v: V| match v {
                V::Inst(i) => *val
                    .get(&i)
                    .unwrap_or_else(|| panic!("%{i} read before it was made")),
                _ => m.int_value(v).expect("an integer constant") as u32,
            };
            let joined: Vec<(u32, u32)> = m.blocks[at]
                .phis
                .iter()
                .map(|&p| {
                    let Op::Phi(incoming) = &m.insts[p as usize].op else {
                        panic!("a join")
                    };
                    let way = incoming
                        .iter()
                        .find(|x| x.1 == from)
                        .expect("a value for the way in");
                    (p, get(&val, way.0))
                })
                .collect();
            val.extend(joined);
            for &i in &m.blocks[at].body {
                let r = match &m.insts[i as usize].op {
                    Op::Load(_) => input,
                    Op::Store(_, v) => {
                        stored.push(get(&val, *v));
                        continue;
                    }
                    Op::Bin(op, a, b) => {
                        let (a, b) = (get(&val, *a), get(&val, *b));
                        match op {
                            Bin::Add => a.wrapping_add(b),
                            Bin::Mul => a.wrapping_mul(b),
                            Bin::And => a & b,
                            Bin::Or => a | b,
                            Bin::Xor => a ^ b,
                            Bin::UDiv => a.checked_div(b).expect("a division by zero ran"),
                            other => panic!("not evaluated: {other:?}"),
                        }
                    }
                    Op::Cmp(p, a, b) => {
                        let (a, b) = (get(&val, *a), get(&val, *b));
                        u32::from(match *p {
                            pred::NE => a != b,
                            pred::EQ => a == b,
                            pred::IUGT => a > b,
                            pred::IULT => a < b,
                            other => panic!("predicate {other}"),
                        })
                    }
                    other => panic!("not evaluated: {other:?}"),
                };
                val.insert(i, r);
            }
            from = at;
            at = match m.blocks[at].term {
                Some(Term::Br(t)) => t,
                Some(Term::CondBr(c, t, f)) => {
                    if get(&val, c) != 0 {
                        t
                    } else {
                        f
                    }
                }
                _ => return stored,
            };
        }
        panic!("the module did not end");
    }

    struct ValuesTree {
        m: Module,
        /// `x + 1` in the two siblings.
        plus: [V; 2],
        /// The product of the loop's count one sibling alone reads.
        product: V,
        /// The division one sibling guards.
        quotient: V,
        /// What the latch makes of values from before the loop.
        before_loop: V,
        /// What the latch makes of the loop's count.
        in_loop: V,
        blocks: [usize; 7],
    }

    /// A search tree in a loop, as the console code has it. The entry reads
    /// `x`; the header counts `i` to 3; `test` makes a product of `i` that
    /// only `left` reads and branches on `x`'s low bit; `left` and `right`
    /// each make `x + 1` again (and `wide` more times a sum `x + 2`,
    /// `x + 3`, ... and its square, which they store), and `right`
    /// divides by `x` (it runs only where `x`
    /// is odd, so not zero); the latch stores what they joined plus a sum
    /// of `x` made in the loop; the exit stores `i`.
    fn values_tree(wide: u32) -> ValuesTree {
        let mut k = kit();
        let i32t = k.m.int(32);
        let ptr = k.m.global("varying", i32t, 3);
        let entry = k.b;
        let [header, test, left, right, latch, exit] = [(); 6].map(|()| k.m.new_block());
        let (zero, one, three, seven) = (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(7));
        let x = k.m.load(entry, ptr);
        k.m.terminate(entry, Term::Br(header));
        let i = k.m.phi(header, i32t);
        let more = k.m.cmp(header, pred::IULT, i, three);
        k.m.terminate(header, Term::CondBr(more, test, exit));
        let product = k.m.bin(test, Bin::Mul, i, seven);
        let low = k.m.bin(test, Bin::And, x, one);
        let odd = k.m.cmp(test, pred::NE, low, zero);
        k.m.terminate(test, Term::CondBr(odd, right, left));
        let side = |k: &mut Kit, b: usize| {
            let plus = k.m.bin(b, Bin::Add, x, one);
            for n in 0..wide {
                let step = k.m.i32(2 + n);
                let more = k.m.bin(b, Bin::Add, x, step);
                let twice = k.m.bin(b, Bin::Mul, more, more);
                k.m.store(b, ptr, twice);
            }
            plus
        };
        let plus_l = side(&mut k, left);
        let sum_l = k.m.bin(left, Bin::Add, plus_l, product);
        k.m.terminate(left, Term::Br(latch));
        let plus_r = side(&mut k, right);
        let quotient = k.m.bin(right, Bin::UDiv, seven, x);
        let sum_r = k.m.bin(right, Bin::Add, plus_r, quotient);
        k.m.terminate(right, Term::Br(latch));
        let joined = k.m.phi(latch, i32t);
        k.m.set_phi(joined, vec![(sum_l, left), (sum_r, right)]);
        let before_loop = k.m.bin(latch, Bin::Xor, x, three);
        let in_loop = k.m.bin(latch, Bin::Add, before_loop, i);
        let out = k.m.bin(latch, Bin::Add, joined, in_loop);
        k.m.store(latch, ptr, out);
        let next = k.m.bin(latch, Bin::Add, i, one);
        k.m.terminate(latch, Term::Br(header));
        k.m.set_phi(i, vec![(zero, entry), (next, latch)]);
        k.m.store(exit, ptr, i);
        k.m.terminate(exit, Term::Ret);
        ValuesTree {
            m: k.m,
            plus: [plus_l, plus_r],
            product,
            quotient,
            before_loop,
            in_loop,
            blocks: [entry, header, test, left, right, latch, exit],
        }
    }

    /// The `x + 1` both siblings make becomes one instruction above the
    /// loop its operand is outside of; the product one sibling reads goes
    /// down into it; a division stays behind its branch; what reads only
    /// values from before the loop is made before the loop and does not go
    /// back into it; what reads the loop's count stays in the loop.
    #[test]
    fn values_are_placed_once_between_their_operands_and_their_readers() {
        let t = values_tree(0);
        let [entry, _header, _test, left, right, latch, _exit] = t.blocks;
        let m = values_placed(t.m);
        let made: Vec<usize> = t
            .plus
            .iter()
            .map(|&v| values_block_of(&m, v))
            .filter(|&b| b != usize::MAX)
            .collect();
        assert_eq!(made, [entry], "one x + 1, above the loop");
        assert_eq!(
            values_block_of(&m, t.product),
            left,
            "read by one sibling: made there"
        );
        assert_eq!(
            values_block_of(&m, t.quotient),
            right,
            "a division stays behind its branch"
        );
        assert_eq!(
            values_block_of(&m, t.before_loop),
            entry,
            "not back into the loop"
        );
        assert_eq!(
            values_block_of(&m, t.in_loop),
            latch,
            "reads the loop's count"
        );
        m.write();
    }

    /// Placement is exact: for every input the stores write what they
    /// wrote without it. The division by `x` never runs where `x` is even
    /// (zero included), and no value is read before it is made.
    #[test]
    fn value_placement_stores_what_the_module_stored() {
        for wide in [0, 6] {
            let plain = values_tree(wide).m;
            let placed = values_placed(values_tree(wide).m);
            for input in (0..64).chain([u32::MAX, u32::MAX - 1, 0x8000_0000, 12345]) {
                let want = values_run(&plain, input);
                assert_eq!(
                    want.len(),
                    4 + 3 * wide as usize,
                    "three rounds and the exit"
                );
                assert_eq!(
                    values_run(&placed, input),
                    want,
                    "input {input}, wide {wide}"
                );
            }
        }
        // And through the whole pass, with every other pass and the merge
        // walk that follows a kept placement.
        let plain = values_tree(6).m;
        let mut kept = values_tree(6).m;
        kept.optimise_placing(MODULE | VALUES, 0);
        let mut without = values_tree(6).m;
        without.optimise_placing(MODULE, 0);
        assert_ne!(kept.write(), without.write(), "the placement is kept");
        for input in (0..64).chain([u32::MAX, u32::MAX - 1, 0x8000_0000, 12345]) {
            assert_eq!(
                values_run(&kept, input),
                values_run(&plain, input),
                "input {input}"
            );
        }
    }

    /// [`VALUES`] keeps the placement only in a program in which it merges
    /// at least [`VALUES_MIN_MERGED`] instructions: one below that number,
    /// however large the share, is written byte for byte as without the
    /// pass. (The other tests of a kept placement use small modules and
    /// ask for no least number.)
    #[test]
    fn values_pass_is_kept_only_where_much_is_merged() {
        let base = REUSE | DEAD;
        let live = |wide: u32, placed: bool| {
            let mut m = values_tree(wide).m;
            m.optimise_placing(if placed { base | VALUES } else { base }, 0);
            let effects = m.effects();
            m.live_count(&effects)
        };
        let write = |wide: u32, passes: u32| {
            let mut m = values_tree(wide).m;
            m.optimise(passes);
            m.write()
        };
        // A tree `wide` merges 2 * wide + 1 instructions, a third of it.
        let under = (VALUES_MIN_MERGED as u32 - 2) / 2;
        let over = VALUES_MIN_MERGED as u32 / 2;
        for wide in [under, over] {
            assert_eq!(live(wide, false) - live(wide, true), 2 * wide as usize + 1);
        }
        assert!(2 * under as usize + 1 < VALUES_MIN_MERGED);
        assert!(2 * over as usize + 1 >= VALUES_MIN_MERGED);
        assert_eq!(
            write(under, base | VALUES),
            write(under, base),
            "too few merged: left as it was"
        );
        assert_ne!(
            write(over, base | VALUES),
            write(over, base),
            "enough merged: placed"
        );
    }

    /// [`VALUES`] keeps the placement only in a program that repeats at
    /// least [`VALUES_MIN_SHARE`] percent of its instructions in sibling
    /// branches; another program is written byte for byte as without the
    /// pass, and so is every program while the pass is not asked for.
    #[test]
    fn values_pass_is_kept_only_where_enough_is_shared() {
        let write = |wide: u32, passes: u32| {
            let mut m = values_tree(wide).m;
            m.optimise_placing(passes, 0);
            m.write()
        };
        let base = REUSE | DEAD;
        // 1 of 16 instructions shared: below the least share.
        assert_eq!(
            write(0, base | VALUES),
            write(0, base),
            "little shared: left as it was"
        );
        // 13 of 52 shared.
        assert_ne!(
            write(6, base | VALUES),
            write(6, base),
            "much shared: placed"
        );
        let live = |wide: u32, passes: u32| {
            let mut m = values_tree(wide).m;
            m.optimise_placing(passes, 0);
            let effects = m.effects();
            m.live_count(&effects)
        };
        assert_eq!(live(0, base), 16);
        assert_eq!(live(0, base | VALUES), 16);
        assert_eq!(live(6, base), 52);
        assert_eq!(live(6, base | VALUES), 39);
        const { assert!(13 * 100 >= 52 * VALUES_MIN_SHARE && 100 < 16 * VALUES_MIN_SHARE) };
        // Not asked for by default, and without REUSE nothing is shared.
        assert_eq!(ALL & VALUES, 0);
        assert_eq!(write(6, DEAD | VALUES), write(6, DEAD));
    }

    /// The merge walk after a kept placement folds what came down under
    /// its branch. `select(odd, x + 1, x + 2)` is made above the branch on
    /// `odd` and stored where `odd` holds; both sides make the same seven
    /// instructions of `x` (7 of 24 shared, so the placement is kept).
    /// Under the branch the select is `x + 1`, and nothing reads `x + 2`.
    #[test]
    fn values_pass_folds_what_came_down_under_its_branch() {
        let selects = |passes: u32| {
            let mut k = kit();
            let i32t = k.m.int(32);
            let ptr = k.m.global("varying", i32t, 3);
            let entry = k.b;
            let [held, other] = [(); 2].map(|()| k.m.new_block());
            let (zero, one, two, seven) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(7));
            let x = k.m.load(entry, ptr);
            let low = k.m.bin(entry, Bin::And, x, one);
            let odd = k.m.cmp(entry, pred::NE, low, zero);
            let plus_one = k.m.bin(entry, Bin::Add, x, one);
            let plus_two = k.m.bin(entry, Bin::Add, x, two);
            let chosen = k.m.select(entry, odd, plus_one, plus_two);
            k.m.terminate(entry, Term::CondBr(odd, held, other));
            k.m.store(held, ptr, chosen);
            for b in [held, other] {
                let mut v = k.m.bin(b, Bin::Mul, x, seven);
                for _ in 0..3 {
                    v = k.m.bin(b, Bin::Xor, v, x);
                    v = k.m.bin(b, Bin::Mul, v, seven);
                }
                k.m.store(b, ptr, v);
            }
            k.m.store(other, ptr, x);
            k.m.terminate(held, Term::Ret);
            k.m.terminate(other, Term::Ret);
            let mut m = k.m;
            m.optimise_placing(passes, 0);
            let effects = m.effects();
            let live = m.live_count(&effects);
            m.drop_dead_insts(&effects);
            let selects = m
                .blocks
                .iter()
                .flat_map(|b| b.body.iter())
                .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
                .count();
            (selects, live)
        };
        let base = FOLD | REUSE | FACTS | DEAD;
        let (kept_selects, before) = selects(base);
        assert_eq!(
            kept_selects, 1,
            "above its branch the select is not decided"
        );
        let (folded, after) = selects(base | VALUES);
        assert_eq!(folded, 0, "under its branch it is its chosen operand");
        assert!(after < before);
    }

    /// A program put back below the least share is written byte for byte
    /// as without the pass with the folds asked for too, and no constant
    /// stays behind. Here `select(odd, 5, 9) + 3` would come down under
    /// the branch on `odd` and fold to a new constant 8, but nothing is
    /// shared: put back.
    #[test]
    fn values_pass_put_back_leaves_no_constant() {
        let run = |passes: u32| {
            let mut k = kit();
            let i32t = k.m.int(32);
            let ptr = k.m.global("varying", i32t, 3);
            let entry = k.b;
            let [held, other] = [(); 2].map(|()| k.m.new_block());
            let (zero, one, three) = (k.m.i32(0), k.m.i32(1), k.m.i32(3));
            let (five, nine) = (k.m.i32(5), k.m.i32(9));
            let x = k.m.load(entry, ptr);
            let low = k.m.bin(entry, Bin::And, x, one);
            let odd = k.m.cmp(entry, pred::NE, low, zero);
            let chosen = k.m.select(entry, odd, five, nine);
            let sum = k.m.bin(entry, Bin::Add, chosen, three);
            k.m.terminate(entry, Term::CondBr(odd, held, other));
            k.m.store(held, ptr, sum);
            k.m.terminate(held, Term::Ret);
            for _ in 0..7 {
                k.m.store(other, ptr, x);
            }
            k.m.terminate(other, Term::Ret);
            let mut m = k.m;
            m.optimise_placing(passes, 0);
            let effects = m.effects();
            (m.live_count(&effects), m.consts.len(), m.write())
        };
        let base = FOLD | REUSE | FACTS | LOADS | FIXED | DEAD;
        assert_eq!(run(base | VALUES), run(base));
    }

    /// A value does not go up into a loop it was not in. The exit of a
    /// loop makes `i * 7` of the loop's count; a read of another lane
    /// reads it, so it would not come down again. It stays in the exit,
    /// not in the header that makes `i`.
    #[test]
    fn value_placement_does_not_move_a_value_up_into_a_loop() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let ptr = k.m.global("varying", i32t, 3);
        let at_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
        k.m.ptr(at_ty);
        let read_at = k.m.function(
            "dx.op.waveReadLaneAt.i32",
            at_ty,
            Some(Attr::NoUnwind),
            false,
        );
        let entry = k.b;
        let [header, body, exit] = [(); 3].map(|()| k.m.new_block());
        let (zero, one, three, seven, code) =
            (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(7), k.m.i32(117));
        k.m.terminate(entry, Term::Br(header));
        let i = k.m.phi(header, i32t);
        let more = k.m.cmp(header, pred::IULT, i, three);
        k.m.terminate(header, Term::CondBr(more, body, exit));
        k.m.store(body, ptr, i);
        let next = k.m.bin(body, Bin::Add, i, one);
        k.m.terminate(body, Term::Br(header));
        k.m.set_phi(i, vec![(zero, entry), (next, body)]);
        let product = k.m.bin(exit, Bin::Mul, i, seven);
        let read = k.m.call(exit, read_at, vec![code, product, zero]);
        k.m.store(exit, ptr, read);
        k.m.terminate(exit, Term::Ret);
        let m = values_placed(k.m);
        assert_eq!(values_block_of(&m, product), exit);
        m.write();
    }

    /// Two loops, and a product of the first loop's count read in the body
    /// of the second. `nested` false: the first loop's header leaves
    /// straight into the second loop's header; the product stays in the
    /// first header and does not go down into the second loop, which it
    /// was not in. `nested` true: the second loop is inside the first,
    /// behind a block of the first alone; the product goes down to that
    /// block, the lowest above its reader in the fewest loops, and not
    /// into the inner loop.
    #[test]
    fn value_placement_does_not_move_a_value_down_into_a_loop() {
        for nested in [false, true] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let ptr = k.m.global("varying", i32t, 3);
            let entry = k.b;
            let [outer, between, inner, inner_body, outer_latch, exit] =
                [(); 6].map(|()| k.m.new_block());
            let (zero, one, three, seven) = (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(7));
            k.m.terminate(entry, Term::Br(outer));
            let i = k.m.phi(outer, i32t);
            let product = k.m.bin(outer, Bin::Mul, i, seven);
            let more = k.m.cmp(outer, pred::IULT, i, three);
            // The first loop's own block: its whole body, or the way to the
            // inner loop.
            k.m.store(between, ptr, i);
            let next = k.m.bin(outer_latch, Bin::Add, i, one);
            k.m.terminate(outer_latch, Term::Br(outer));
            k.m.set_phi(i, vec![(zero, entry), (next, outer_latch)]);
            let j = k.m.phi(inner, i32t);
            let again = k.m.cmp(inner, pred::IULT, j, three);
            let sum = k.m.bin(inner_body, Bin::Add, product, j);
            k.m.store(inner_body, ptr, sum);
            let next_j = k.m.bin(inner_body, Bin::Add, j, one);
            k.m.terminate(inner_body, Term::Br(inner));
            k.m.terminate(exit, Term::Ret);
            if nested {
                // outer -> between -> inner <-> inner_body; inner -> outer_latch -> outer.
                k.m.terminate(outer, Term::CondBr(more, between, exit));
                k.m.terminate(between, Term::Br(inner));
                k.m.set_phi(j, vec![(zero, between), (next_j, inner_body)]);
                k.m.terminate(inner, Term::CondBr(again, inner_body, outer_latch));
            } else {
                // outer <-> between -> outer_latch; outer -> inner <-> inner_body; inner -> exit.
                k.m.terminate(outer, Term::CondBr(more, between, inner));
                k.m.terminate(between, Term::Br(outer_latch));
                k.m.set_phi(j, vec![(zero, outer), (next_j, inner_body)]);
                k.m.terminate(inner, Term::CondBr(again, inner_body, exit));
            }
            let m = values_placed(k.m);
            let want = if nested { between } else { outer };
            assert_eq!(values_block_of(&m, product), want, "nested {nested}");
            m.write();
        }
    }

    /// What depends on where it runs or can trap stays in its block: a read
    /// of memory, a wave operation, a float to integer cast, a derivative,
    /// and arithmetic that reads one of them.
    #[test]
    fn value_placement_keeps_reads_wave_operations_and_unsafe_casts_in_place() {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let ptr = k.m.global("varying", i32t, 3);
        let first_ty = k.m.func_ty(i32t, vec![i32t, i32t]);
        k.m.ptr(first_ty);
        let first = k.m.function(
            "dx.op.waveReadLaneFirst.i32",
            first_ty,
            Some(Attr::ReadOnly),
            false,
        );
        let unary_ty = k.m.func_ty(f32t, vec![i32t, f32t]);
        k.m.ptr(unary_ty);
        let unary =
            k.m.function("dx.op.unary.f32", unary_ty, Some(Attr::ReadNone), false);
        let entry = k.b;
        let [then, other, end] = [(); 3].map(|()| k.m.new_block());
        let (zero, one) = (k.m.i32(0), k.m.i32(1));
        let (code_first, code_abs, code_ddx) = (k.m.i32(118), k.m.i32(6), k.m.i32(83));
        let x = k.m.load(entry, ptr);
        let as_float = k.m.cast(entry, Cast::Bitcast, x, f32t);
        let c = k.m.cmp(entry, pred::NE, x, zero);
        k.m.terminate(entry, Term::CondBr(c, then, other));
        let read = k.m.call(then, k.reads, vec![x, one]);
        let lane = k.m.call(then, first, vec![code_first, x]);
        let to_int = k.m.cast(then, Cast::FpToUi, as_float, i32t);
        let slope = k.m.call(then, unary, vec![code_ddx, as_float]);
        let abs = k.m.call(then, unary, vec![code_abs, as_float]);
        let abs_bits = k.m.cast(then, Cast::Bitcast, abs, i32t);
        let slope_bits = k.m.cast(then, Cast::Bitcast, slope, i32t);
        let sum = k.m.bin(then, Bin::Add, read, lane);
        let sum = k.m.bin(then, Bin::Add, sum, to_int);
        let sum = k.m.bin(then, Bin::Add, sum, abs_bits);
        let sum = k.m.bin(then, Bin::Add, sum, slope_bits);
        k.m.store(then, ptr, sum);
        k.m.terminate(then, Term::Br(end));
        // The other side makes the same cast, derivative and absolute value.
        let to_int_other = k.m.cast(other, Cast::FpToUi, as_float, i32t);
        let slope_other = k.m.call(other, unary, vec![code_ddx, as_float]);
        let slope_other_bits = k.m.cast(other, Cast::Bitcast, slope_other, i32t);
        let abs_other = k.m.call(other, unary, vec![code_abs, as_float]);
        let other_bits = k.m.cast(other, Cast::Bitcast, abs_other, i32t);
        let sum_other = k.m.bin(other, Bin::Add, other_bits, to_int_other);
        let sum_other = k.m.bin(other, Bin::Add, sum_other, slope_other_bits);
        k.m.store(other, ptr, sum_other);
        k.m.terminate(other, Term::Br(end));
        k.m.terminate(end, Term::Ret);
        let m = values_placed(k.m);
        for (v, what) in [
            (read, "a read"),
            (lane, "a wave operation"),
            (to_int, "a float to integer cast"),
            (slope, "a derivative"),
            (slope_bits, "what reads the derivative"),
        ] {
            assert_eq!(values_block_of(&m, v), then, "{what} stays");
        }
        // Not one instruction above the branch for the two sides either.
        for (v, what) in [
            (to_int_other, "the other side's cast"),
            (slope_other, "the other side's derivative"),
        ] {
            assert_eq!(values_block_of(&m, v), other, "{what} stays");
        }
        let abs_at: Vec<usize> = [abs, abs_other]
            .iter()
            .map(|&v| values_block_of(&m, v))
            .filter(|&b| b != usize::MAX)
            .collect();
        assert_eq!(
            abs_at,
            [entry],
            "the absolute value both sides make is one, above them"
        );
        m.write();
    }

    /// A call that takes a derivative of its operand reads it in the lanes
    /// beside it, as a lane read does, and so may any call not known to
    /// read its own lane alone.
    /// The lowering makes `sampleCmp` and `calculateLOD` in a compute
    /// program too (only `sample` and `sampleBias` become `sampleLevel`
    /// outside a pixel program), so the compute-only rule does not keep
    /// their operands above a per-lane branch.
    #[test]
    fn value_placement_keeps_what_a_derivative_reads_above_the_branch() {
        for (name, code) in [
            ("dx.op.calculateLOD.f32", 81),
            ("dx.op.sampleCmp.f32", 64),
            ("dx.op.sample.f32", 60),
            ("dx.op.sampleBias.f32", 61),
            ("dx.op.unary.f32", 83),
            ("dx.op.unary.f32", 86),
        ] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let ptr = k.m.global("varying", i32t, 3);
            let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
            k.m.ptr(fty);
            let takes = k.m.function(name, fty, Some(Attr::ReadOnly), false);
            let entry = k.b;
            let [then, end] = [(); 2].map(|()| k.m.new_block());
            let (zero, one, seven, code) = (k.m.i32(0), k.m.i32(1), k.m.i32(7), k.m.i32(code));
            let x = k.m.load(entry, ptr);
            let coord = k.m.bin(entry, Bin::Mul, x, seven);
            let low = k.m.bin(entry, Bin::And, x, one);
            let c = k.m.cmp(entry, pred::NE, low, zero);
            k.m.terminate(entry, Term::CondBr(c, then, end));
            let read = k.m.call(then, takes, vec![code, coord]);
            k.m.store(then, ptr, read);
            k.m.terminate(then, Term::Br(end));
            k.m.terminate(end, Term::Ret);
            let m = values_placed(k.m);
            assert_eq!(values_block_of(&m, coord), entry, "{name} {code:?}");
        }
    }

    /// What a read of another lane reads does not go down: the product is
    /// made above a per-lane branch, by every lane, and read below it from
    /// a lane that may not have taken the branch. The same product read by
    /// this lane's own arithmetic goes down to its reader.
    #[test]
    fn value_placement_keeps_what_another_lane_reads_above_the_branch() {
        for across in [true, false] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let ptr = k.m.global("varying", i32t, 3);
            let at_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
            k.m.ptr(at_ty);
            let read_at = k.m.function(
                "dx.op.waveReadLaneAt.i32",
                at_ty,
                Some(Attr::NoUnwind),
                false,
            );
            let entry = k.b;
            let [then, end] = [(); 2].map(|()| k.m.new_block());
            let (zero, one, seven, code) = (k.m.i32(0), k.m.i32(1), k.m.i32(7), k.m.i32(117));
            let x = k.m.load(entry, ptr);
            let product = k.m.bin(entry, Bin::Mul, x, seven);
            let low = k.m.bin(entry, Bin::And, x, one);
            let c = k.m.cmp(entry, pred::NE, low, zero);
            k.m.terminate(entry, Term::CondBr(c, then, end));
            let read = if across {
                k.m.call(then, read_at, vec![code, product, zero])
            } else {
                k.m.bin(then, Bin::Add, product, one)
            };
            k.m.store(then, ptr, read);
            k.m.terminate(then, Term::Br(end));
            k.m.terminate(end, Term::Ret);
            let m = values_placed(k.m);
            let want = if across { entry } else { then };
            assert_eq!(values_block_of(&m, product), want, "across {across}");
            m.write();
        }
    }
}
