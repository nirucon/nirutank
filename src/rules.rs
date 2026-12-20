//! The rules: placing vehicles, firing, what a shot shows, and who wins.
//!
//! Each side owns a [`Board`] (where its vehicles really stand, and the
//! damage they took) and answers shots at it with an [`Outcome`]. The
//! other side only ever sees outcomes, which it keeps as [`Intel`]. In a
//! network game a side never holds the opponent's board: it sends its
//! actions and gets outcomes back, and at the end the opponent reveals its
//! placement, which [`verify_reveal`] checks against every answer it gave.
//!
//! Everything here is deterministic: the same placement, map and actions
//! always give the same outcomes on both computers.
use crate::data::{Ability, Data, Effect};
use crate::hash::{hex, sha256};
use crate::map::{Map, Rng};
use serde::{Deserialize, Serialize};

/// What a game is played with: board size, theatre and the vehicles each
/// side hides (the size's roster plus the chosen extras).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    pub size: usize,
    pub theatre: usize,
    pub extras: Vec<usize>,
    pub roster: Vec<usize>,
    pub n: usize,
}

impl Rules {
    pub fn new(size: usize, theatre: usize, extras: &[usize]) -> Rules {
        let d = Data::get();
        let s = &d.sizes[size];
        let mut extras = extras.to_vec();
        extras.sort_unstable();
        extras.dedup();
        let mut roster = s.roster.clone();
        roster.extend(&extras);
        Rules {
            size,
            theatre,
            extras,
            roster,
            n: s.n,
        }
    }

    /// The starting ammunition (index by ammo; `None` = unlimited).
    pub fn ammo(&self) -> Vec<Option<u8>> {
        Data::get().sizes[self.size].ammo.clone()
    }

    pub fn total_cells(&self) -> usize {
        let d = Data::get();
        self.roster.iter().map(|&v| d.vehicles[v].len()).sum()
    }
}

/// Where a vehicle stands: the top-left of its orientation's bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub o: u8,
}

/// The cells of vehicle `v` placed at `p`.
pub fn cells_of(v: usize, p: Placed) -> Vec<(i32, i32)> {
    Data::get().vehicles[v].orients[(p.o % 4) as usize]
        .iter()
        .map(|&(x, y)| (p.x + x, p.y + y))
        .collect()
}

/// Can vehicle `v` stand at `p` on `map` (terrain only)?
pub fn fits(map: &Map, v: usize, p: Placed) -> bool {
    let d = Data::get();
    cells_of(v, p)
        .into_iter()
        .all(|(x, y)| map.inside(x, y) && d.allowed(v, map.terrain(x, y)))
}

/// Can roster vehicle `i` stand at `p`, given the others already placed?
pub fn can_place(map: &Map, rules: &Rules, fleet: &[Option<Placed>], i: usize, p: Placed) -> bool {
    if !fits(map, rules.roster[i], p) {
        return false;
    }
    let mine = cells_of(rules.roster[i], p);
    fleet.iter().enumerate().all(|(j, q)| match q {
        Some(q) if j != i => cells_of(rules.roster[j], *q)
            .iter()
            .all(|c| !mine.contains(c)),
        _ => true,
    })
}

/// Check a complete placement.
pub fn fleet_ok(map: &Map, rules: &Rules, fleet: &[Placed]) -> Result<(), String> {
    if fleet.len() != rules.roster.len() {
        return Err(format!(
            "{} vehicles placed, {} expected",
            fleet.len(),
            rules.roster.len()
        ));
    }
    let mut seen = vec![false; map.n * map.n];
    for (i, p) in fleet.iter().enumerate() {
        if p.o > 3 {
            return Err("bad orientation".into());
        }
        if !fits(map, rules.roster[i], *p) {
            return Err(format!("vehicle {i} stands where it cannot"));
        }
        for (x, y) in cells_of(rules.roster[i], *p) {
            let k = map.idx(x, y);
            if seen[k] {
                return Err(format!("vehicles overlap at {}", coord(x, y)));
            }
            seen[k] = true;
        }
    }
    Ok(())
}

/// "C7": the column letter and row number players see.
pub fn coord(x: i32, y: i32) -> String {
    format!("{}{}", (b'A' + x.clamp(0, 25) as u8) as char, y + 1)
}

/// Place every vehicle at random. With `smart`, try many placements and
/// keep one that hides in forest and on hills and keeps vehicles apart.
/// `fixed` keeps vehicles that are already placed.
pub fn auto_place(
    map: &Map,
    rules: &Rules,
    rng: &mut Rng,
    smart: bool,
    fixed: &[Option<Placed>],
) -> Option<Vec<Placed>> {
    let tries = if smart { 60 } else { 1 };
    let mut best: Option<(i64, Vec<Placed>)> = None;
    for _ in 0..tries {
        let Some(f) = random_fleet(map, rules, rng, fixed) else {
            continue;
        };
        let score = if smart {
            placement_score(map, rules, &f, rng)
        } else {
            0
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, f));
        }
    }
    best.map(|(_, f)| f)
}

/// A map of the rules' theatre and size on which the whole roster fits.
/// Both players of a network game make the same one from the seed.
pub fn playable_map(rules: &Rules, seed: u64) -> Map {
    let mut s = seed;
    for _ in 0..64 {
        let m = Map::generate(rules.theatre, rules.n, s);
        let mut rng = Rng::new(s ^ 0x5eed);
        if random_fleet(&m, rules, &mut rng, &[]).is_some() {
            return m;
        }
        s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
    }
    Map::generate(rules.theatre, rules.n, s)
}

fn random_fleet(
    map: &Map,
    rules: &Rules,
    rng: &mut Rng,
    fixed: &[Option<Placed>],
) -> Option<Vec<Placed>> {
    let d = Data::get();
    // Biggest first: they are the hardest to fit.
    let mut order: Vec<usize> = (0..rules.roster.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(d.vehicles[rules.roster[i]].len()));
    for _attempt in 0..60 {
        let mut fleet: Vec<Option<Placed>> = (0..rules.roster.len())
            .map(|i| fixed.get(i).copied().flatten())
            .collect();
        let mut ok = true;
        for &i in &order {
            if fleet[i].is_some() {
                continue;
            }
            let mut spots = Vec::new();
            for o in 0..4u8 {
                for y in 0..map.n as i32 {
                    for x in 0..map.n as i32 {
                        let p = Placed { x, y, o };
                        if can_place(map, rules, &fleet, i, p) {
                            spots.push(p);
                        }
                    }
                }
            }
            if spots.is_empty() {
                ok = false;
                break;
            }
            fleet[i] = Some(spots[rng.below(spots.len())]);
        }
        if ok {
            return Some(fleet.into_iter().map(|p| p.expect("placed")).collect());
        }
    }
    None
}

