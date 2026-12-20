//! Random maps. A map is made from a theatre, a board size and a seed with
//! integer arithmetic only, so both players of a network game build the
//! very same map from the seed the host sends.
use crate::data::{Data, FeatureKind, Weather};
use serde::{Deserialize, Serialize};

/// A small, fast, portable random number generator (SplitMix64).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x6a09_e667_f3bc_c909)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 0 <= r < n (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        (self.next_u64() % n as u64) as usize
    }

    /// lo <= r <= hi.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + self.below((hi - lo + 1) as usize) as i32
    }

    /// True with probability `per_mille` / 1000.
    pub fn chance(&mut self, per_mille: u32) -> bool {
        (self.next_u64() % 1000) < per_mille as u64
    }

    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

/// A battlefield: one terrain index per cell, row by row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map {
    pub n: usize,
    pub theatre: usize,
    pub seed: u64,
    pub cells: Vec<u8>,
}

impl Map {
    pub fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.n && (y as usize) < self.n
    }

    pub fn idx(&self, x: i32, y: i32) -> usize {
        y as usize * self.n + x as usize
    }

    pub fn terrain(&self, x: i32, y: i32) -> usize {
        self.cells[self.idx(x, y)] as usize
    }

    /// Is column `x` under the snowstorm during action number `turn`?
    pub fn in_storm(&self, x: i32, turn: u32) -> bool {
        match self.storm(turn) {
            Some((start, width)) => {
                let n = self.n as i32;
                (x - start).rem_euclid(n) < width
            }
            None => false,
        }
    }

    /// The storm band during action `turn`: (first column, width). It
    /// drifts one column east every round (two actions).
    pub fn storm(&self, turn: u32) -> Option<(i32, i32)> {
        let d = Data::get();
        if d.theatres.get(self.theatre).map(|t| t.weather) != Some(Weather::Snowstorm) {
            return None;
        }
        let n = self.n as i32;
        let width = (n / 4).max(2);
        let start = ((self.seed % self.n as u64) as i32 + (turn / 2) as i32).rem_euclid(n);
        Some((start, width))
    }

    /// Make a map of `theatre` on an `n` x `n` board.
    pub fn generate(theatre: usize, n: usize, seed: u64) -> Map {
        let d = Data::get();
        let th = &d.theatres[theatre];
        let mut rng = Rng::new(seed);
        let ground = th.ground as u8;
        let mut m = Map {
            n,
            theatre,
            seed,
            cells: vec![ground; n * n],
        };
        let total = (n * n) as u32;
        for f in &th.features {
            let target = (total * f.amount / 100).max(1) as usize;
            let t = f.terrain as u8;
            match f.kind {
                FeatureKind::Blobs => {
                    let mut painted = 0;
                    let mut tries = 0;
                    while painted < target && tries < 200 {
                        tries += 1;
                        let r = rng.range(1, (n as i32 / 5).max(1));
                        let cx = rng.range(0, n as i32 - 1);
                        let cy = rng.range(0, n as i32 - 1);
                        painted += m.blob(&mut rng, cx, cy, r, t, ground, target - painted);
                    }
                }
                FeatureKind::Lakes => {
                    let mut painted = 0;
                    let mut tries = 0;
                    while painted < target && tries < 100 {
                        tries += 1;
                        let r = rng.range(1, if n >= 12 { 2 } else { 1 });
                        let cx = rng.range(1, n as i32 - 2);
                        let cy = rng.range(1, n as i32 - 2);
                        painted += m.blob(&mut rng, cx, cy, r, t, u8::MAX, target - painted);
                    }
                }
                FeatureKind::River => {
                    let width = (target / n).clamp(1, 2) as i32;
                    let horizontal = rng.chance(500);
                    let mut p = rng.range(n as i32 / 4, n as i32 * 3 / 4);
                    for s in 0..n as i32 {
                        for w in 0..width {
                            let (x, y) = if horizontal { (s, p + w) } else { (p + w, s) };
                            if m.inside(x, y) {
                                let i = m.idx(x, y);
                                m.cells[i] = t;
                            }
                        }
                        if rng.chance(450) {
                            p = (p + rng.range(-1, 1)).clamp(1, n as i32 - 2);
                        }
                    }
                }
                FeatureKind::Fjord => {
                    let edge = rng.below(4);
                    let mut painted = 0;
                    let mut tries = 0;
                    while painted < target && tries < 12 {
                        tries += 1;
                        let len = rng.range(n as i32 / 2, n as i32 * 3 / 4);
                        let mut p = rng.range(1, n as i32 - 2);
                        for s in 0..len {
                            let width = if s < len / 2 { 2 } else { 1 };
                            for w in 0..width {
                                let (x, y) = match edge {
                                    0 => (p + w, s),
                                    1 => (n as i32 - 1 - s, p + w),
                                    2 => (p + w, n as i32 - 1 - s),
                                    _ => (s, p + w),
                                };
                                if m.inside(x, y) {
                                    let i = m.idx(x, y);
                                    if m.cells[i] != t {
                                        m.cells[i] = t;
                                        painted += 1;
                                    }
                                }
                            }
                            if rng.chance(400) {
                                p = (p + rng.range(-1, 1)).clamp(1, n as i32 - 2);
                            }
                        }
                    }
                }
                FeatureKind::Blocks => {
                    // Blocks of 2 x 2 or 3 x 2 cells with one-cell streets.
                    let mut blocks: Vec<(i32, i32, i32, i32)> = Vec::new();
                    let mut y = rng.range(0, 1);
                    while y < n as i32 {
                        let bh = rng.range(2, 3);
                        let mut x = rng.range(0, 1);
                        while x < n as i32 {
                            let bw = rng.range(2, 3);
                            blocks.push((x, y, bw, bh));
                            x += bw + 1;
                        }
                        y += bh + 1;
                    }
                    rng.shuffle(&mut blocks);
                    let mut painted = 0;
                    for (bx, by, bw, bh) in blocks {
                        if painted >= target {
                            break;
                        }
                        for yy in by..by + bh {
                            for xx in bx..bx + bw {
                                if m.inside(xx, yy) && !rng.chance(120) {
                                    let i = m.idx(xx, yy);
                                    if m.cells[i] == ground {
                                        m.cells[i] = t;
                                        painted += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                FeatureKind::Scatter => {
                    let mut painted = 0;
                    let mut tries = 0;
                    while painted < target && tries < 1000 {
                        tries += 1;
                        let i = rng.below(n * n);
                        if m.cells[i] == ground {
                            m.cells[i] = t;
                            painted += 1;
                        }
                    }
                }
            }
        }
        m
    }

    /// Paint a rough disc; `only` limits it to cells of that terrain
    /// (`u8::MAX`: any). Returns the number of cells changed.
    #[allow(clippy::too_many_arguments)]
    fn blob(
        &mut self,
        rng: &mut Rng,
        cx: i32,
        cy: i32,
        r: i32,
        t: u8,
        only: u8,
        limit: usize,
    ) -> usize {
        let mut n = 0;
        for y in cy - r - 1..=cy + r + 1 {
            for x in cx - r - 1..=cx + r + 1 {
                if !self.inside(x, y) || n >= limit {
                    continue;
                }
                let d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
                // A ragged edge: the rim is kept about half the time.
                let inside = d2 <= r * r || (d2 <= (r + 1) * (r + 1) && rng.chance(450));
                if !inside {
                    continue;
                }
                let i = self.idx(x, y);
                if self.cells[i] != t && (only == u8::MAX || self.cells[i] == only) {
                    self.cells[i] = t;
                    n += 1;
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn maps_are_deterministic_and_varied() {
        let d = Data::get();
        for t in 0..d.theatres.len() {
            for &n in &[8usize, 10, 12, 14] {
                let a = Map::generate(t, n, 1234);
                let b = Map::generate(t, n, 1234);
                assert_eq!(a, b);
                assert_eq!(a.cells.len(), n * n);
                let c = Map::generate(t, n, 99);
                assert_ne!(a.cells, c.cells, "{} {n}", d.theatres[t].id);
                // Ground stays the most common terrain.
                let ground = d.theatres[t].ground as u8;
                let g = a.cells.iter().filter(|&&c| c == ground).count();
                assert!(g * 3 > n * n, "{} {n}: too little ground", d.theatres[t].id);
            }
        }
    }

    #[test]
    fn storm_drifts_in_winter_only() {
        let d = Data::get();
        let w = d.theatre("winter").unwrap();
        let m = Map::generate(w, 12, 7);
        let (s0, width) = m.storm(0).unwrap();
        assert_eq!(width, 3);
        assert_eq!(m.storm(1).unwrap().0, s0);
        assert_eq!(m.storm(2).unwrap().0, (s0 + 1) % 12);
        let covered = (0..12).filter(|&x| m.in_storm(x, 5)).count();
        assert_eq!(covered, 3);
        let f = Map::generate(d.theatre("forest").unwrap(), 12, 7);
        assert!(f.storm(0).is_none());
        assert!(!f.in_storm(0, 0));
    }

    #[test]
    fn rng_is_fair_enough() {
        let mut r = Rng::new(1);
        let mut counts = [0u32; 6];
        for _ in 0..60_000 {
            counts[r.below(6)] += 1;
        }
        assert!(counts.iter().all(|&c| (9000..11000).contains(&c)));
        for _ in 0..1000 {
            let v = r.range(-2, 2);
            assert!((-2..=2).contains(&v));
        }
    }
}
