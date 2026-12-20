//! The computer opponent. It sees exactly what a human player sees: the
//! public intel about your sector, its own sector, and its ammunition
//! ([`View`] holds nothing else), so it cannot cheat.
//!
//! - EASY fires mostly at random and only sometimes follows up a hit.
//! - NORMAL hunts on a checkerboard, then works around hits.
//! - HARD counts, for every cell, how many ways the remaining vehicles can
//!   still stand on it given the terrain, misses, wrecks, hits, uncertain
//!   results and drone sightings (a probability density). It fires where
//!   a vehicle most likely is, picks cluster shells, drones, barrages and
//!   smoke by that density, and hides its own vehicles in forest and on
//!   hills.
use crate::data::{Ability, Allow, Data, Effect, Level};
use crate::map::{Map, Rng};
use crate::rules::{cells_of, Action, Battle, Board, Intel, Mark, Rules};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Everything the computer may know when it decides.
#[derive(Clone)]
pub struct View {
    pub me: usize,
    pub map: Map,
    pub rules: Rules,
    /// What is known of the enemy sector.
    pub enemy: Intel,
    /// What the enemy knows of ours.
    pub mine_seen: Intel,
    pub board: Option<Board>,
    pub ammo: Vec<Option<u8>>,
    pub barrage: Option<u8>,
    pub turn: u32,
    pub own_turns: u32,
}

impl View {
    pub fn of(b: &Battle, me: usize) -> View {
        View {
            me,
            map: b.map.clone(),
            rules: b.rules.clone(),
            enemy: b.intel[1 - me].clone(),
            mine_seen: b.intel[me].clone(),
            board: b.boards[me].clone(),
            ammo: b.ammo[me].clone(),
            barrage: b.barrage(me).ok(),
            turn: b.turn,
            own_turns: b.log.iter().filter(|e| e.side == me).count() as u32,
        }
    }

    fn left(&self, a: usize) -> u8 {
        self.ammo.get(a).copied().flatten().unwrap_or(u8::MAX)
    }

    fn ammo_with(&self, effect: Effect, min_cells: usize) -> Option<usize> {
        let d = Data::get();
        (1..d.ammo.len()).find(|&a| {
            d.ammo[a].effect == effect && d.ammo[a].pattern.len() >= min_cells && self.left(a) > 0
        })
    }
}

/// Cells of known wrecks.
fn wreck_cells(v: &View) -> Vec<bool> {
    let mut w = vec![false; v.map.n * v.map.n];
    for (i, p) in v.enemy.wrecks.iter().enumerate() {
        if let Some(p) = p {
            for (x, y) in cells_of(v.rules.roster[i], *p) {
                if v.map.inside(x, y) {
                    w[v.map.idx(x, y)] = true;
                }
            }
        }
    }
    w
}

/// For every cell, the weighted number of ways a remaining enemy vehicle
/// can cover it. Cells that cannot be shot get 0.
pub fn density(v: &View) -> Vec<f64> {
    let d = Data::get();
    let n = v.map.n as i32;
    let wrecks = wreck_cells(v);
    let mut dens = vec![0.0f64; (n * n) as usize];
    for (i, &vi) in v.rules.roster.iter().enumerate() {
        if v.enemy.wrecks[i].is_some() {
            continue;
        }
        let veh = &d.vehicles[vi];
        let aa = matches!(veh.ability, Ability::AntiAir { .. });
        for &o in &veh.distinct {
            for y in 0..n {
                'pos: for x in 0..n {
                    let mut w = 1.0f64;
                    for &(cx, cy) in &veh.orients[o] {
                        let (px, py) = (x + cx, y + cy);
                        if px >= n || py >= n {
                            continue 'pos;
                        }
                        let k = v.map.idx(px, py);
                        if wrecks[k] || !d.allowed(vi, v.map.cells[k] as usize) {
                            continue 'pos;
                        }
                        match v.enemy.marks[k] {
                            Mark::Miss | Mark::Clear => continue 'pos,
                            Mark::Hit | Mark::Held => w *= 40.0,
                            Mark::Uncertain => w *= 2.5,
                            Mark::Unknown => {}
                        }
                        if v.enemy.spotted[k] {
                            w *= 6.0;
                        }
                    }
                    if aa {
                        // A drone came down near here: its guard is close.
                        for &(dx, dy) in &v.enemy.drones_down {
                            if veh.orients[o].iter().any(|&(cx, cy)| {
                                (x + cx - dx).abs() <= 2 && (y + cy - dy).abs() <= 2
                            }) {
                                w *= 8.0;
                            }
                        }
                    }
                    for &(cx, cy) in &veh.orients[o] {
                        let k = v.map.idx(x + cx, y + cy);
                        dens[k] += w;
                    }
                }
            }
        }
    }
    for y in 0..n {
        for x in 0..n {
            if !v.enemy.targetable(&v.map, x, y) {
                dens[v.map.idx(x, y)] = 0.0;
            }
        }
    }
    dens
}