fn placement_score(map: &Map, rules: &Rules, fleet: &[Placed], rng: &mut Rng) -> i64 {
    let d = Data::get();
    let n = map.n as i32;
    let mut owner = vec![-1i32; map.n * map.n];
    let mut score: i64 = 0;
    for (i, p) in fleet.iter().enumerate() {
        for (x, y) in cells_of(rules.roster[i], *p) {
            owner[map.idx(x, y)] = i as i32;
            let t = &d.terrain[map.terrain(x, y)];
            if t.hides {
                score += 3;
            }
            if t.armour > 1 {
                score += 3;
            }
            if t.cover {
                score += 1;
            }
        }
    }
    // Vehicles touching each other are found together.
    for y in 0..n {
        for x in 0..n {
            let o = owner[map.idx(x, y)];
            if o < 0 {
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if map.inside(nx, ny) {
                    let q = owner[map.idx(nx, ny)];
                    if q >= 0 && q != o {
                        score -= 4;
                    }
                }
            }
        }
    }
    score * 8 + rng.below(8) as i64
}

/// One turn's action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Use ammunition `ammo` aimed at (x, y): at the enemy sector, or at
    /// your own for smoke.
    Fire { ammo: usize, x: i32, y: i32 },
    /// An artillery barrage: one shell at each cell.
    Barrage { cells: Vec<(i32, i32)> },
}

impl Action {
    pub fn effect(&self) -> Effect {
        match self {
            Action::Fire { ammo, .. } => Data::get().ammo[*ammo].effect,
            Action::Barrage { .. } => Effect::Damage,
        }
    }

    /// Every cell the action touches, with whether it is an aimed cell
    /// (a direct hit) or splash. Cells may lie outside the map.
    pub fn cells(&self) -> Vec<(i32, i32, bool)> {
        match self {
            Action::Fire { ammo, x, y } => Data::get().ammo[*ammo]
                .pattern
                .iter()
                .map(|&(dx, dy)| (x + dx, y + dy, dx == 0 && dy == 0))
                .collect(),
            Action::Barrage { cells } => cells.iter().map(|&(x, y)| (x, y, true)).collect(),
        }
    }
}

/// What one cell showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellRes {
    /// Nothing there.
    Miss,
    /// A vehicle cell destroyed (or already destroyed).
    Hit,
    /// A vehicle was hit, but its armour or the hill held: one more.
    Held,
    /// Forest, smoke or storm hid the result.
    Uncertain,
    /// Ruins kept the splash off; nothing is known.
    Cover,
    /// The drone saw a vehicle.
    Spotted,
    /// The drone saw nothing.
    Clear,
    /// The drone could not see (smoke or storm).
    Hidden,
    /// Into the water.
    Splash,
}

impl CellRes {
    pub const ALL: [CellRes; 9] = [
        CellRes::Miss,
        CellRes::Hit,
        CellRes::Held,
        CellRes::Uncertain,
        CellRes::Cover,
        CellRes::Spotted,
        CellRes::Clear,
        CellRes::Hidden,
        CellRes::Splash,
    ];

    pub fn code(self) -> char {
        match self {
            CellRes::Miss => 'm',
            CellRes::Hit => 'h',
            CellRes::Held => 'a',
            CellRes::Uncertain => 'u',
            CellRes::Cover => 'c',
            CellRes::Spotted => 's',
            CellRes::Clear => 'e',
            CellRes::Hidden => 'n',
            CellRes::Splash => 'w',
        }
    }

    pub fn from_code(c: char) -> Option<CellRes> {
        CellRes::ALL.into_iter().find(|r| r.code() == c)
    }
}

/// The answer to an action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub cells: Vec<(i32, i32, CellRes)>,
    /// Vehicles destroyed by this action: roster index and placement.
    pub destroyed: Vec<(usize, Placed)>,
    /// Anti-air shot the drone down.
    pub drone_down: bool,
}

/// A smoke screen on a sector, active for actions before `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Smoke {
    pub x: i32,
    pub y: i32,
    pub ammo: usize,
    pub until: u32,
}

impl Smoke {
    pub fn covers(&self, x: i32, y: i32, turn: u32) -> bool {
        turn < self.until
            && Data::get().ammo[self.ammo]
                .pattern
                .iter()
                .any(|&(dx, dy)| self.x + dx == x && self.y + dy == y)
    }
}

/// A side's sector as it really is: placement, damage, scorched forest and
/// smoke. Only its owner has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub fleet: Vec<Placed>,
    /// Roster index per cell, -1 for none.
    pub occ: Vec<i16>,
    pub dmg: Vec<u8>,
    pub scorched: Vec<bool>,
    pub smoke: Vec<Smoke>,
}

impl Board {
    pub fn new(map: &Map, rules: &Rules, fleet: Vec<Placed>) -> Result<Board, String> {
        fleet_ok(map, rules, &fleet)?;
        let mut occ = vec![-1i16; map.n * map.n];
        for (i, p) in fleet.iter().enumerate() {
            for (x, y) in cells_of(rules.roster[i], *p) {
                occ[map.idx(x, y)] = i as i16;
            }
        }
        Ok(Board {
            fleet,
            occ,
            dmg: vec![0; map.n * map.n],
            scorched: vec![false; map.n * map.n],
            smoke: Vec::new(),
        })
    }

    fn armour(&self, map: &Map, rules: &Rules, k: usize) -> u8 {
        let d = Data::get();
        let t = d.terrain[map.cells[k] as usize].armour;
        let v = match self.occ[k] {
            i if i >= 0 => d.vehicles[rules.roster[i as usize]].armour,
            _ => 1,
        };
        t.max(v)
    }

    pub fn cell_destroyed(&self, map: &Map, rules: &Rules, k: usize) -> bool {
        self.occ[k] >= 0 && self.dmg[k] >= self.armour(map, rules, k)
    }

    pub fn alive(&self, map: &Map, rules: &Rules, i: usize) -> bool {
        cells_of(rules.roster[i], self.fleet[i])
            .into_iter()
            .any(|(x, y)| !self.cell_destroyed(map, rules, map.idx(x, y)))
    }

    fn hidden(&self, map: &Map, x: i32, y: i32, turn: u32) -> bool {
        map.in_storm(x, turn) || self.smoke.iter().any(|s| s.covers(x, y, turn))
    }

    /// Answer an enemy action fired during action number `turn`.
    pub fn resolve(&mut self, map: &Map, rules: &Rules, action: &Action, turn: u32) -> Outcome {
        let d = Data::get();
        let mut out = Outcome::default();
        match action.effect() {
            Effect::Smoke => {}
            Effect::Reveal => {
                let cells: Vec<(i32, i32)> = action
                    .cells()
                    .into_iter()
                    .filter(|&(x, y, _)| map.inside(x, y))
                    .map(|(x, y, _)| (x, y))
                    .collect();
                // Anti-air guarding any of the cells shoots the drone down.
                for (i, &v) in rules.roster.iter().enumerate() {
                    if let Ability::AntiAir { range } = d.vehicles[v].ability {
                        if !self.alive(map, rules, i) {
                            continue;
                        }
                        let guard = cells_of(v, self.fleet[i]);
                        let r = range as i32;
                        if cells.iter().any(|&(x, y)| {
                            guard
                                .iter()
                                .any(|&(gx, gy)| (gx - x).abs() <= r && (gy - y).abs() <= r)
                        }) {
                            out.drone_down = true;
                            return out;
                        }
                    }
                }
                for (x, y) in cells {
                    let k = map.idx(x, y);
                    let r = if self.hidden(map, x, y, turn) {
                        CellRes::Hidden
                    } else if self.occ[k] >= 0 {
                        if self.cell_destroyed(map, rules, k) {
                            CellRes::Hit
                        } else {
                            CellRes::Spotted
                        }
                    } else {
                        CellRes::Clear
                    };
                    out.cells.push((x, y, r));
                }
            }
            Effect::Damage => {
                let before: Vec<bool> = (0..rules.roster.len())
                    .map(|i| self.alive(map, rules, i))
                    .collect();
                for (x, y, direct) in action.cells() {
                    if !map.inside(x, y) {
                        continue;
                    }
                    let k = map.idx(x, y);
                    let t = &d.terrain[map.cells[k] as usize];
                    let veiled = (t.hides && !self.scorched[k]) || self.hidden(map, x, y, turn);
                    let r = if t.vehicles == crate::data::Allow::None {
                        CellRes::Splash
                    } else if t.cover && !direct {
                        CellRes::Cover
                    } else if self.occ[k] >= 0 {
                        if !self.cell_destroyed(map, rules, k) {
                            self.dmg[k] = self.dmg[k].saturating_add(1);
                        }
                        if veiled {
                            CellRes::Uncertain
                        } else if self.cell_destroyed(map, rules, k) {
                            CellRes::Hit
                        } else {
                            CellRes::Held
                        }
                    } else if veiled {
                        CellRes::Uncertain
                    } else {
                        CellRes::Miss
                    };
                    if t.hides {
                        self.scorched[k] = true;
                    }
                    out.cells.push((x, y, r));
                }
                for (i, was) in before.into_iter().enumerate() {
                    if was && !self.alive(map, rules, i) {
                        out.destroyed.push((i, self.fleet[i]));
                    }
                }
            }
        }
        out
    }
}

/// What the enemy sees of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    Unknown,
    Miss,
    Hit,
    Held,
    Uncertain,
    Clear,
}

/// What one side knows about the other's sector (public knowledge: both
/// players can compute it from the actions and outcomes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intel {
    pub marks: Vec<Mark>,
    pub spotted: Vec<bool>,
    pub scorched: Vec<bool>,
    pub smoke: Vec<Smoke>,
    /// Per roster vehicle: where its wreck lies, once destroyed.
    pub wrecks: Vec<Option<Placed>>,
    /// Drones shot down: where they were aimed.
    pub drones_down: Vec<(i32, i32)>,
}

impl Intel {
    pub fn new(n: usize, vehicles: usize) -> Intel {
        Intel {
            marks: vec![Mark::Unknown; n * n],
            spotted: vec![false; n * n],
            scorched: vec![false; n * n],
            smoke: Vec::new(),
            wrecks: vec![None; vehicles],
            drones_down: Vec::new(),
        }
    }

    pub fn destroyed(&self) -> usize {
        self.wrecks.iter().filter(|w| w.is_some()).count()
    }

    pub fn all_destroyed(&self) -> bool {
        self.wrecks.iter().all(|w| w.is_some())
    }

    /// Learn from an action and its outcome.
    pub fn apply(&mut self, map: &Map, rules: &Rules, action: &Action, out: &Outcome) {
        let d = Data::get();
        if action.effect() == Effect::Damage {
            for (x, y, _) in action.cells() {
                if map.inside(x, y) && d.terrain[map.terrain(x, y)].hides {
                    let k = map.idx(x, y);
                    self.scorched[k] = true;
                }
            }
        }
        if out.drone_down {
            if let Action::Fire { x, y, .. } = action {
                self.drones_down.push((*x, *y));
            }
        }
        for &(x, y, r) in &out.cells {
            if !map.inside(x, y) {
                continue;
            }
            let k = map.idx(x, y);
            let m = self.marks[k];
            self.marks[k] = match r {
                CellRes::Miss | CellRes::Splash => Mark::Miss,
                CellRes::Hit => Mark::Hit,
                CellRes::Held if m != Mark::Hit => Mark::Held,
                CellRes::Uncertain if matches!(m, Mark::Unknown | Mark::Clear) => Mark::Uncertain,
                CellRes::Clear if m == Mark::Unknown => Mark::Clear,
                CellRes::Spotted => {
                    self.spotted[k] = true;
                    if m == Mark::Clear {
                        Mark::Unknown
                    } else {
                        m
                    }
                }
                _ => m,
            };
        }
        for &(i, p) in &out.destroyed {
            if i < self.wrecks.len() {
                self.wrecks[i] = Some(p);
                for (x, y) in cells_of(rules.roster[i], p) {
                    if map.inside(x, y) {
                        let k = map.idx(x, y);
                        self.marks[k] = Mark::Hit;
                    }
                }
            }
        }
    }