fn targets(v: &View) -> Vec<(i32, i32)> {
    let n = v.map.n as i32;
    let mut t = Vec::new();
    for y in 0..n {
        for x in 0..n {
            if v.enemy.targetable(&v.map, x, y) {
                t.push((x, y));
            }
        }
    }
    t
}

/// Hits on vehicles that are not destroyed yet.
fn open_hits(v: &View) -> Vec<(i32, i32)> {
    let wrecks = wreck_cells(v);
    let n = v.map.n as i32;
    let mut h = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let k = v.map.idx(x, y);
            if matches!(v.enemy.marks[k], Mark::Hit | Mark::Held) && !wrecks[k] {
                h.push((x, y));
            }
        }
    }
    h
}

fn best_cells(v: &View, dens: &[f64], k: usize, rng: &mut Rng) -> Vec<(i32, i32)> {
    let mut cells: Vec<((i32, i32), f64)> = targets(v)
        .into_iter()
        .map(|(x, y)| {
            (
                (x, y),
                dens[v.map.idx(x, y)] + rng.below(1000) as f64 * 1e-9,
            )
        })
        .collect();
    cells.sort_by(|a, b| b.1.total_cmp(&a.1));
    cells.into_iter().take(k).map(|c| c.0).collect()
}

/// The best centre for a pattern ammunition, with its summed density.
fn best_pattern(v: &View, dens: &[f64], ammo: usize, avoid_aa: bool) -> Option<((i32, i32), f64)> {
    let d = Data::get();
    let a = &d.ammo[ammo];
    let n = v.map.n as i32;
    let mut best: Option<((i32, i32), f64)> = None;
    for y in 0..n {
        for x in 0..n {
            if avoid_aa
                && v.enemy
                    .drones_down
                    .iter()
                    .any(|&(dx, dy)| (dx - x).abs() <= 3 && (dy - y).abs() <= 3)
            {
                continue;
            }
            let mut s = 0.0;
            let mut fresh = 0;
            for &(px, py) in &a.pattern {
                let (cx, cy) = (x + px, y + py);
                if !v.map.inside(cx, cy) {
                    continue;
                }
                let k = v.map.idx(cx, cy);
                let t = &d.terrain[v.map.cells[k] as usize];
                if a.effect == Effect::Damage && t.cover && (px, py) != (0, 0) {
                    continue;
                }
                if a.effect == Effect::Reveal {
                    if v.enemy.marks[k] == Mark::Unknown
                        && !v.enemy.spotted[k]
                        && t.vehicles != Allow::None
                    {
                        fresh += 1;
                        s += dens[k];
                    }
                } else {
                    s += dens[k];
                }
            }
            if a.effect == Effect::Reveal && fresh < 5 {
                continue;
            }
            if best.is_none_or(|b| s > b.1) {
                best = Some(((x, y), s));
            }
        }
    }
    best
}