    /// The roster vehicle whose wreck covers (x, y), if any.
    pub fn wreck_at(&self, rules: &Rules, x: i32, y: i32) -> Option<usize> {
        self.wrecks.iter().enumerate().find_map(|(i, w)| {
            w.filter(|p| cells_of(rules.roster[i], *p).contains(&(x, y)))
                .map(|_| i)
        })
    }

    /// May a shell be aimed at (x, y)? Not at water, nor at a cell whose
    /// result is already known.
    pub fn targetable(&self, map: &Map, x: i32, y: i32) -> bool {
        if !map.inside(x, y) {
            return false;
        }
        let d = Data::get();
        if d.terrain[map.terrain(x, y)].vehicles == crate::data::Allow::None {
            return false;
        }
        matches!(
            self.marks[map.idx(x, y)],
            Mark::Unknown | Mark::Held | Mark::Uncertain
        )
    }
}

/// One played action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub turn: u32,
    pub side: usize,
    pub action: Action,
    pub outcome: Outcome,
}

/// A whole game.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Battle {
    pub rules: Rules,
    pub map: Map,
    /// The sectors this computer knows (both in local games, its own in
    /// network games).
    pub boards: [Option<Board>; 2],
    /// `intel[s]`: what is known about side `s`'s sector.
    pub intel: [Intel; 2],
    pub ammo: [Vec<Option<u8>>; 2],
    pub cooldown: [u8; 2],
    pub turn: u32,
    pub first: usize,
    pub log: Vec<LogEntry>,
    pub winner: Option<usize>,
    pub resigned: Option<usize>,
}

impl Battle {
    pub fn new(rules: Rules, map: Map, first: usize) -> Battle {
        let n = rules.n;
        let v = rules.roster.len();
        let ammo = rules.ammo();
        Battle {
            map,
            boards: [None, None],
            intel: [Intel::new(n, v), Intel::new(n, v)],
            ammo: [ammo.clone(), ammo],
            cooldown: [0, 0],
            turn: 0,
            first: first % 2,
            log: Vec::new(),
            winner: None,
            resigned: None,
            rules,
        }
    }

    pub fn to_move(&self) -> usize {
        (self.first + self.turn as usize) % 2
    }

    pub fn over(&self) -> bool {
        self.winner.is_some()
    }

    /// Ammunition left of kind `a` (`None` = unlimited).
    pub fn left(&self, side: usize, a: usize) -> Option<u8> {
        self.ammo[side].get(a).copied().flatten()
    }