/// Smoke over our most exposed vehicle, if any is hit but alive.
fn smoke_spot(v: &View) -> Option<(i32, i32)> {
    let b = v.board.as_ref()?;
    let n = v.map.n as i32;
    let turn = v.turn;
    for (i, p) in b.fleet.iter().enumerate() {
        if !b.alive(&v.map, &v.rules, i) {
            continue;
        }
        let cells = cells_of(v.rules.roster[i], *p);
        let hit = cells.iter().any(|&(x, y)| {
            matches!(
                v.mine_seen.marks[v.map.idx(x, y)],
                Mark::Hit | Mark::Held | Mark::Uncertain
            ) || v.mine_seen.spotted[v.map.idx(x, y)]
        });
        let covered = cells
            .iter()
            .all(|&(x, y)| b.smoke.iter().any(|s| s.covers(x, y, turn + 1)));
        if hit && !covered {
            // The middle of the vehicle, kept inside the map.
            let (sx, sy) = cells.iter().fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1));
            let k = cells.len() as i32;
            return Some(((sx / k).clamp(1, n - 2), (sy / k).clamp(1, n - 2)));
        }
    }
    None
}

/// Decide the computer's action.
pub fn choose(v: &View, level: Level, rng: &mut Rng) -> Action {
    let dens = density(v);
    let hits = open_hits(v);
    let shell = |c: (i32, i32)| Action::Fire {
        ammo: 0,
        x: c.0,
        y: c.1,
    };
    let all = targets(v);
    if all.is_empty() {
        // Nothing left to aim at (cannot happen in a running battle).
        return shell((0, 0));
    }
    let smoke = v.ammo_with(Effect::Smoke, 1);
    let drone = v.ammo_with(Effect::Reveal, 1);
    let cluster = v.ammo_with(Effect::Damage, 2);

    // Cover a damaged vehicle with smoke.
    let smoke_chance = match level {
        Level::Easy => 80,
        Level::Normal => 350,
        Level::Hard => 700,
    };
    if let (Some(s), Some(spot)) = (smoke, smoke_spot(v)) {
        if rng.chance(smoke_chance) {
            return Action::Fire {
                ammo: s,
                x: spot.0,
                y: spot.1,
            };
        }
    }

    match level {
        Level::Easy => {
            if let Some(c) = cluster {
                if rng.chance(120) {
                    let p = all[rng.below(all.len())];
                    return Action::Fire {
                        ammo: c,
                        x: p.0,
                        y: p.1,
                    };
                }
            }
            if let Some(dr) = drone {
                if rng.chance(80) {
                    let p = all[rng.below(all.len())];
                    return Action::Fire {
                        ammo: dr,
                        x: p.0,
                        y: p.1,
                    };
                }
            }
            if !hits.is_empty() && rng.chance(450) {
                let mut near: Vec<(i32, i32)> = Vec::new();
                for &(x, y) in &hits {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        if v.enemy.targetable(&v.map, x + dx, y + dy) {
                            near.push((x + dx, y + dy));
                        }
                    }
                }
                if !near.is_empty() {
                    return shell(near[rng.below(near.len())]);
                }
            }
            shell(all[rng.below(all.len())])
        }
        Level::Normal => {
            // Finish a vehicle we hit; a barrage when the guns are ready.
            if !hits.is_empty() {
                let mut near: Vec<((i32, i32), f64)> = Vec::new();
                for &(x, y) in &hits {
                    for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (cx, cy) = (x + dx, y + dy);
                        if v.enemy.targetable(&v.map, cx, cy) {
                            near.push(((cx, cy), dens[v.map.idx(cx, cy)]));
                        }
                    }
                }
                near.sort_by(|a, b| b.1.total_cmp(&a.1));
                near.dedup_by(|a, b| a.0 == b.0);
                if let Some(shots) = v.barrage {
                    if near.len() >= shots as usize && rng.chance(600) {
                        return Action::Barrage {
                            cells: near.iter().take(shots as usize).map(|c| c.0).collect(),
                        };
                    }
                }
                if let Some(c) = near.first() {
                    return shell(c.0);
                }
            }
            if let Some(dr) = drone {
                if v.own_turns % 5 == 2 && rng.chance(600) {
                    if let Some((c, _)) = best_pattern(v, &dens, dr, false) {
                        return Action::Fire {
                            ammo: dr,
                            x: c.0,
                            y: c.1,
                        };
                    }
                }
            }
            if let Some(cl) = cluster {
                if rng.chance(220) {
                    if let Some((c, _)) = best_pattern(v, &dens, cl, false) {
                        return Action::Fire {
                            ammo: cl,
                            x: c.0,
                            y: c.1,
                        };
                    }
                }
            }
            // Hunt on a checkerboard, nudged by the density.
            let parity: Vec<(i32, i32)> = all
                .iter()
                .copied()
                .filter(|&(x, y)| (x + y) % 2 == (v.me as i32 % 2))
                .collect();
            let pool = if parity.is_empty() { &all } else { &parity };
            let top: Vec<((i32, i32), f64)> = {
                let mut p: Vec<((i32, i32), f64)> = pool
                    .iter()
                    .map(|&c| (c, dens[v.map.idx(c.0, c.1)]))
                    .collect();
                p.sort_by(|a, b| b.1.total_cmp(&a.1));
                p.into_iter().take(6).collect()
            };
            shell(top[rng.below(top.len())].0)
        }
        Level::Hard => {
            // A known armoured hit first: one more shell finishes it.
            let held: Vec<(i32, i32)> = all
                .iter()
                .copied()
                .filter(|&(x, y)| v.enemy.marks[v.map.idx(x, y)] == Mark::Held)
                .collect();
            let best = best_cells(v, &dens, 3, rng);
            let top = dens[v.map.idx(best[0].0, best[0].1)];
            if let Some(shots) = v.barrage {
                let cells = best_cells(v, &dens, shots as usize, rng);
                if cells.len() == shots as usize && (!hits.is_empty() || v.own_turns > 2) {
                    return Action::Barrage { cells };
                }
            }
            if let Some(&h) = held.first() {
                return shell(h);
            }
            if hits.is_empty() {
                if let Some(dr) = drone {
                    if v.own_turns % 4 == 1 {
                        if let Some((c, _)) = best_pattern(v, &dens, dr, true) {
                            return Action::Fire {
                                ammo: dr,
                                x: c.0,
                                y: c.1,
                            };
                        }
                    }
                }
            }
            if let Some(cl) = cluster {
                if let Some((c, s)) = best_pattern(v, &dens, cl, false) {
                    if s >= top * 2.4 {
                        return Action::Fire {
                            ammo: cl,
                            x: c.0,
                            y: c.1,
                        };
                    }
                }
            }
            shell(best[0])
        }
    }
}