    /// The barrage `side` may fire now: (shots), or why not.
    pub fn barrage(&self, side: usize) -> Result<u8, &'static str> {
        let d = Data::get();
        let mut has = false;
        for (i, &v) in self.rules.roster.iter().enumerate() {
            if let Ability::Barrage { shots, .. } = d.vehicles[v].ability {
                has = true;
                if self.intel[side].wrecks[i].is_none() {
                    if self.cooldown[side] > 0 {
                        return Err("RELOADING");
                    }
                    return Ok(shots);
                }
            }
        }
        Err(if has {
            "ARTILLERY LOST"
        } else {
            "NO ARTILLERY"
        })
    }

    /// May `side` take `action` now? (Only public facts are checked, so
    /// both computers of a network game agree.)
    pub fn check(&self, side: usize, action: &Action) -> Result<(), String> {
        if self.over() {
            return Err("the battle is over".into());
        }
        if side != self.to_move() {
            return Err("out of turn".into());
        }
        let d = Data::get();
        let enemy = &self.intel[1 - side];
        match action {
            Action::Fire { ammo, x, y } => {
                let a = d.ammo.get(*ammo).ok_or("unknown ammunition")?;
                if self.left(side, *ammo) == Some(0) {
                    return Err(format!("no {} left", a.name));
                }
                if !self.map.inside(*x, *y) {
                    return Err("aimed outside the map".into());
                }
                if a.effect == Effect::Damage
                    && a.pattern.len() == 1
                    && !enemy.targetable(&self.map, *x, *y)
                {
                    return Err(format!("{} is already known", coord(*x, *y)));
                }
            }
            Action::Barrage { cells } => {
                let shots = self.barrage(side).map_err(|e| e.to_string())?;
                if cells.len() != shots as usize {
                    return Err(format!("a barrage is {shots} shells"));
                }
                for (i, &(x, y)) in cells.iter().enumerate() {
                    if !enemy.targetable(&self.map, x, y) {
                        return Err(format!("{} is not a target", coord(x, y)));
                    }
                    if cells[..i].contains(&(x, y)) {
                        return Err("the same cell twice".into());
                    }
                }
            }
        }
        Ok(())
    }

    /// The sector an action lands on: smoke on your own, the rest on the
    /// enemy's.
    pub fn defender(side: usize, action: &Action) -> usize {
        if action.effect() == Effect::Smoke {
            side
        } else {
            1 - side
        }
    }

    /// Resolve an action on the defending board this computer holds.
    pub fn resolve(&mut self, side: usize, action: &Action) -> Option<Outcome> {
        let def = Battle::defender(side, action);
        if action.effect() == Effect::Smoke {
            return Some(Outcome::default());
        }
        let turn = self.turn;
        let (map, rules) = (&self.map, &self.rules);
        self.boards[def]
            .as_mut()
            .map(|b| b.resolve(map, rules, action, turn))
    }

    /// Record an action and its outcome: ammunition, smoke, intel, turn.
    pub fn commit(&mut self, side: usize, action: Action, outcome: Outcome) {
        let d = Data::get();
        match &action {
            Action::Fire { ammo, x, y } => {
                if let Some(Some(c)) = self.ammo[side].get_mut(*ammo) {
                    *c = c.saturating_sub(1);
                }
                if d.ammo[*ammo].effect == Effect::Smoke {
                    let s = Smoke {
                        x: *x,
                        y: *y,
                        ammo: *ammo,
                        until: self.turn + 2 * d.ammo[*ammo].turns as u32,
                    };
                    self.intel[side].smoke.push(s);
                    if let Some(b) = self.boards[side].as_mut() {
                        b.smoke.push(s);
                    }
                }
            }
            Action::Barrage { .. } => {
                for &v in &self.rules.roster {
                    if let Ability::Barrage { cooldown, .. } = d.vehicles[v].ability {
                        // The next own turn counts down first.
                        self.cooldown[side] = cooldown + 1;
                    }
                }
            }
        }
        let def = Battle::defender(side, &action);
        if def != side {
            let (map, rules) = (&self.map, &self.rules);
            self.intel[def].apply(map, rules, &action, &outcome);
        }
        self.log.push(LogEntry {
            turn: self.turn,
            side,
            action,
            outcome,
        });
        if self.intel[def].all_destroyed() && def != side {
            self.winner = Some(side);
        }
        self.turn += 1;
        let next = self.to_move();
        if self.winner.is_none() && self.cooldown[next] > 0 {
            self.cooldown[next] -= 1;
        }
    }

    /// Check, resolve and commit in one go (both boards known).
    pub fn play(&mut self, side: usize, action: Action) -> Result<Outcome, String> {
        self.check(side, &action)?;
        let out = self
            .resolve(side, &action)
            .ok_or("the defending sector is not known here")?;
        self.commit(side, action, out.clone());
        Ok(out)
    }

    pub fn resign(&mut self, side: usize) {
        if self.winner.is_none() {
            self.resigned = Some(side);
            self.winner = Some(1 - side);
        }
    }

    /// Does `out` fit `action` at all? (The full check comes with the
    /// placement revealed at the end.)
    pub fn plausible(&self, side: usize, action: &Action, out: &Outcome) -> Result<(), String> {
        let d = Data::get();
        let map = &self.map;
        let def = Battle::defender(side, action);
        let expected: Vec<(i32, i32)> = action
            .cells()
            .into_iter()
            .filter(|&(x, y, _)| map.inside(x, y))
            .map(|(x, y, _)| (x, y))
            .collect();
        match action.effect() {
            Effect::Smoke => {
                if !out.cells.is_empty() || !out.destroyed.is_empty() || out.drone_down {
                    return Err("an answer to smoke must be empty".into());
                }
                return Ok(());
            }
            Effect::Reveal if out.drone_down => {
                if !out.cells.is_empty() || !out.destroyed.is_empty() {
                    return Err("a downed drone sees nothing".into());
                }
                return Ok(());
            }
            _ => {}
        }
        let got: Vec<(i32, i32)> = out.cells.iter().map(|&(x, y, _)| (x, y)).collect();
        if got != expected {
            return Err("the answer names other cells than were aimed at".into());
        }
        for &(x, y, r) in &out.cells {
            let t = &d.terrain[map.terrain(x, y)];
            let water = t.vehicles == crate::data::Allow::None;
            let ok = match action.effect() {
                Effect::Damage => {
                    if water {
                        r == CellRes::Splash
                    } else {
                        matches!(
                            r,
                            CellRes::Miss
                                | CellRes::Hit
                                | CellRes::Held
                                | CellRes::Uncertain
                                | CellRes::Cover
                        )
                    }
                }
                _ => matches!(
                    r,
                    CellRes::Spotted | CellRes::Clear | CellRes::Hidden | CellRes::Hit
                ),
            };
            if !ok {
                return Err(format!("impossible result at {}", coord(x, y)));
            }
            if r == CellRes::Cover && !t.cover {
                return Err(format!("no cover at {}", coord(x, y)));
            }
        }
        for &(i, p) in &out.destroyed {
            if i >= self.rules.roster.len() || self.intel[def].wrecks[i].is_some() {
                return Err("a vehicle destroyed twice".into());
            }
            if !fits(map, self.rules.roster[i], p) {
                return Err("a wreck where no vehicle can stand".into());
            }
        }
        if action.effect() != Effect::Damage && !out.destroyed.is_empty() {
            return Err("a drone destroyed a vehicle".into());
        }
        Ok(())
    }

    /// Shots fired at the enemy sector, and how many hit (destroyed cells).
    pub fn stats(&self, side: usize) -> (u32, u32) {
        let mut shots = 0;
        let mut hits = 0;
        for e in self.log.iter().filter(|e| e.side == side) {
            if e.action.effect() == Effect::Damage {
                shots += 1;
                hits += e
                    .outcome
                    .cells
                    .iter()
                    .filter(|c| matches!(c.2, CellRes::Hit | CellRes::Held))
                    .count() as u32;
            }
        }
        (shots, hits)
    }
}

/// A placement as text: "x.y.o" per vehicle, comma separated.
pub fn fleet_text(fleet: &[Placed]) -> String {
    fleet
        .iter()
        .map(|p| format!("{}.{}.{}", p.x, p.y, p.o))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_fleet(s: &str) -> Option<Vec<Placed>> {
    if s.len() > 400 {
        return None;
    }
    s.split(',')
        .map(|t| {
            let mut it = t.split('.');
            let x = it.next()?.parse::<i32>().ok()?;
            let y = it.next()?.parse::<i32>().ok()?;
            let o = it.next()?.parse::<u8>().ok()?;
            if it.next().is_some() || !(0..32).contains(&x) || !(0..32).contains(&y) || o > 3 {
                return None;
            }
            Some(Placed { x, y, o })
        })
        .collect()
}

/// The commitment to a placement sent before the battle: SHA-256 over the
/// salt and the placement, in hex.
pub fn commitment(fleet: &[Placed], salt: &str) -> String {
    hex(&sha256(
        format!("nirutank-1:{salt}:{}", fleet_text(fleet)).as_bytes(),
    ))
}

/// Check the placement side `def` revealed at the end: it must match its
/// commitment, be legal, and give exactly the answers it gave during the
/// battle.
pub fn verify_reveal(
    battle: &Battle,
    def: usize,
    fleet: &[Placed],
    salt: &str,
    commit: &str,
) -> Result<(), String> {
    if commitment(fleet, salt) != commit {
        return Err("the placement does not match its commitment".into());
    }
    let mut board = Board::new(&battle.map, &battle.rules, fleet.to_vec())?;
    for e in &battle.log {
        if Battle::defender(e.side, &e.action) != def {
            continue;
        }
        if e.action.effect() == Effect::Smoke {
            if let Action::Fire { ammo, x, y } = e.action {
                board.smoke.push(Smoke {
                    x,
                    y,
                    ammo,
                    until: e.turn + 2 * Data::get().ammo[ammo].turns as u32,
                });
            }
            continue;
        }
        let want = board.resolve(&battle.map, &battle.rules, &e.action, e.turn);
        if want != e.outcome {
            return Err(format!(
                "the answer to action {} does not match the placement",
                e.turn + 1
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_ids(ids: &[&str]) -> Vec<usize> {
        ids.iter()
            .map(|i| Data::get().vehicle(i).unwrap())
            .collect()
    }

    /// A 10 x 10 forest-theatre map that is all open ground, with a few
    /// cells set to the given terrain.
    fn open_map(n: usize, set: &[(i32, i32, &str)]) -> Map {
        let d = Data::get();
        let t = d.theatre("forest").unwrap();
        let mut m = Map::generate(t, n, 1);
        let open = d.terrain.iter().position(|t| t.id == "open").unwrap() as u8;
        m.cells.fill(open);
        for &(x, y, id) in set {
            let k = m.idx(x, y);
            m.cells[k] = d.terrain.iter().position(|t| t.id == id).unwrap() as u8;
        }
        m
    }

    fn std_rules(extras: &[&str]) -> Rules {
        let d = Data::get();
        Rules::new(d.size_of(10).unwrap(), 0, &data_ids(extras))
    }

    /// Jeep at A1 across, truck A3, tank A5, command A7, radar F1.
    fn std_fleet(extra: &[Placed]) -> Vec<Placed> {
        let mut v = vec![
            Placed { x: 0, y: 0, o: 0 },
            Placed { x: 0, y: 2, o: 0 },
            Placed { x: 0, y: 4, o: 0 },
            Placed { x: 0, y: 6, o: 0 },
            Placed { x: 5, y: 0, o: 0 },
        ];
        v.extend_from_slice(extra);
        v
    }

    fn shell(x: i32, y: i32) -> Action {
        Action::Fire { ammo: 0, x, y }
    }

    fn ammo(id: &str) -> usize {
        Data::get().ammo_id(id).unwrap()
    }

    fn battle(map: Map, rules: Rules, f0: Vec<Placed>, f1: Vec<Placed>) -> Battle {
        let mut b = Battle::new(rules, map, 0);
        b.boards[0] = Some(Board::new(&b.map, &b.rules, f0).unwrap());
        b.boards[1] = Some(Board::new(&b.map, &b.rules, f1).unwrap());
        b
    }

    #[test]
    fn placement_rules() {
        let m = open_map(10, &[(3, 3, "water"), (5, 5, "ice")]);
        let r = std_rules(&["snowcat"]);
        let cat = r.roster.len() - 1;
        let mut fleet: Vec<Option<Placed>> = vec![None; r.roster.len()];
        // On the map, not on water, not over another vehicle.
        assert!(can_place(&m, &r, &fleet, 0, Placed { x: 8, y: 0, o: 0 }));
        assert!(!can_place(&m, &r, &fleet, 0, Placed { x: 9, y: 0, o: 0 }));
        assert!(!can_place(&m, &r, &fleet, 0, Placed { x: 2, y: 3, o: 0 }));
        fleet[1] = Some(Placed { x: 0, y: 0, o: 1 });
        assert!(!can_place(&m, &r, &fleet, 0, Placed { x: 0, y: 1, o: 0 }));
        // Only the tracked snow vehicle stands on ice.
        assert!(!can_place(&m, &r, &fleet, 0, Placed { x: 5, y: 5, o: 0 }));
        assert!(can_place(&m, &r, &fleet, cat, Placed { x: 4, y: 4, o: 0 }));
        // The radar truck is an L in all four turns.
        let radar = Data::get().vehicle("radar").unwrap();
        assert_eq!(
            cells_of(radar, Placed { x: 0, y: 0, o: 0 }),
            vec![(0, 0), (1, 0), (2, 0), (0, 1)]
        );
        assert_eq!(
            cells_of(radar, Placed { x: 0, y: 0, o: 1 }),
            vec![(0, 0), (1, 0), (1, 1), (1, 2)]
        );
        // Auto placement always gives a legal fleet, on every theatre.
        let d = Data::get();
        let mut rng = Rng::new(3);
        for t in 0..d.theatres.len() {
            for s in 0..d.sizes.len() {
                let rules = Rules::new(s, t, &d.unlockable());
                let map = Map::generate(t, rules.n, 77 + s as u64);
                for smart in [false, true] {
                    let f = auto_place(&map, &rules, &mut rng, smart, &[]).expect("placed");
                    assert!(fleet_ok(&map, &rules, &f).is_ok());
                }
            }
        }
        // Fixed vehicles stay where they are.
        let mut fixed = vec![None; r.roster.len()];
        fixed[2] = Some(Placed { x: 0, y: 9, o: 0 });
        let f = auto_place(&m, &r, &mut rng, true, &fixed).unwrap();
        assert_eq!(f[2], Placed { x: 0, y: 9, o: 0 });
    }

    #[test]
    fn shells_hits_and_destruction() {
        let m = open_map(10, &[(9, 9, "water")]);
        let r = std_rules(&[]);
        let mut b = battle(m, r, std_fleet(&[]), std_fleet(&[]));
        // Miss, then the enemy answers, then a hit and a kill.
        let o = b.play(0, shell(9, 2)).unwrap();
        assert_eq!(o.cells, vec![(9, 2, CellRes::Miss)]);
        assert!(b.play(0, shell(0, 0)).is_err(), "out of turn");
        b.play(1, shell(5, 5)).unwrap();
        let o = b.play(0, shell(0, 0)).unwrap();
        assert_eq!(o.cells, vec![(0, 0, CellRes::Hit)]);
        assert!(o.destroyed.is_empty());
        b.play(1, shell(5, 6)).unwrap();
        assert!(
            b.check(0, &shell(0, 0)).is_err(),
            "known cells cannot be shot again"
        );
        assert!(b.check(0, &shell(9, 9)).is_err(), "water is never a target");
        let o = b.play(0, shell(1, 0)).unwrap();
        assert_eq!(o.destroyed, vec![(0, Placed { x: 0, y: 0, o: 0 })]);
        assert_eq!(b.intel[1].wrecks[0], Some(Placed { x: 0, y: 0, o: 0 }));
        assert_eq!(b.stats(0), (3, 2));
    }

    #[test]
    fn forest_hides_and_a_second_shot_confirms() {
        let m = open_map(10, &[(0, 0, "forest"), (5, 5, "forest")]);
        let r = std_rules(&[]);
        let mut b = battle(m, r, std_fleet(&[]), std_fleet(&[]));
        let o = b.play(0, shell(0, 0)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Uncertain, "a hit in forest");
        assert_eq!(b.intel[1].marks[0], Mark::Uncertain);
        b.play(1, shell(9, 9)).unwrap();
        let o = b.play(0, shell(5, 5)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Uncertain, "a miss in forest");
        b.play(1, shell(9, 8)).unwrap();
        // The first shot scorched the trees: shooting again tells.
        assert!(b.intel[1].scorched[0]);
        assert!(b.check(0, &shell(0, 0)).is_ok());
        let o = b.play(0, shell(0, 0)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Hit, "already destroyed, now seen");
        b.play(1, shell(9, 7)).unwrap();
        let o = b.play(0, shell(5, 5)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Miss);
    }

    #[test]
    fn hills_and_carriers_need_two_hits() {
        let m = open_map(10, &[(0, 0, "hills")]);
        let r = std_rules(&["carrier"]);
        let carrier = Placed { x: 7, y: 9, o: 0 };
        let mut b = battle(m, r, std_fleet(&[carrier]), std_fleet(&[carrier]));
        let o = b.play(0, shell(0, 0)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Held);
        assert_eq!(b.intel[1].marks[0], Mark::Held);
        b.play(1, shell(9, 0)).unwrap();
        let o = b.play(0, shell(0, 0)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Hit);
        b.play(1, shell(9, 1)).unwrap();
        // The carrier's plating: two hits on open ground too.
        assert_eq!(b.play(0, shell(7, 9)).unwrap().cells[0].2, CellRes::Held);
        b.play(1, shell(9, 2)).unwrap();
        assert_eq!(b.play(0, shell(7, 9)).unwrap().cells[0].2, CellRes::Hit);
    }

    #[test]
    fn cluster_splash_and_ruins_cover() {
        let m = open_map(10, &[(1, 1, "ruins"), (0, 2, "water")]);
        let r = std_rules(&[]);
        // Move the truck from row 2 so (1,1) holds nothing but ruins.
        let mut f = std_fleet(&[]);
        f[1] = Placed { x: 2, y: 8, o: 0 };
        let mut b = battle(m, r, f.clone(), f);
        let c = ammo("cluster");
        let o = b
            .play(
                0,
                Action::Fire {
                    ammo: c,
                    x: 1,
                    y: 1,
                },
            )
            .unwrap();
        // Centre (1,1) ruins: a direct hit counts there. (1,0) is the jeep.
        let get = |x, y| o.cells.iter().find(|c| (c.0, c.1) == (x, y)).unwrap().2;
        assert_eq!(get(1, 1), CellRes::Miss);
        assert_eq!(get(1, 0), CellRes::Hit);
        assert_eq!(get(0, 1), CellRes::Miss);
        assert_eq!(get(1, 2), CellRes::Miss);
        assert_eq!(b.left(0, c), Some(1));
        b.play(1, shell(9, 9)).unwrap();
        // Splash on ruins does nothing and tells nothing.
        let m2 = open_map(10, &[(0, 1, "ruins")]);
        let mut f2 = std_fleet(&[]);
        f2[0] = Placed { x: 0, y: 1, o: 0 };
        f2[1] = Placed { x: 2, y: 8, o: 0 };
        let mut b2 = battle(m2, std_rules(&[]), f2.clone(), f2);
        let o = b2
            .play(
                0,
                Action::Fire {
                    ammo: c,
                    x: 1,
                    y: 1,
                },
            )
            .unwrap();
        let get = |x, y| o.cells.iter().find(|c| (c.0, c.1) == (x, y)).unwrap().2;
        assert_eq!(get(0, 1), CellRes::Cover);
        assert_eq!(get(1, 1), CellRes::Hit, "open ground next to the ruins");
        // Out of clusters after two.
        b2.play(1, shell(9, 9)).unwrap();
        b2.play(
            0,
            Action::Fire {
                ammo: c,
                x: 5,
                y: 5,
            },
        )
        .unwrap();
        b2.play(1, shell(9, 8)).unwrap();
        assert!(b2
            .check(
                0,
                &Action::Fire {
                    ammo: c,
                    x: 7,
                    y: 7
                }
            )
            .is_err());
    }

    #[test]
    fn drones_smoke_antiair_and_storm() {
        let d = Data::get();
        let m = open_map(10, &[]);
        let r = std_rules(&["antiair"]);
        let aa = Placed { x: 8, y: 8, o: 0 };
        let mut b = battle(m, r, std_fleet(&[aa]), std_fleet(&[aa]));
        let drone = ammo("drone");
        let smoke = ammo("smoke");
        let o = b
            .play(
                0,
                Action::Fire {
                    ammo: drone,
                    x: 1,
                    y: 1,
                },
            )
            .unwrap();
        assert!(!o.drone_down);
        assert_eq!(o.cells.len(), 9);
        let get = |o: &Outcome, x, y| o.cells.iter().find(|c| (c.0, c.1) == (x, y)).unwrap().2;
        assert_eq!(get(&o, 0, 0), CellRes::Spotted);
        assert_eq!(get(&o, 1, 1), CellRes::Clear);
        assert!(b.intel[1].spotted[0]);
        assert_eq!(b.intel[1].marks[b.map.idx(1, 1)], Mark::Clear);
        // Player 1 smokes its own corner; player 0 shoots into it.
        let o = b
            .play(
                1,
                Action::Fire {
                    ammo: smoke,
                    x: 1,
                    y: 3,
                },
            )
            .unwrap();
        assert!(o.cells.is_empty());
        assert_eq!(b.left(1, smoke), Some(0));
        let o = b.play(0, shell(0, 2)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Uncertain);
        b.play(1, shell(9, 0)).unwrap();
        // Drones see nothing in smoke; anti-air brings them down.
        let o = b
            .play(
                0,
                Action::Fire {
                    ammo: drone,
                    x: 7,
                    y: 7,
                },
            )
            .unwrap();
        assert!(o.drone_down);
        assert!(o.cells.is_empty());
        assert_eq!(b.intel[1].drones_down, vec![(7, 7)]);
        b.play(1, shell(9, 1)).unwrap();
        // Smoke lasts two enemy turns: gone for the third.
        let o = b.play(0, shell(1, 2)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Hit, "smoke has lifted");
        // The storm hides results like smoke.
        let w = d.theatre("winter").unwrap();
        let mut wm = Map::generate(w, 10, 5);
        let snow = d.terrain.iter().position(|t| t.id == "snow").unwrap() as u8;
        wm.cells.fill(snow);
        let rules = Rules::new(d.size_of(10).unwrap(), w, &[]);
        let mut bw = battle(wm, rules, std_fleet(&[]), std_fleet(&[]));
        let (s, _) = bw.map.storm(0).unwrap();
        let target = (s, 0);
        let o = bw.play(0, shell(target.0, target.1)).unwrap();
        assert_eq!(o.cells[0].2, CellRes::Uncertain);
    }

    #[test]
    fn artillery_barrage_and_cooldown() {
        let m = open_map(10, &[]);
        let r = std_rules(&["artillery"]);
        let art = Placed { x: 6, y: 9, o: 0 };
        let mut b = battle(m, r, std_fleet(&[art]), std_fleet(&[art]));
        assert_eq!(b.barrage(0), Ok(2));
        assert!(b
            .check(
                0,
                &Action::Barrage {
                    cells: vec![(9, 9)]
                }
            )
            .is_err());
        assert!(b
            .check(
                0,
                &Action::Barrage {
                    cells: vec![(9, 9), (9, 9)]
                }
            )
            .is_err());
        let o = b
            .play(
                0,
                Action::Barrage {
                    cells: vec![(0, 0), (1, 0)],
                },
            )
            .unwrap();
        assert_eq!(o.cells.len(), 2);
        assert_eq!(o.destroyed.len(), 1, "two shells kill the jeep");
        // Three own turns to reload.
        for t in 0..3 {
            b.play(1, shell(9, t)).unwrap();
            assert_eq!(b.barrage(0), Err("RELOADING"), "own turn {t}");
            b.play(0, shell(9, t)).unwrap();
        }
        b.play(1, shell(9, 5)).unwrap();
        assert_eq!(b.barrage(0), Ok(2));
        // Destroy the enemy artillery: no more barrages for it.
        b.play(0, shell(6, 9)).unwrap();
        b.play(1, shell(9, 6)).unwrap();
        b.play(0, shell(7, 9)).unwrap();
        b.play(1, shell(9, 7)).unwrap();
        b.play(0, shell(8, 9)).unwrap();
        assert_eq!(b.barrage(1), Err("ARTILLERY LOST"));
    }

    #[test]
    fn winning_and_verification() {
        let m = open_map(8, &[]);
        let d = Data::get();
        let rules = Rules::new(d.size_of(8).unwrap(), 0, &[]);
        let f = vec![
            Placed { x: 0, y: 0, o: 0 },
            Placed { x: 0, y: 2, o: 0 },
            Placed { x: 0, y: 4, o: 0 },
            Placed { x: 5, y: 0, o: 0 },
        ];
        let mut b = battle(m, rules, f.clone(), f.clone());
        let targets: Vec<(i32, i32)> = f
            .iter()
            .enumerate()
            .flat_map(|(i, p)| cells_of(b.rules.roster[i], *p))
            .collect();
        let mut miss = (0..8).flat_map(|y| (0..8).map(move |x| (x, y)));
        for (k, &(x, y)) in targets.iter().enumerate() {
            b.play(0, shell(x, y)).unwrap();
            if k + 1 < targets.len() {
                let (mx, my) = miss.next().unwrap();
                b.play(1, shell(mx, my)).unwrap();
            }
        }
        assert_eq!(b.winner, Some(0));
        assert!(b.check(1, &shell(7, 7)).is_err());
        // Verification: the honest placement passes, anything else fails.
        let salt = "00112233445566778899aabbccddeeff";
        let c = commitment(&f, salt);
        assert!(verify_reveal(&b, 1, &f, salt, &c).is_ok());
        assert!(verify_reveal(&b, 1, &f, "other", &c).is_err());
        let mut moved = f.clone();
        moved[0] = Placed { x: 3, y: 7, o: 0 };
        let c2 = commitment(&moved, salt);
        assert!(verify_reveal(&b, 1, &moved, salt, &c2).is_err());
        // A lie in one answer is caught.
        let mut lying = b.clone();
        lying.log[0].outcome.cells[0].2 = CellRes::Miss;
        assert!(verify_reveal(&lying, 1, &f, salt, &c).is_err());
        assert_eq!(parse_fleet(&fleet_text(&f)), Some(f));
        assert_eq!(parse_fleet("1.2"), None);
        assert_eq!(parse_fleet("1.2.7"), None);
    }

    #[test]
    fn plausibility_of_answers() {
        let m = open_map(10, &[(9, 9, "water")]);
        let r = std_rules(&[]);
        let b = battle(m, r, std_fleet(&[]), std_fleet(&[]));
        let a = shell(4, 4);
        let ok = Outcome {
            cells: vec![(4, 4, CellRes::Miss)],
            ..Default::default()
        };
        assert!(b.plausible(0, &a, &ok).is_ok());
        let wrong_cell = Outcome {
            cells: vec![(4, 5, CellRes::Miss)],
            ..Default::default()
        };
        assert!(b.plausible(0, &a, &wrong_cell).is_err());
        let spotted = Outcome {
            cells: vec![(4, 4, CellRes::Spotted)],
            ..Default::default()
        };
        assert!(b.plausible(0, &a, &spotted).is_err());
        let cover = Outcome {
            cells: vec![(4, 4, CellRes::Cover)],
            ..Default::default()
        };
        assert!(b.plausible(0, &a, &cover).is_err());
        let bad_wreck = Outcome {
            cells: vec![(4, 4, CellRes::Hit)],
            destroyed: vec![(0, Placed { x: 9, y: 9, o: 0 })],
            ..Default::default()
        };
        assert!(b.plausible(0, &a, &bad_wreck).is_err());
    }
}