/// Where the computer hides its vehicles.
pub fn place(map: &Map, rules: &Rules, level: Level, rng: &mut Rng) -> Vec<crate::rules::Placed> {
    let smart = level != Level::Easy;
    crate::rules::auto_place(map, rules, rng, smart, &[])
        .or_else(|| crate::rules::auto_place(map, rules, rng, false, &[]))
        .expect("a map always has room for its roster")
}

/// The computer thinking in a background thread, so the screen never
/// waits for it.
pub struct Worker {
    rx: Receiver<Action>,
}

impl Worker {
    pub fn start(view: View, level: Level, seed: u64, wake: Arc<dyn Fn() + Send + Sync>) -> Worker {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut rng = Rng::new(seed);
            let a = choose(&view, level, &mut rng);
            let _ = tx.send(a);
            wake();
        });
        Worker { rx }
    }

    pub fn poll(&self) -> Option<Action> {
        self.rx.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Data;

    /// Play a whole local battle between two computers; returns (winner,
    /// actions taken by each side).
    fn duel(a: Level, b: Level, seed: u64, size_n: usize, theatre: &str) -> (usize, [u32; 2]) {
        let d = Data::get();
        let t = d.theatre(theatre).unwrap();
        let rules = Rules::new(d.size_of(size_n).unwrap(), t, &d.unlockable());
        let map = crate::rules::playable_map(&rules, seed);
        let mut rng = Rng::new(seed ^ 77);
        let mut battle = Battle::new(rules, map, (seed % 2) as usize);
        for s in 0..2 {
            let f = place(&battle.map, &battle.rules, [a, b][s], &mut rng);
            battle.boards[s] = Some(Board::new(&battle.map, &battle.rules, f).unwrap());
        }
        let mut count = [0u32; 2];
        let mut guard = 0;
        while !battle.over() {
            let side = battle.to_move();
            let v = View::of(&battle, side);
            let act = choose(&v, [a, b][side], &mut rng);
            battle
                .play(side, act.clone())
                .unwrap_or_else(|e| panic!("illegal computer action {act:?}: {e}"));
            count[side] += 1;
            guard += 1;
            assert!(guard < 2000, "the battle never ends");
        }
        (battle.winner.unwrap(), count)
    }

    #[test]
    fn computers_finish_legal_battles_everywhere() {
        let d = Data::get();
        for (i, t) in d.theatres.iter().enumerate() {
            for (j, &n) in [8usize, 10, 12, 14].iter().enumerate() {
                let lv = Level::ALL[(i + j) % 3];
                duel(lv, Level::Hard, (i * 10 + j) as u64, n, &t.id);
            }
        }
    }

    /// Actions one level needs to destroy a whole fleet that never fires
    /// back.
    fn solo(level: Level, seed: u64) -> u32 {
        let d = Data::get();
        let rules = Rules::new(d.size_of(10).unwrap(), 0, &[]);
        let map = crate::rules::playable_map(&rules, seed);
        let mut rng = Rng::new(seed);
        let mut b = Battle::new(rules, map, 0);
        let f = place(&b.map, &b.rules, Level::Normal, &mut rng);
        b.boards[1] = Some(Board::new(&b.map, &b.rules, f).unwrap());
        let mut n = 0;
        while !b.over() {
            let a = choose(&View::of(&b, 0), level, &mut rng);
            b.play(0, a).unwrap();
            b.turn += 1; // the other side passes
            n += 1;
            assert!(n < 200);
        }
        n
    }

    #[test]
    fn harder_levels_need_fewer_shots_and_win() {
        let games = 30;
        let total = |l: Level| (0..games).map(|s| solo(l, 500 + s)).sum::<u32>();
        let (e, n, h) = (total(Level::Easy), total(Level::Normal), total(Level::Hard));
        assert!(h < n && n < e, "easy {e}, normal {n}, hard {h}");
        let mut hard_wins = 0;
        for s in 0..20 {
            let (w, _) = duel(Level::Hard, Level::Easy, 1000 + s, 10, "forest");
            if w == 0 {
                hard_wins += 1;
            }
        }
        assert!(hard_wins >= 16, "hard won only {hard_wins} of 20");
    }

    #[test]
    fn density_follows_hits_and_respects_terrain() {
        let d = Data::get();
        let rules = Rules::new(d.size_of(10).unwrap(), 0, &[]);
        let mut map = Map::generate(0, 10, 3);
        let open = d.terrain.iter().position(|t| t.id == "open").unwrap() as u8;
        let water = d.terrain.iter().position(|t| t.id == "water").unwrap() as u8;
        map.cells.fill(open);
        let k = map.idx(9, 9);
        map.cells[k] = water;
        let mut b = Battle::new(rules, map, 0);
        let f = crate::rules::auto_place(&b.map, &b.rules, &mut Rng::new(1), false, &[]).unwrap();
        b.boards[1] = Some(Board::new(&b.map, &b.rules, f.clone()).unwrap());
        // Pretend a hit at E5.
        let k = b.map.idx(4, 4);
        b.intel[1].marks[k] = Mark::Hit;
        let v = View::of(&b, 0);
        let dens = density(&v);
        assert_eq!(dens[b.map.idx(9, 9)], 0.0, "water");
        assert_eq!(dens[k], 0.0, "already hit");
        let near = dens[b.map.idx(5, 4)];
        let far = dens[b.map.idx(0, 9)];
        assert!(near > far * 5.0, "{near} vs {far}");
        let mut rng = Rng::new(5);
        let a = choose(&v, Level::Hard, &mut rng);
        assert!(
            a.cells()
                .iter()
                .any(|&(x, y, _)| (x - 4).abs() + (y - 4).abs() == 1),
            "aims next to the hit: {a:?}"
        );
    }

    #[test]
    fn worker_answers_in_the_background() {
        let d = Data::get();
        let rules = Rules::new(d.size_of(8).unwrap(), 0, &[]);
        let map = crate::rules::playable_map(&rules, 9);
        let b = Battle::new(rules, map, 0);
        let w = Worker::start(View::of(&b, 0), Level::Hard, 1, Arc::new(|| {}));
        let t = std::time::Instant::now();
        loop {
            if let Some(a) = w.poll() {
                assert!(b.check(0, &a).is_ok());
                break;
            }
            assert!(t.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
