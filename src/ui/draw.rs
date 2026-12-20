//! Drawing every screen onto the 480x270 canvas, and the hit tests that
//! map mouse positions back to cells, rows and buttons.
use super::app::{
    App, Match, Mode, NetState, Particle, Screen, Weapon, P_DIRT, P_RING, P_SMOKE, P_SPARK, P_WATER,
};
use super::canvas::{blend, Canvas, H, W};
use super::font;
use super::palette::Palette;
use super::sprites::{self, blit, tiny, tiny_width, Hull, KEY};
use crate::data::{Ability, Data, Effect};
use crate::map::Rng;
use crate::rules::{cells_of, Action, Battle, CellRes, Intel, Mark, Outcome};
use std::collections::HashMap;
use std::f32::consts::PI;

/// Pages of the help screen.
pub const HELP_PAGES: usize = 4;

/// Sprites drawn for the current palette.
#[derive(Default)]
pub struct Cache {
    vehicles: HashMap<(usize, u8, i32, bool, bool), Canvas>,
}

impl Cache {
    fn vehicle(
        &mut self,
        p: &Palette,
        v: usize,
        o: u8,
        cs: i32,
        wreck: bool,
        radar: bool,
    ) -> &Canvas {
        self.vehicles
            .entry((v, o, cs, wreck, radar))
            .or_insert_with(|| {
                let hull: Hull = if wreck {
                    sprites::wreck_hull(p)
                } else {
                    p.hull
                };
                let mut s = sprites::vehicle(v, o, cs, &hull, wreck);
                if radar {
                    for px in s.px.iter_mut() {
                        if *px != KEY {
                            *px = p.radarize(*px);
                        }
                    }
                }
                s
            })
    }
}

type AngleTables = HashMap<(i32, i32), std::rc::Rc<Vec<f32>>>;

thread_local! {
    static ANGLES: std::cell::RefCell<AngleTables> = std::cell::RefCell::new(HashMap::new());
}

/// The angle of every pixel of a `side` x `side` square around its point
/// (`c2` / 2, `c2` / 2), computed once (the radar sweep needs it every
/// frame).
fn angles(side: i32, c2: i32) -> std::rc::Rc<Vec<f32>> {
    ANGLES.with(|m| {
        m.borrow_mut()
            .entry((side, c2))
            .or_insert_with(|| {
                let c = c2 as f32 / 2.0;
                let mut v = Vec::with_capacity((side * side) as usize);
                for y in 0..side {
                    for x in 0..side {
                        v.push((y as f32 - c).atan2(x as f32 - c));
                    }
                }
                std::rc::Rc::new(v)
            })
            .clone()
    })
}

// ── Layout ──────────────────────────────────────────────────────────────

const TOP: i32 = 30;
const BAR_Y: i32 = 234;

/// Cell size of a battle sector.
fn battle_cs(n: usize) -> i32 {
    (186 / n as i32).min(20)
}

/// Top-left corner and cell size of a sector: `left` is the enemy's
/// sector (the radar), else your own.
fn sector(n: usize, left: bool) -> (i32, i32, i32) {
    let cs = battle_cs(n);
    let size = cs * n as i32;
    let y = TOP + (190 - size) / 2;
    if left {
        (W / 4 - size / 2 + 2, y, cs)
    } else {
        (W * 3 / 4 - size / 2 - 2, y, cs)
    }
}

/// Where the sector of side `s` is on screen for this match.
fn sector_of(m: &Match, s: usize) -> (i32, i32, i32) {
    sector(m.battle.rules.n, s != m.viewer)
}

fn place_cs(n: usize) -> i32 {
    (214 / n as i32).min(22)
}

fn place_origin(n: usize) -> (i32, i32, i32) {
    let cs = place_cs(n);
    let size = cs * n as i32;
    (24 + (214 - size) / 2, TOP + 10 + (214 - size) / 2, cs)
}

fn cell_at(x: i32, y: i32, ox: i32, oy: i32, cs: i32, n: usize) -> Option<(i32, i32)> {
    if x < ox || y < oy {
        return None;
    }
    let (cx, cy) = ((x - ox) / cs, (y - oy) / cs);
    (cx < n as i32 && cy < n as i32).then_some((cx, cy))
}

pub fn place_hit(n: usize, x: i32, y: i32) -> Option<(i32, i32)> {
    let (ox, oy, cs) = place_origin(n);
    cell_at(x, y, ox, oy, cs, n)
}

const ROSTER_X: i32 = 262;
const ROSTER_Y: i32 = 48;
const ROSTER_H: i32 = 11;

pub fn roster_hit(k: usize, x: i32, y: i32) -> Option<usize> {
    if !(ROSTER_X..W - 8).contains(&x) || y < ROSTER_Y {
        return None;
    }
    let i = ((y - ROSTER_Y) / ROSTER_H) as usize;
    (i < k).then_some(i)
}

const PLACE_BUTTONS: [&str; 4] = ["A AUTO", "X CLEAR", "R TURN", "F READY"];

fn place_button_rect(i: usize) -> (i32, i32, i32, i32) {
    let w = 100;
    (
        ROSTER_X + (i as i32 % 2) * (w + 6),
        208 + (i as i32 / 2) * 17,
        w,
        14,
    )
}

pub fn place_button(x: i32, y: i32) -> Option<usize> {
    (0..4).find(|&i| {
        let (bx, by, bw, bh) = place_button_rect(i);
        x >= bx && x < bx + bw && y >= by && y < by + bh
    })
}

pub fn battle_hit(app: &App, x: i32, y: i32) -> Option<(bool, (i32, i32))> {
    let m = app.m.as_ref()?;
    let n = m.battle.rules.n;
    let (ox, oy, cs) = sector(n, true);
    if let Some(c) = cell_at(x, y, ox, oy, cs, n) {
        return Some((false, c));
    }
    let (ox, oy, cs) = sector(n, false);
    cell_at(x, y, ox, oy, cs, n).map(|c| (true, c))
}

fn weapon_rect(i: usize, count: usize) -> (i32, i32, i32, i32) {
    let w = if count > 4 { 92 } else { 110 };
    let total = count as i32 * (w + 3) - 3;
    let x0 = (W - total) / 2;
    (x0 + i as i32 * (w + 3), BAR_Y + 2, w, 13)
}

pub fn weapon_hit(app: &App, x: i32, y: i32) -> Option<Weapon> {
    let ws = app.weapons();
    (0..ws.len()).find_map(|i| {
        let (bx, by, bw, bh) = weapon_rect(i, ws.len());
        (x >= bx && x < bx + bw && y >= by && y < by + bh).then_some(ws[i].0)
    })
}

fn over_visible(app: &App) -> bool {
    app.screen == Screen::Battle
        && app.m.as_ref().is_some_and(|m| {
            m.battle.over() && m.shot.is_none() && m.over_at.is_some_and(|t| app.now >= t)
        })
}

const OVER_W: i32 = 300;
const OVER_H: i32 = 124;

fn over_rect() -> (i32, i32) {
    ((W - OVER_W) / 2, 62)
}

fn over_button_rect(i: usize) -> (i32, i32, i32, i32) {
    let (x, y) = over_rect();
    (x + 24 + i as i32 * 134, y + OVER_H - 22, 118, 14)
}

pub fn over_button(app: &App, x: i32, y: i32) -> Option<usize> {
    if !over_visible(app) {
        return None;
    }
    (0..2).find(|&i| {
        let (bx, by, bw, bh) = over_button_rect(i);
        x >= bx && x < bx + bw && y >= by && y < by + bh
    })
}

/// Rows of menus: (x, first row y, width, row height).
fn menu_layout(app: &App) -> (i32, i32, i32, i32) {
    let n = app.items().len() as i32;
    match app.screen {
        Screen::Campaign => (40, 40, 400, 12),
        Screen::Briefing => (130, 206, 220, 13),
        Screen::Help => (190, 250, 100, 12),
        Screen::Hosting | Screen::Connecting => (170, 228, 140, 13),
        Screen::Join => (50, 52, 380, 12),
        _ => {
            let h = 14;
            let top = (TOP + 30).max((H - n * h) / 2 + 10);
            (100, top, 280, h)
        }
    }
}

pub fn menu_hit(app: &App, x: i32, y: i32) -> Option<usize> {
    let (mx, my, mw, rh) = menu_layout(app);
    let n = app.items().len() as i32;
    if x < mx || x >= mx + mw || y < my - 2 {
        return None;
    }
    let i = (y - my + 2) / rh;
    (i < n).then_some(i as usize)
}

// ── Effects ─────────────────────────────────────────────────────────────

fn particle(x: f32, y: f32, vx: f32, vy: f32, life: f32, kind: u8) -> Particle {
    Particle {
        x,
        y,
        vx,
        vy,
        age: 0.0,
        life,
        kind,
    }
}

/// Sparks, smoke, splashes and earth for an action that has landed.
pub fn spawn_effects(
    m: &mut Match,
    cells: &[(usize, i32, i32, CellRes)],
    out: &Outcome,
    action: &Action,
    def: usize,
    rng: &mut Rng,
) {
    let (ox, oy, cs) = sector_of(m, def);
    let mut r = |lo: f32, hi: f32| lo + (rng.below(1000) as f32 / 1000.0) * (hi - lo);
    for &(_, x, y, res) in cells {
        let cx = (ox + x * cs + cs / 2) as f32;
        let cy = (oy + y * cs + cs / 2) as f32;
        match res {
            CellRes::Hit | CellRes::Held => {
                let n = if res == CellRes::Hit { 14 } else { 7 };
                for _ in 0..n {
                    let a = r(0.0, 2.0 * PI);
                    let s = r(15.0, 55.0);
                    m.fx.push(particle(
                        cx,
                        cy,
                        a.cos() * s,
                        a.sin() * s - 10.0,
                        r(0.3, 0.8),
                        P_SPARK,
                    ));
                }
                for _ in 0..5 {
                    m.fx.push(particle(
                        cx + r(-3.0, 3.0),
                        cy,
                        r(-4.0, 4.0),
                        r(-14.0, -6.0),
                        r(1.2, 2.4),
                        P_SMOKE,
                    ));
                }
                m.fx.push(particle(cx, cy, 0.0, 0.0, 0.45, P_RING));
            }
            CellRes::Splash => {
                for _ in 0..10 {
                    m.fx.push(particle(
                        cx,
                        cy,
                        r(-18.0, 18.0),
                        r(-45.0, -15.0),
                        r(0.4, 0.8),
                        P_WATER,
                    ));
                }
                m.fx.push(particle(cx, cy, 0.0, 0.0, 0.6, P_RING));
            }
            CellRes::Miss | CellRes::Cover | CellRes::Uncertain => {
                for _ in 0..6 {
                    m.fx.push(particle(
                        cx,
                        cy,
                        r(-16.0, 16.0),
                        r(-36.0, -10.0),
                        r(0.3, 0.6),
                        P_DIRT,
                    ));
                }
                for _ in 0..3 {
                    m.fx.push(particle(
                        cx + r(-2.0, 2.0),
                        cy,
                        r(-3.0, 3.0),
                        r(-10.0, -4.0),
                        r(0.8, 1.6),
                        P_SMOKE,
                    ));
                }
            }
            CellRes::Spotted | CellRes::Clear | CellRes::Hidden => {
                m.fx.push(particle(cx, cy, 0.0, 0.0, 0.5, P_RING));
            }
        }
    }
    if action.effect() == Effect::Smoke {
        for (x, y, _) in action.cells() {
            let cx = (ox + x * cs + cs / 2) as f32;
            let cy = (oy + y * cs + cs / 2) as f32;
            for _ in 0..3 {
                m.fx.push(particle(
                    cx + r(-4.0, 4.0),
                    cy + r(-4.0, 4.0),
                    r(-5.0, 5.0),
                    r(-6.0, 0.0),
                    r(1.0, 2.0),
                    P_SMOKE,
                ));
            }
        }
    }
    for &(i, p) in &out.destroyed {
        let v = m.battle.rules.roster[i];
        for (x, y) in cells_of(v, p) {
            let cx = (ox + x * cs + cs / 2) as f32;
            let cy = (oy + y * cs + cs / 2) as f32;
            for _ in 0..8 {
                let a = r(0.0, 2.0 * PI);
                let s = r(20.0, 70.0);
                m.fx.push(particle(
                    cx,
                    cy,
                    a.cos() * s,
                    a.sin() * s,
                    r(0.4, 1.0),
                    P_SPARK,
                ));
            }
            for _ in 0..3 {
                m.fx.push(particle(
                    cx,
                    cy,
                    r(-5.0, 5.0),
                    r(-16.0, -6.0),
                    r(1.6, 3.0),
                    P_SMOKE,
                ));
            }
        }
    }
    if m.fx.len() > 600 {
        let extra = m.fx.len() - 600;
        m.fx.drain(0..extra);
    }
}

fn draw_fx(c: &mut Canvas, p: &Palette, fx: &[Particle]) {
    for f in fx {
        let t = (f.age / f.life).clamp(0.0, 1.0);
        let (x, y) = (f.x as i32, f.y as i32);
        match f.kind {
            P_SPARK => {
                let col = if t < 0.3 {
                    p.fire[2]
                } else if t < 0.65 {
                    p.fire[1]
                } else {
                    p.fire[0]
                };
                c.set(x, y, col);
                if t < 0.4 {
                    c.set(x + 1, y, col);
                }
            }
            P_SMOKE => {
                let r = 1 + (t * 3.0) as i32;
                let col = blend(p.smoke[0], p.smoke[1], t);
                for yy in -r..=r {
                    for xx in -r..=r {
                        if xx * xx + yy * yy <= r * r && (xx + yy + x + y) & 1 == 0 {
                            let under = c.get(x + xx, y + yy);
                            c.set(x + xx, y + yy, blend(under, col, 0.75 - t * 0.6));
                        }
                    }
                }
            }
            P_WATER => {
                c.set(x, y, blend(p.terrain[3].1, 0xffffff, 0.5 - t * 0.4));
            }
            P_DIRT => {
                c.set(x, y, blend(p.terrain[2].1, 0x000000, 0.3));
                c.set(x, y + 1, blend(p.terrain[2].1, 0x000000, 0.5));
            }
            _ => {
                let r = 2.0 + t * 10.0;
                let col = blend(p.accent, 0xffffff, 0.3);
                let steps = 28;
                for k in 0..steps {
                    if (k + (t * 10.0) as i32) % 3 == 0 {
                        continue;
                    }
                    let a = k as f32 / steps as f32 * 2.0 * PI;
                    let px = x + (a.cos() * r) as i32;
                    let py = y + (a.sin() * r) as i32;
                    let under = c.get(px, py);
                    c.set(px, py, blend(under, col, 1.0 - t));
                }
            }
        }
    }
}

// ── Pieces ──────────────────────────────────────────────────────────────

fn text(c: &mut Canvas, x: i32, y: i32, s: &str, col: u32) -> i32 {
    font::draw(c, x, y, s, col, 1)
}

fn center(c: &mut Canvas, y: i32, s: &str, col: u32) {
    font::draw_center(c, W / 2, y, s, col, 1);
}

fn button(
    c: &mut Canvas,
    p: &Palette,
    r: (i32, i32, i32, i32),
    label: &str,
    on: bool,
    enabled: bool,
) {
    let (x, y, w, h) = r;
    let fill = if on { p.accent } else { p.panel };
    c.panel(x, y, w, h, fill, p.panel_light, p.panel_dark);
    let col = if on {
        p.panel_dark
    } else if enabled {
        p.text
    } else {
        p.muted
    };
    font::draw_center(c, x + w / 2, y + (h - 8) / 2 + 1, label, col, 1);
}

/// The backdrop of menus: a field map with contour lines and a grid.
fn backdrop(c: &mut Canvas, p: &Palette, t: f64) {
    c.clear(p.bg);
    let g = blend(p.bg, p.text, 0.06);
    for y in (0..H).step_by(24) {
        c.fill(0, y, W, 1, g);
    }
    for x in (0..W).step_by(24) {
        c.fill(x, 0, 1, H, g);
    }
    let cl = blend(p.bg, p.accent, 0.12);
    for k in 0..5 {
        let r = 30.0 + k as f32 * 22.0;
        let steps = 90;
        for s in 0..steps {
            let a = s as f32 / steps as f32 * 2.0 * PI;
            let wob = 1.0 + 0.12 * (a * 3.0 + k as f32).sin();
            c.set(
                390 + (a.cos() * r * wob * 1.3) as i32,
                190 + (a.sin() * r * wob) as i32,
                cl,
            );
        }
    }
    let _ = t;
}

fn title_bar(c: &mut Canvas, p: &Palette, title: &str) {
    c.fill(0, 0, W, 18, p.panel);
    c.fill(0, 18, W, 1, p.panel_dark);
    text(c, 8, 5, "NIRUTANK", p.accent);
    let w = font::width(title, 1);
    text(c, W - 8 - w, 5, title, p.text);
}

fn draw_menu(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    let items = app.items();
    let (mx, my, mw, rh) = menu_layout(app);
    for (i, it) in items.iter().enumerate() {
        let y = my + i as i32 * rh;
        let sel = i == app.sel;
        if sel {
            c.fill(mx - 4, y - 2, mw + 8, rh - 1, p.panel_light);
            c.fill(mx - 4, y - 2, 2, rh - 1, p.accent);
        }
        let col = if !it.enabled {
            p.muted
        } else if sel {
            p.text
        } else {
            blend(p.text, p.muted, 0.35)
        };
        text(c, mx + 2, y, &it.label, col);
        if let Some(v) = &it.value {
            let v = font::clip(&font::plain(v), 30);
            let w = font::width(&v, 1);
            let vc = if sel && it.enabled { p.accent } else { col };
            text(c, mx + mw - w - 2, y, &v, vc);
            if sel
                && it.enabled
                && !v.is_empty()
                && app.screen != Screen::Campaign
                && app.screen != Screen::Join
            {
                text(c, mx + mw - w - 14, y, "<", p.muted);
                text(c, mx + mw + 4, y, ">", p.muted);
            }
        }
    }
}

// ── Sectors ─────────────────────────────────────────────────────────────

/// Terrain of a sector; with `radar` in the radar screen's colours.
fn draw_terrain(c: &mut Canvas, p: &Palette, b: &Battle, ox: i32, oy: i32, cs: i32, radar: bool) {
    let d = Data::get();
    let n = b.rules.n as i32;
    for y in 0..n {
        for x in 0..n {
            let t = b.map.terrain(x, y);
            let (look, pair) = p.look(&d.terrain[t].look);
            let pair = if radar && d.terrain[t].vehicles == crate::data::Allow::None {
                // Water reads as the darkest part of the screen.
                (p.radar[0], p.radar[2])
            } else if radar {
                (p.radarize(pair.0), p.radarize(pair.1))
            } else {
                pair
            };
            sprites::tile(c, ox + x * cs, oy + y * cs, cs, look, pair, x, y);
        }
    }
    // Grid.
    let g = if radar {
        p.radar[2]
    } else {
        blend(p.terrain[0].0, 0x000000, 0.25)
    };
    for k in 0..=n {
        let a = if radar { 0.6 } else { 0.35 };
        c.tint(ox + k * cs, oy, 1, n * cs, g, a);
        c.tint(ox, oy + k * cs, n * cs, 1, g, a);
    }
    // Coordinates.
    let lc = p.muted;
    for k in 0..n {
        let l = ((b'A' + k as u8) as char).to_string();
        tiny(c, ox + k * cs + cs / 2 - 1, oy - 7, &l, lc);
        let num = (k + 1).to_string();
        tiny(
            c,
            ox - 2 - tiny_width(&num),
            oy + k * cs + cs / 2 - 2,
            &num,
            lc,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_storm(
    c: &mut Canvas,
    p: &Palette,
    b: &Battle,
    ox: i32,
    oy: i32,
    cs: i32,
    now: f64,
    radar: bool,
) {
    let snow = if radar { p.radar[3] } else { p.snow };
    let n = b.rules.n as i32;
    let Some((start, width)) = b.map.storm(b.turn) else {
        return;
    };
    for k in 0..width {
        let x = (start + k).rem_euclid(n);
        let (px, py) = (ox + x * cs, oy);
        c.tint(px, py, cs, n * cs, snow, if radar { 0.4 } else { 0.55 });
        // Drifting flakes.
        let drift = (now * 14.0) as i32;
        for f in 0..(n * cs / 3) {
            let fx = px + ((f * 37 + x * 11) % cs);
            let fy = py + ((f * 3 + drift + (f * 13) % 7) % (n * cs));
            c.set(fx, fy, if radar { p.radar[4] } else { snow });
        }
    }
}

fn smoke_cloud(c: &mut Canvas, p: &Palette, x: i32, y: i32, cs: i32, now: f64) {
    let shift = ((now * 3.0) as i32) & 1;
    for yy in 0..cs {
        for xx in 0..cs {
            if (xx + yy + shift) % 2 == 0 {
                let under = c.get(x + xx, y + yy);
                c.set(x + xx, y + yy, blend(under, p.smoke[1], 0.7));
            } else {
                let under = c.get(x + xx, y + yy);
                c.set(x + xx, y + yy, blend(under, p.smoke[0], 0.35));
            }
        }
    }
}

fn flame(c: &mut Canvas, p: &Palette, x: i32, y: i32, cs: i32, now: f64, seed: i32) {
    let f = ((now * 9.0) as i32 + seed) % 3;
    let cx = x + cs / 2;
    let base = y + cs * 2 / 3;
    let h = (cs / 3).max(3) + f;
    for k in 0..h {
        let w = ((h - k) / 2).max(1);
        let col = if k < h / 3 {
            p.fire[0]
        } else if k < h * 2 / 3 {
            p.fire[1]
        } else {
            p.fire[2]
        };
        let wob = if (k + f) % 2 == 0 { 0 } else { 1 };
        c.fill(cx - w / 2 + wob - 1, base - k, w, 1, col);
    }
}

fn crater(c: &mut Canvas, x: i32, y: i32, cs: i32, col: u32) {
    let r = (cs / 6).max(1);
    let cx = x + cs / 2;
    let cy = y + cs / 2;
    for yy in -r..=r {
        for xx in -r..=r {
            if xx * xx + yy * yy <= r * r {
                let under = c.get(cx + xx, cy + yy);
                c.set(cx + xx, cy + yy, blend(under, col, 0.75));
            }
        }
    }
}

fn mark_x(c: &mut Canvas, x: i32, y: i32, cs: i32, col: u32) {
    let m = cs / 4;
    for k in 0..(cs - 2 * m) {
        c.set(x + m + k, y + m + k, col);
        c.set(x + cs - 1 - m - k, y + m + k, col);
        c.set(x + m + k + 1, y + m + k, col);
        c.set(x + cs - m - k, y + m + k, col);
    }
}

fn mark_ring(c: &mut Canvas, x: i32, y: i32, cs: i32, col: u32) {
    let r = (cs / 3) as f32;
    let (cx, cy) = (x + cs / 2, y + cs / 2);
    for s in 0..32 {
        let a = s as f32 / 32.0 * 2.0 * PI;
        c.set(cx + (a.cos() * r) as i32, cy + (a.sin() * r) as i32, col);
    }
}

fn mark_q(c: &mut Canvas, x: i32, y: i32, cs: i32, col: u32) {
    font::draw(c, x + cs / 2 - 3, y + cs / 2 - 4, "?", col, 1);
}

/// The enemy's sector on the radar screen: what we know about it.
#[allow(clippy::too_many_arguments)]
fn draw_radar(c: &mut Canvas, app: &mut App, side: usize, ox: i32, oy: i32, cs: i32, aim: bool) {
    let now = app.now;
    let m = app.m.as_ref().expect("match");
    let b = &m.battle;
    let p = app.pal.clone();
    let n = b.rules.n as i32;
    let size = n * cs;
    c.fill(ox - 1, oy - 1, size + 2, size + 2, p.radar[0]);
    draw_terrain(c, &p, b, ox, oy, cs, true);
    draw_storm(c, &p, b, ox, oy, cs, now, true);
    let intel: &Intel = m.intel_shown(side);
    let hi = p.radar[4];
    let d = Data::get();
    // Wrecks.
    let wrecks: Vec<(usize, crate::rules::Placed)> = intel
        .wrecks
        .iter()
        .enumerate()
        .filter_map(|(i, w)| w.map(|w| (i, w)))
        .collect();
    // After the battle the enemy's vehicles show (when known).
    let reveal: Vec<(usize, crate::rules::Placed)> = if b.over() {
        b.boards[side]
            .as_ref()
            .map(|bd| {
                bd.fleet
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| intel.wrecks.get(*i).is_none_or(|w| w.is_none()))
                    .map(|(i, p)| (i, *p))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let burn = m.burn_until > now;
    for y in 0..n {
        for x in 0..n {
            let k = (y * n + x) as usize;
            let (px, py) = (ox + x * cs, oy + y * cs);
            if intel.spotted[k] && intel.marks[k] == Mark::Unknown {
                c.tint(px + 2, py + 2, cs - 4, cs - 4, hi, 0.35);
                c.rect(px + 2, py + 2, cs - 4, cs - 4, hi);
            }
            match intel.marks[k] {
                Mark::Miss => crater(c, px, py, cs, p.radar[0]),
                Mark::Clear => {
                    c.set(px + cs / 2, py + cs / 2, p.radar[3]);
                }
                Mark::Hit => {}
                Mark::Held => mark_ring(c, px, py, cs, hi),
                Mark::Uncertain => mark_q(c, px, py, cs, p.warn),
                Mark::Unknown => {}
            }
        }
    }
    let mut cache = std::mem::take(&mut app.cache);
    for (i, pl) in wrecks.iter().chain(reveal.iter()) {
        let v = b.rules.roster[*i];
        let wreck = intel.wrecks.get(*i).is_some_and(|w| w.is_some());
        let s = cache.vehicle(&p, v, pl.o, cs, wreck, !wreck);
        blit(
            c,
            s,
            ox + pl.x * cs,
            oy + pl.y * cs,
            if wreck { 1.0 } else { 0.55 },
        );
    }
    // Hits burn.
    for y in 0..n {
        for x in 0..n {
            let k = (y * n + x) as usize;
            if intel.marks[k] == Mark::Hit {
                let (px, py) = (ox + x * cs, oy + y * cs);
                if intel.wreck_at(&b.rules, x, y).is_none() {
                    mark_x(c, px, py, cs, p.bad);
                }
                if burn || intel.wreck_at(&b.rules, x, y).is_none() {
                    flame(c, &p, px, py, cs, now, x * 3 + y);
                }
            }
        }
    }
    app.cache = cache;
    // Known smoke over the enemy sector.
    for s in &intel.smoke {
        if s.until > b.turn {
            for (dx, dy) in &d.ammo[s.ammo].pattern {
                let (x, y) = (s.x + dx, s.y + dy);
                if x >= 0 && y >= 0 && x < n && y < n {
                    smoke_cloud(c, &p, ox + x * cs, oy + y * cs, cs, now);
                }
            }
        }
    }
    // Downed drones.
    for &(x, y) in &intel.drones_down {
        let (px, py) = (ox + x * cs, oy + y * cs);
        c.fill(px + cs / 2 - 2, py + cs / 2, 5, 1, p.bad);
        c.fill(px + cs / 2, py + cs / 2 - 2, 1, 5, p.bad);
    }
    // The sweep.
    if app.cfg.sweep && app.cfg.animation != "off" {
        let a0 = ((now * 0.9) % (2.0 * std::f64::consts::PI)) as f32;
        let (cx, cy) = (ox as f32 + size as f32 / 2.0, oy as f32 + size as f32 / 2.0);
        let table = angles(size, size);
        for yy in 0..size {
            for xx in 0..size {
                let a = table[(yy * size + xx) as usize];
                let mut diff = a0 - a;
                while diff < 0.0 {
                    diff += 2.0 * PI;
                }
                if diff < 0.9 {
                    let t = 1.0 - diff / 0.9;
                    let under = c.get(ox + xx, oy + yy);
                    c.set(ox + xx, oy + yy, blend(under, p.radar[3], t * t * 0.35));
                }
            }
        }
        // The beam.
        let len = size as f32 * 0.72;
        for s in 0..(len as i32) {
            let f = s as f32;
            let x = (cx + a0.cos() * f) as i32;
            let y = (cy + a0.sin() * f) as i32;
            if x >= ox && y >= oy && x < ox + size && y < oy + size {
                let under = c.get(x, y);
                c.set(x, y, blend(under, hi, 0.55));
            }
        }
    }
    // Scan lines.
    for yy in (0..size).step_by(2) {
        c.tint(ox, oy + yy, size, 1, 0x000000, 0.12);
    }
    c.frame(ox - 2, oy - 2, size + 4, size + 4, 1, p.radar[3]);
    if aim {
        draw_aim(c, app, ox, oy, cs, false);
    }
}

/// Your own sector: the map, your vehicles, and the enemy's shots.
fn draw_own(c: &mut Canvas, app: &mut App, side: usize, ox: i32, oy: i32, cs: i32, aim: bool) {
    let now = app.now;
    let p = app.pal.clone();
    let m = app.m.as_ref().expect("match");
    let b = &m.battle;
    let n = b.rules.n as i32;
    let size = n * cs;
    c.fill(ox - 1, oy - 1, size + 2, size + 2, p.border);
    draw_terrain(c, &p, b, ox, oy, cs, false);
    draw_storm(c, &p, b, ox, oy, cs, now, false);
    let intel = m.intel_shown(side);
    let burn = m.burn_until > now;
    let mut cache = std::mem::take(&mut app.cache);
    let m = app.m.as_ref().expect("match");
    let b = &m.battle;
    if let Some(board) = &b.boards[side] {
        for (i, pl) in board.fleet.iter().enumerate() {
            let v = b.rules.roster[i];
            let wreck = intel.wrecks.get(i).is_some_and(|w| w.is_some());
            let s = cache.vehicle(&p, v, pl.o, cs, wreck, false);
            blit(c, s, ox + pl.x * cs, oy + pl.y * cs, 1.0);
        }
    }
    for y in 0..n {
        for x in 0..n {
            let k = (y * n + x) as usize;
            let (px, py) = (ox + x * cs, oy + y * cs);
            match intel.marks[k] {
                Mark::Miss | Mark::Clear if intel.marks[k] == Mark::Miss => {
                    crater(c, px, py, cs, blend(p.terrain[2].1, 0x000000, 0.5))
                }
                Mark::Hit => {
                    crater(c, px, py, cs, p.wreck[0]);
                    if burn || intel.wreck_at(&b.rules, x, y).is_none() {
                        flame(c, &p, px, py, cs, now, x * 5 + y);
                    }
                }
                Mark::Held => mark_ring(c, px, py, cs, p.warn),
                Mark::Uncertain => crater(c, px, py, cs, blend(p.terrain[2].1, 0x000000, 0.5)),
                _ => {}
            }
            if intel.spotted[k] {
                c.rect(px + 1, py + 1, cs - 2, cs - 2, p.warn);
            }
        }
    }
    app.cache = cache;
    let m = app.m.as_ref().expect("match");
    let b = &m.battle;
    // Your smoke.
    if let Some(board) = &b.boards[side] {
        for s in &board.smoke {
            if s.until > b.turn {
                for (dx, dy) in &Data::get().ammo[s.ammo].pattern {
                    let (x, y) = (s.x + dx, s.y + dy);
                    if x >= 0 && y >= 0 && x < n && y < n {
                        smoke_cloud(c, &p, ox + x * cs, oy + y * cs, cs, now);
                    }
                }
            }
        }
    }
    c.frame(ox - 2, oy - 2, size + 4, size + 4, 1, p.panel_light);
    if aim {
        draw_aim(c, app, ox, oy, cs, true);
    }
}

/// The aiming cursor with the pattern of the chosen weapon.
fn draw_aim(c: &mut Canvas, app: &App, ox: i32, oy: i32, cs: i32, own: bool) {
    let m = app.m.as_ref().expect("match");
    let d = Data::get();
    let p = &app.pal;
    let n = m.battle.rules.n as i32;
    let cur = if own { m.own_cursor } else { m.cursor };
    let blink = ((app.now * 3.0) as i64) % 2 == 0 || app.cfg.animation == "off";
    let col = if blink {
        p.accent
    } else {
        blend(p.accent, 0xffffff, 0.4)
    };
    let pattern: Vec<(i32, i32)> = match m.weapon {
        Weapon::Ammo(a) => d.ammo[a].pattern.clone(),
        Weapon::Barrage => vec![(0, 0)],
    };
    for (dx, dy) in pattern {
        let (x, y) = (cur.0 + dx, cur.1 + dy);
        if x < 0 || y < 0 || x >= n || y >= n {
            continue;
        }
        let (px, py) = (ox + x * cs, oy + y * cs);
        if (dx, dy) == (0, 0) {
            c.rect(px, py, cs, cs, col);
            c.rect(px + 1, py + 1, cs - 2, cs - 2, p.panel_dark);
            // Corner ticks outside the cell.
            c.fill(px + cs / 2, py - 3, 1, 3, col);
            c.fill(px + cs / 2, py + cs, 1, 3, col);
            c.fill(px - 3, py + cs / 2, 3, 1, col);
            c.fill(px + cs, py + cs / 2, 3, 1, col);
        } else {
            c.tint(px, py, cs, cs, col, 0.3);
            c.rect(px, py, cs, cs, blend(col, p.panel_dark, 0.4));
        }
    }
    for &(x, y) in &m.barrage {
        let (px, py) = (ox + x * cs, oy + y * cs);
        c.tint(px, py, cs, cs, p.bad, 0.45);
        c.rect(px, py, cs, cs, p.bad);
    }
}

fn draw_shell(c: &mut Canvas, app: &App) {
    let m = app.m.as_ref().expect("match");
    let Some(shot) = &m.shot else { return };
    if shot.landed {
        return;
    }
    let p = &app.pal;
    let def = Battle::defender(shot.side, &shot.action);
    let (tx0, ty0, tcs) = sector_of(m, def);
    let (sx0, sy0, scs) = sector_of(m, shot.side);
    let n = m.battle.rules.n as i32;
    let flight = 0.55
        * if app.cfg.animation == "fast" {
            0.5
        } else {
            1.0
        };
    let t = (((app.now - shot.start) / flight) as f32).clamp(0.0, 1.0);
    // Waiting for a network answer: the shell hangs at the top of its arc.
    let t = if shot.impact_at.is_none() {
        t.min(0.5)
    } else {
        t
    };
    let cells = shot.action.cells();
    let effect = shot.action.effect();
    for (x, y, direct) in cells {
        if !direct {
            continue;
        }
        let (ax, ay) = if def == shot.side {
            ((tx0 + x * tcs + tcs / 2) as f32, (ty0 + n * tcs) as f32)
        } else {
            ((sx0 + n * scs / 2) as f32, (sy0 + n * scs / 2) as f32)
        };
        let (bx, by) = (
            (tx0 + x * tcs + tcs / 2) as f32,
            (ty0 + y * tcs + tcs / 2) as f32,
        );
        let px = ax + (bx - ax) * t;
        let arc = (t * PI).sin() * 50.0;
        let py = ay + (by - ay) * t - arc;
        let col = match effect {
            Effect::Reveal => p.accent,
            Effect::Smoke => p.smoke[1],
            Effect::Damage => p.fire[2],
        };
        // A short trail.
        for k in 1..5 {
            let tt = (t - k as f32 * 0.03).max(0.0);
            let qx = ax + (bx - ax) * tt;
            let qy = ay + (by - ay) * tt - (tt * PI).sin() * 50.0;
            let under = c.get(qx as i32, qy as i32);
            c.set(
                qx as i32,
                qy as i32,
                blend(under, p.smoke[1], 0.6 - k as f32 * 0.12),
            );
        }
        c.fill(px as i32 - 1, py as i32 - 1, 3, 3, p.panel_dark);
        c.set(px as i32, py as i32, col);
        if effect == Effect::Reveal {
            c.set(px as i32 - 2, py as i32, col);
            c.set(px as i32 + 2, py as i32, col);
        }
        // The target marker.
        let r = ((1.0 - t) * 6.0) as i32 + 2;
        c.rect(
            bx as i32 - r,
            by as i32 - r,
            2 * r + 1,
            2 * r + 1,
            blend(p.bad, p.panel_dark, 0.2),
        );
    }
}

/// Header: names, vehicles left and whose turn it is.
fn battle_header(c: &mut Canvas, app: &App) {
    let m = app.m.as_ref().expect("match");
    let p = &app.pal;
    let b = &m.battle;
    let d = Data::get();
    c.fill(0, 0, W, 20, p.panel);
    c.fill(0, 20, W, 1, p.panel_dark);
    let me = m.viewer;
    let enemy = 1 - me;
    let total = b.rules.roster.len();
    let left_enemy = total - b.intel[enemy].destroyed();
    let left_me = total - b.intel[me].destroyed();
    let ename = match m.mode {
        Mode::Hotseat => m.names[enemy].clone(),
        _ => format!("ENEMY {}", font::clip(&m.names[enemy], 12)),
    };
    let mname = match m.mode {
        Mode::Hotseat => m.names[me].clone(),
        _ => "YOUR SECTOR".into(),
    };
    let (lx, _, lcs) = sector(b.rules.n, true);
    let (rx, _, _) = sector(b.rules.n, false);
    let lsize = lcs * b.rules.n as i32;
    text(c, lx - 2, 6, &ename, p.text);
    let s = format!("{left_enemy}/{total}");
    text(
        c,
        lx + lsize - font::width(&s, 1) + 2,
        6,
        &s,
        if left_enemy <= 1 { p.bad } else { p.accent },
    );
    text(c, rx - 2, 6, &mname, p.text);
    let s = format!("{left_me}/{total}");
    text(
        c,
        rx + lsize - font::width(&s, 1) + 2,
        6,
        &s,
        if left_me <= 1 { p.bad } else { p.good },
    );
    // The centre: theatre and the turn.
    let th = &d.theatres[b.rules.theatre];
    let mid = W / 2;
    tiny(c, mid - tiny_width(&th.name) / 2, 3, &th.name, p.muted);
    let round = format!("ROUND {}", b.turn / 2 + 1);
    tiny(c, mid - tiny_width(&round) / 2, 11, &round, p.muted);
}

fn battle_bar(c: &mut Canvas, app: &App) {
    let m = app.m.as_ref().expect("match");
    let p = &app.pal;
    let d = Data::get();
    c.fill(0, BAR_Y - 1, W, H - BAR_Y + 1, p.panel);
    c.fill(0, BAR_Y - 1, W, 1, p.panel_dark);
    let ws = app.weapons();
    let side = m.viewer;
    let b = &m.battle;
    for (i, (w, ok)) in ws.iter().enumerate() {
        let (label, count) = match w {
            Weapon::Ammo(a) => {
                let am = &d.ammo[*a];
                let left = match b.left(side, *a) {
                    None => "INF".to_string(),
                    Some(k) => k.to_string(),
                };
                (format!("{} {}", am.key, font::clip(&am.name, 7)), left)
            }
            Weapon::Barrage => {
                let left = match b.barrage(side) {
                    Ok(k) => format!("X{k}"),
                    Err(_) if b.cooldown[side] > 0 => format!("WAIT {}", b.cooldown[side]),
                    Err(_) => "LOST".into(),
                };
                ("5 BARRAGE".to_string(), left)
            }
        };
        let on = m.weapon == *w;
        let r = weapon_rect(i, ws.len());
        let fill = if on { p.accent } else { p.panel };
        c.panel(r.0, r.1, r.2, r.3, fill, p.panel_light, p.panel_dark);
        let col = if on {
            p.panel_dark
        } else if *ok {
            p.text
        } else {
            p.muted
        };
        text(c, r.0 + 4, r.1 + 3, &label, col);
        tiny(c, r.0 + r.2 - 3 - tiny_width(&count), r.1 + 5, &count, col);
    }
    // The newest messages.
    let mut y = BAR_Y + 19;
    for (s, role) in m.log.iter().rev().take(2) {
        let col = match role {
            2 => p.good,
            3 => p.bad,
            _ => p.text,
        };
        let col = if y > BAR_Y + 20 {
            blend(col, p.panel, 0.45)
        } else {
            col
        };
        center(c, y, &font::clip(s, 58), col);
        y += 9;
    }
}

/// The status line between the sectors: whose turn, what to do.
fn battle_status(app: &App) -> (String, u8) {
    let m = app.m.as_ref().expect("match");
    let b = &m.battle;
    if b.over() {
        return (String::new(), 0);
    }
    if let Some(n) = &m.net {
        match n.state {
            NetState::Reconnecting => return ("RECONNECTING...".into(), 3),
            NetState::Gone => return ("CONNECTION LOST".into(), 3),
            _ => {}
        }
        if n.pending.is_some() {
            return ("AWAITING REPORT".into(), 1);
        }
    }
    if !m.ready.iter().all(|r| *r) {
        return ("ENEMY DEPLOYING".into(), 1);
    }
    if m.shot.is_some() {
        return (String::new(), 0);
    }
    if m.my_turn() {
        let d = Data::get();
        let s = match m.weapon {
            Weapon::Ammo(a) if d.ammo[a].effect == Effect::Smoke => "PICK YOUR CELL",
            Weapon::Barrage => "PICK TARGETS",
            _ => "YOUR SHOT",
        };
        let cur = if matches!(m.weapon, Weapon::Ammo(a) if d.ammo[a].effect == Effect::Smoke) {
            m.own_cursor
        } else {
            m.cursor
        };
        let t = &d.terrain[b.map.terrain(cur.0, cur.1)];
        return (
            format!("{s}: {} {}", crate::rules::coord(cur.0, cur.1), t.name),
            2,
        );
    }
    if m.thinking.is_some() || m.cpu_next.is_some() {
        return ("ENEMY AIMING".into(), 1);
    }
    ("ENEMY TURN".into(), 1)
}

fn draw_battle(c: &mut Canvas, app: &mut App) {
    let p = app.pal.clone();
    c.clear(p.bg);
    let (viewer, n, aim_own, can) = {
        let m = app.m.as_ref().expect("match");
        let d = Data::get();
        let own = matches!(m.weapon, Weapon::Ammo(a) if d.ammo[a].effect == Effect::Smoke);
        (m.viewer, m.battle.rules.n, own, m.my_turn())
    };
    battle_header(c, app);
    let (lx, ly, lcs) = sector(n, true);
    let (rx, ry, rcs) = sector(n, false);
    draw_radar(c, app, 1 - viewer, lx, ly, lcs, can && !aim_own);
    draw_own(c, app, viewer, rx, ry, rcs, can && aim_own);
    draw_shell(c, app);
    {
        let m = app.m.as_ref().expect("match");
        draw_fx(c, &p, &m.fx);
    }
    battle_bar(c, app);
    let (status, role) = battle_status(app);
    if !status.is_empty() {
        let col = match role {
            2 => p.accent,
            3 => p.bad,
            _ => p.muted,
        };
        let w = font::width(&status, 1);
        c.fill(W / 2 - w / 2 - 4, BAR_Y - 13, w + 8, 11, p.panel_dark);
        center(c, BAR_Y - 11, &status, col);
    }
    let flash = app.m.as_ref().and_then(|m| m.flash.clone());
    if let Some((s, until, role)) = flash {
        let m = app.m.as_ref().expect("match");
        let def = m
            .battle
            .log
            .last()
            .map(|e| Battle::defender(e.side, &e.action))
            .unwrap_or(1 - viewer);
        let (ox, oy, cs) = sector_of(m, def);
        let size = cs * n as i32;
        let left = until - app.now;
        if left > 0.0 {
            let col = match role {
                2 => p.good,
                3 => p.bad,
                4 => p.warn,
                _ => p.text,
            };
            let w = font::width(&s, 1);
            let (x, y) = (ox + size / 2 - w / 2, oy + size / 2 - 4);
            c.fill(x - 4, y - 3, w + 8, 14, p.panel_dark);
            c.rect(x - 4, y - 3, w + 8, 14, col);
            text(c, x, y, &s, col);
        }
    }
    if over_visible(app) {
        draw_over(c, app);
    }
}

fn draw_over(c: &mut Canvas, app: &App) {
    let m = app.m.as_ref().expect("match");
    let p = &app.pal;
    let b = &m.battle;
    let winner = b.winner.unwrap_or(0);
    let (x, y) = over_rect();
    c.tint(0, 0, W, H, p.panel_dark, 0.35);
    c.panel(x, y, OVER_W, OVER_H, p.panel, p.panel_light, p.panel_dark);
    c.frame(x + 2, y + 2, OVER_W - 4, OVER_H - 4, 1, p.accent);
    let (title, col) = match m.mode {
        Mode::Hotseat => (format!("{} WINS", m.names[winner]), p.good),
        _ if winner == m.me() => ("VICTORY".to_string(), p.good),
        _ => ("DEFEAT".to_string(), p.bad),
    };
    font::draw_center(c, W / 2, y + 10, &title, col, 2);
    let me = m.me();
    let mut lines: Vec<(String, u32)> = Vec::new();
    if let Some(r) = b.resigned {
        let who = if m.mode == Mode::Hotseat {
            m.names[r].clone()
        } else if r == me {
            "YOU".into()
        } else {
            "THE ENEMY".into()
        };
        lines.push((format!("{who} RESIGNED"), p.muted));
    }
    let (shots, hits) = b.stats(me);
    let acc = (hits * 100).checked_div(shots).unwrap_or(0);
    let turns = b.log.iter().filter(|e| e.side == me).count();
    lines.push((format!("{turns} TURNS  {shots} SHOTS  {acc}% HITS"), p.text));
    if m.mode == Mode::Hotseat {
        let (s2, h2) = b.stats(1 - me);
        let a2 = (h2 * 100).checked_div(s2).unwrap_or(0);
        lines[0..].last_mut().expect("line").0 =
            format!("{}: {shots} SHELLS {acc}%", font::clip(&m.names[me], 10));
        lines.push((
            format!("{}: {s2} SHELLS {a2}%", font::clip(&m.names[1 - me], 10)),
            p.text,
        ));
    }
    for s in &m.news {
        lines.push((s.clone(), p.accent));
    }
    if let Some(n) = &m.net {
        match &n.verified {
            Some(Ok(())) => lines.push(("ENEMY PLACEMENT VERIFIED".into(), p.good)),
            Some(Err(_)) => lines.push(("ENEMY PLACEMENT DID NOT MATCH".into(), p.bad)),
            None if n.state == NetState::Live => {
                lines.push(("VERIFYING ENEMY PLACEMENT...".into(), p.muted))
            }
            None => {}
        }
        if n.peer_rematch {
            lines.push(("THE ENEMY WANTS A REMATCH".into(), p.accent));
        }
    }
    let mut ly = y + 34;
    for (s, col) in lines.iter().take(6) {
        center(c, ly, &font::clip(s, 36), *col);
        ly += 10;
    }
    let again = match m.mode {
        Mode::Cpu {
            mission: Some(_), ..
        } => {
            if winner == me {
                "N NEXT"
            } else {
                "N RETRY"
            }
        }
        Mode::Net => "N REMATCH",
        _ => "N AGAIN",
    };
    button(
        c,
        p,
        over_button_rect(0),
        &again.replacen("N ", "", 1),
        true,
        true,
    );
    button(c, p, over_button_rect(1), "MENU", false, true);
}

// ── Placement ───────────────────────────────────────────────────────────

fn draw_place(c: &mut Canvas, app: &mut App) {
    let p = app.pal.clone();
    c.clear(p.bg);
    let d = Data::get();
    let (n, theatre, side, mode, names) = {
        let m = app.m.as_ref().expect("match");
        (
            m.battle.rules.n,
            m.battle.rules.theatre,
            m.placing.as_ref().map(|pl| pl.side).unwrap_or(0),
            m.mode,
            m.names.clone(),
        )
    };
    let who = if mode == Mode::Hotseat {
        format!("{}: DEPLOY", names[side])
    } else {
        "DEPLOY YOUR VEHICLES".into()
    };
    title_bar(c, &p, &format!("{} THEATRE", d.theatres[theatre].name));
    text(c, 24, 23, &who, p.accent);
    let (ox, oy, cs) = place_origin(n);
    {
        let m = app.m.as_ref().expect("match");
        draw_terrain(c, &p, &m.battle, ox, oy, cs, false);
    }
    let mut cache = std::mem::take(&mut app.cache);
    let m = app.m.as_ref().expect("match");
    let pl = m.placing.as_ref().expect("placing");
    let rules = &m.battle.rules;
    for (i, f) in pl.fleet.iter().enumerate() {
        if let Some(q) = f {
            let s = cache.vehicle(&p, rules.roster[i], q.o, cs, false, false);
            blit(c, s, ox + q.x * cs, oy + q.y * cs, 1.0);
        }
    }
    // The ghost of the selected vehicle.
    let on_placed = (0..pl.fleet.len())
        .any(|i| pl.fleet[i].is_some_and(|q| cells_of(rules.roster[i], q).contains(&pl.cursor)));
    if pl.fleet[pl.sel].is_none() && !on_placed {
        let v = rules.roster[pl.sel];
        let at = super::app::ghost_origin(v, pl.orient, pl.cursor);
        let ok = crate::rules::can_place(&m.battle.map, rules, &pl.fleet, pl.sel, at);
        let s = cache.vehicle(&p, v, pl.orient, cs, false, false);
        blit(c, s, ox + at.x * cs, oy + at.y * cs, 0.6);
        let col = if ok { p.good } else { p.bad };
        for (x, y) in cells_of(v, at) {
            if x >= 0 && y >= 0 && x < n as i32 && y < n as i32 {
                c.rect(ox + x * cs, oy + y * cs, cs, cs, col);
            }
        }
    } else {
        let (x, y) = pl.cursor;
        c.rect(ox + x * cs, oy + y * cs, cs, cs, p.accent);
    }
    // The roster.
    text(c, ROSTER_X, ROSTER_Y - 14, "VEHICLES", p.muted);
    for (i, f) in pl.fleet.iter().enumerate() {
        let v = &d.vehicles[rules.roster[i]];
        let y = ROSTER_Y + i as i32 * ROSTER_H;
        let sel = i == pl.sel;
        if sel {
            c.fill(
                ROSTER_X - 3,
                y - 2,
                W - ROSTER_X - 6,
                ROSTER_H - 1,
                p.panel_light,
            );
        }
        // A small picture.
        let s = cache.vehicle(&p, rules.roster[i], 0, 5, false, false);
        blit(c, s, ROSTER_X, y + (9 - s.h) / 2 - 1, 1.0);
        let col = if f.is_some() {
            p.muted
        } else if sel {
            p.text
        } else {
            blend(p.text, p.muted, 0.3)
        };
        text(c, ROSTER_X + 30, y, &font::clip(&v.name, 15), col);
        if f.is_some() {
            text(c, W - 20, y, "*", p.good);
        }
    }
    app.cache = cache;
    let m = app.m.as_ref().expect("match");
    let pl = m.placing.as_ref().expect("placing");
    // What the cursor's cell is.
    let t = &d.terrain[m.battle.map.terrain(pl.cursor.0, pl.cursor.1)];
    let note = format!(
        "{} {}",
        crate::rules::coord(pl.cursor.0, pl.cursor.1),
        t.name
    );
    text(c, ROSTER_X, 186, &note, p.text);
    tiny(
        c,
        ROSTER_X,
        197,
        &font::clip(&t.description.to_uppercase(), 50),
        p.muted,
    );
    let all = pl.fleet.iter().all(|f| f.is_some());
    for (i, l) in PLACE_BUTTONS.iter().enumerate() {
        let on = i == 3 && all;
        button(c, &p, place_button_rect(i), l, on, i != 3 || all);
    }
    let hint = "ARROWS MOVE  ENTER PLACE  R/RIGHT CLICK TURN  TAB NEXT";
    tiny(c, W / 2 - tiny_width(hint) / 2, H - 8, hint, p.muted);
}

// ── Other screens ───────────────────────────────────────────────────────

fn draw_title(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    c.clear(p.radar[0]);
    let t = app.now as f32;
    // A big radar scope.
    let (cx, cy, r) = (W / 2, 128, 98.0f32);
    for ring in 1..=4 {
        let rr = r * ring as f32 / 4.0;
        for s in 0..(rr as i32 * 6) {
            let a = s as f32 / (rr * 6.0) * 2.0 * PI;
            c.set(
                cx + (a.cos() * rr) as i32,
                cy + (a.sin() * rr) as i32,
                p.radar[2],
            );
        }
    }
    c.fill(cx - r as i32, cy, 2 * r as i32, 1, p.radar[2]);
    c.fill(cx, cy - r as i32, 1, 2 * r as i32, p.radar[2]);
    let a0 = (t * 0.9) % (2.0 * PI);
    let ri = r as i32;
    let table = angles(2 * ri + 1, 2 * ri);
    for yy in -ri..=ri {
        for xx in -ri..=ri {
            let d2 = (xx * xx + yy * yy) as f32;
            if d2 > r * r {
                continue;
            }
            let a = table[((yy + ri) * (2 * ri + 1) + xx + ri) as usize];
            let mut diff = a0 - a;
            while diff < 0.0 {
                diff += 2.0 * PI;
            }
            if diff < 1.2 {
                let k = 1.0 - diff / 1.2;
                let under = c.get(cx + xx, cy + yy);
                c.set(cx + xx, cy + yy, blend(under, p.radar[3], k * k * 0.5));
            }
        }
    }
    // Blips that light up as the beam passes.
    for (bx, by) in [(-40, -30), (52, 18), (-18, 60), (70, -50)] {
        let a = (by as f32).atan2(bx as f32);
        let mut diff = a0 - a;
        while diff < 0.0 {
            diff += 2.0 * PI;
        }
        let k = (1.0 - diff / 3.0).max(0.0);
        if k > 0.0 {
            c.fill(
                cx + bx - 1,
                cy + by - 1,
                3,
                3,
                blend(p.radar[1], p.radar[4], k),
            );
        }
    }
    for yy in (0..H).step_by(2) {
        c.tint(0, yy, W, 1, 0x000000, 0.15);
    }
    let title = "NIRUTANK";
    let w = font::width(title, 4);
    c.fill(W / 2 - w / 2 - 10, 98, w + 20, 44, p.radar[0]);
    font::draw(c, W / 2 - w / 2 + 2, 108, title, p.radar[1], 4);
    font::draw(c, W / 2 - w / 2, 106, title, p.radar[4], 4);
    center(c, 150, "HIDDEN GRID ARTILLERY", p.radar[3]);
    if ((app.now * 1.5) as i64) % 2 == 0 || app.cfg.animation == "off" {
        center(c, 246, "PRESS ENTER", p.radar[4]);
    }
    let v = concat!("V", env!("CARGO_PKG_VERSION"));
    tiny(c, W - tiny_width(v) - 4, H - 8, v, p.radar[2]);
}

fn draw_campaign(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    let d = Data::get();
    backdrop(c, p, app.now);
    title_bar(c, p, "CAMPAIGN");
    let won = app.progress.won.len();
    let s = format!("{} OF {} MISSIONS WON", won, d.missions.len());
    text(c, 40, 26, &s, p.muted);
    draw_menu(c, app);
}

fn draw_briefing(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    let d = Data::get();
    backdrop(c, p, app.now);
    title_bar(c, p, &app.menu_title());
    let m = &d.missions[app.mission];
    let th = &d.theatres[m.theatre];
    let sz = &d.sizes[m.size];
    c.panel(40, 30, 400, 168, p.panel, p.panel_light, p.panel_dark);
    text(c, 52, 40, &format!("{} THEATRE", th.name), p.accent);
    let info = format!("{0}X{0} BOARD, ENEMY {1}", sz.n, m.level.label());
    text(c, 52, 52, &info, p.muted);
    let mut y = 70;
    for l in wrap(&font::plain(&m.briefing.join(" ")), 46) {
        text(c, 52, y, &l, p.text);
        y += 11;
    }
    y += 4;
    let mut extra: Vec<String> = m
        .extras
        .iter()
        .map(|&v| d.vehicles[v].name.clone())
        .collect();
    if !extra.is_empty() {
        extra.insert(0, "WITH".into());
        text(c, 52, y, &font::clip(&extra.join(" "), 46), p.good);
        y += 11;
    }
    let unlock: Vec<String> = m
        .unlocks
        .iter()
        .map(|u| {
            d.vehicle(u)
                .map(|v| d.vehicles[v].name.clone())
                .or_else(|| {
                    d.theatres
                        .iter()
                        .find(|t| &t.unlock == u)
                        .map(|t| format!("{} THEATRE", t.name))
                })
                .unwrap_or_else(|| u.to_uppercase())
        })
        .collect();
    if !unlock.is_empty() {
        text(
            c,
            52,
            y,
            &font::clip(&format!("WIN TO UNLOCK: {}", unlock.join(", ")), 46),
            p.accent,
        );
    }
    if let Some(b) = app.progress.best.get(&m.id) {
        let s = format!("BEST: {} TURNS, {}%", b.turns, b.accuracy);
        text(c, 52, 184, &s, p.muted);
    }
    draw_menu(c, app);
}

fn help_page(i: usize) -> (String, Vec<String>) {
    let d = Data::get();
    match i {
        0 => (
            "HOW TO PLAY".into(),
            vec![
                "Both sides hide vehicles on a map. Take turns".into(),
                "firing at the enemy sector on the left (the".into(),
                "radar). Destroy every enemy vehicle to win.".into(),
                String::new(),
                "ARROWS/MOUSE  aim        ENTER/CLICK  fire".into(),
                "1-4 TAB WHEEL weapon     5 or B  barrage".into(),
                "ESC  pause    M  sound   P  palette".into(),
                "C  CRT effect            F11  fullscreen".into(),
                String::new(),
                "Deploying: ENTER places, R or right click".into(),
                "turns, A places the rest, F is ready.".into(),
            ],
        ),
        1 => {
            let mut v = vec![
                "What the ground does to a shell:".to_string(),
                String::new(),
            ];
            let mut seen = std::collections::BTreeSet::new();
            for t in &d.terrain {
                if !seen.insert(t.name.clone()) {
                    continue;
                }
                v.push(format!("{}: {}", t.name, t.description));
            }
            ("TERRAIN".into(), v)
        }
        2 => {
            let mut v = Vec::new();
            for a in &d.ammo {
                v.push(format!("{} {}: {}", a.key, a.name, a.description));
            }
            v.push(String::new());
            for veh in &d.vehicles {
                let what = match &veh.ability {
                    Ability::AntiAir { .. } => " Shoots down drones nearby.".to_string(),
                    Ability::Barrage { shots, .. } => format!(" Fires {shots} shells a turn."),
                    Ability::None if veh.armour > 1 => " Armoured.".into(),
                    Ability::None => String::new(),
                };
                v.push(format!(
                    "{} ({} cells).{}",
                    veh.name,
                    veh.orients[0].len(),
                    what
                ));
            }
            ("AMMUNITION AND VEHICLES".into(), v)
        }
        _ => (
            "CAMPAIGN AND NETWORK".into(),
            vec![
                "Win missions to open new theatres and".into(),
                "vehicles. Won vehicles can be added in".into(),
                "skirmish and network games.".into(),
                String::new(),
                "Network games work on the LAN and over".into(),
                "Tailscale. The host picks the map. Each side".into(),
                "keeps its own vehicles and reports every".into(),
                "hit; a sealed hash of the placement is".into(),
                "shown at the end and checked against every".into(),
                "report, so nobody can cheat.".into(),
                String::new(),
                "Game port TCP 7466, discovery UDP 7467.".into(),
            ],
        ),
    }
}

fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for w in s.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + w.len() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

fn draw_help(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    backdrop(c, p, app.now);
    let (title, lines) = help_page(app.help_page);
    title_bar(c, p, &format!("HELP {}/{}", app.help_page + 1, HELP_PAGES));
    c.panel(20, 26, W - 40, 216, p.panel, p.panel_light, p.panel_dark);
    center(c, 32, &title, p.accent);
    let mut y = 46;
    for l in &lines {
        for part in wrap(&font::plain(l), 52) {
            if y > 232 {
                break;
            }
            text(c, 32, y, &part, p.text);
            y += 10;
        }
        if l.is_empty() {
            y -= 4;
        }
    }
    text(c, 24, 252, "< PAGE", p.muted);
    let s = "PAGE >";
    text(c, W - 24 - font::width(s, 1), 252, s, p.muted);
    draw_menu(c, app);
}

fn draw_hosting(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    backdrop(c, p, app.now);
    title_bar(c, p, &app.menu_title());
    c.panel(70, 40, 340, 170, p.panel, p.panel_light, p.panel_dark);
    let dots = ".".repeat(((app.now * 2.0) as usize) % 4);
    if app.screen == Screen::Hosting {
        center(c, 52, &format!("WAITING FOR A PLAYER{dots}"), p.accent);
        center(c, 70, "ASK THEM TO JOIN ONE OF:", p.muted);
        let mut y = 86;
        for a in &app.host_addresses {
            let tag = if a.starts_with("100.") {
                "TAILSCALE"
            } else {
                "LAN"
            };
            center(c, y, &format!("{a}  {tag}"), p.text);
            y += 11;
        }
        if app.host_addresses.is_empty() {
            center(c, y, "NO NETWORK ADDRESS FOUND", p.bad);
            y += 11;
        }
        let port = app
            .net
            .as_ref()
            .and_then(|n| n.local_port())
            .unwrap_or(app.cfg.port);
        center(c, y + 6, &format!("PORT {port}"), p.muted);
        center(c, 186, "LAN PLAYERS SEE THIS GAME IN THEIR LIST", p.muted);
    } else {
        center(c, 80, &format!("CONNECTING{dots}"), p.accent);
        center(c, 100, &font::clip(&app.join_target, 40), p.text);
    }
    draw_menu(c, app);
}

fn draw_join(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    backdrop(c, p, app.now);
    title_bar(c, p, &app.menu_title());
    text(c, 50, 30, "GAMES ON YOUR LAN AND TAILSCALE PEERS", p.muted);
    if let Some(e) = &app.error {
        let w = font::width(&font::clip(e, 56), 1);
        c.fill(W / 2 - w / 2 - 4, 236, w + 8, 12, p.panel_dark);
        center(c, 238, &font::clip(e, 56), p.bad);
    }
    draw_menu(c, app);
}

fn draw_handover(c: &mut Canvas, app: &App) {
    let p = &app.pal;
    backdrop(c, p, app.now);
    let m = app.m.as_ref().expect("match");
    let to = m.handover_to.unwrap_or(0);
    c.panel(90, 70, 300, 120, p.panel, p.panel_light, p.panel_dark);
    center(c, 86, "HAND OVER", p.muted);
    font::draw_center(c, W / 2, 104, &m.names[to], p.accent, 2);
    let what = if m.battle.boards[to].is_none() {
        "TIME TO DEPLOY"
    } else {
        "YOUR TURN TO FIRE"
    };
    center(c, 130, what, p.text);
    center(c, 150, "THE OTHER PLAYER LOOKS AWAY", p.muted);
    center(c, 170, "PRESS ENTER", p.accent);
}

/// Draw whatever the app shows now.
pub fn draw(app: &mut App, c: &mut Canvas) {
    let p = app.pal.clone();
    match app.screen {
        Screen::Title => draw_title(c, app),
        Screen::Battle => draw_battle(c, app),
        Screen::Place => draw_place(c, app),
        Screen::Handover => draw_handover(c, app),
        Screen::Campaign => draw_campaign(c, app),
        Screen::Briefing => draw_briefing(c, app),
        Screen::Help => draw_help(c, app),
        Screen::Hosting | Screen::Connecting => draw_hosting(c, app),
        Screen::Join => draw_join(c, app),
        Screen::Pause | Screen::ConfirmResign => {
            let in_battle = app
                .m
                .as_ref()
                .is_some_and(|m| m.placing.is_none() && m.handover_to.is_none());
            if in_battle {
                draw_battle(c, app);
                c.tint(0, 0, W, H, p.panel_dark, 0.6);
            } else {
                backdrop(c, &p, app.now);
            }
            let n = app.items().len() as i32;
            let (mx, my, mw, rh) = menu_layout(app);
            c.panel(
                mx - 14,
                my - 26,
                mw + 28,
                n * rh + 34,
                p.panel,
                p.panel_light,
                p.panel_dark,
            );
            center(c, my - 18, &app.menu_title(), p.accent);
            draw_menu(c, app);
        }
        _ => {
            backdrop(c, &p, app.now);
            title_bar(c, &p, &app.menu_title());
            if app.screen == Screen::Main {
                font::draw_center(c, W / 2, 30, "NIRUTANK", p.accent, 3);
            }
            draw_menu(c, app);
            if app.screen == Screen::Settings {
                let hint = "LEFT AND RIGHT CHANGE A VALUE";
                tiny(c, W / 2 - tiny_width(hint) / 2, H - 10, hint, p.muted);
            }
        }
    }
    if let Some((msg, _)) = &app.toast {
        let s = font::clip(msg, 56);
        let w = font::width(&s, 1);
        let y = if app.screen == Screen::Battle {
            BAR_Y - 28
        } else {
            H - 24
        };
        c.panel(
            W / 2 - w / 2 - 6,
            y,
            w + 12,
            14,
            p.panel_dark,
            p.accent,
            p.panel_dark,
        );
        center(c, y + 3, &s, p.text);
    }
}

/// The application icon: a radar scope with a tank on it.
pub fn icon_canvas(size: i32) -> Canvas {
    let p = Palette::builtin("field");
    let mut c = Canvas::new(size, size);
    c.clear(KEY);
    let r = size / 2 - 1;
    let (cx, cy) = (size / 2, size / 2);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x - cx, y - cy);
            let d2 = dx * dx + dy * dy;
            if d2 <= r * r {
                let a = (dy as f32).atan2(dx as f32);
                let mut diff = -0.7 - a;
                while diff < 0.0 {
                    diff += 2.0 * PI;
                }
                let glow = if diff < 1.4 {
                    (1.0 - diff / 1.4) * 0.6
                } else {
                    0.0
                };
                let base = blend(p.radar[0], p.radar[1], 0.6);
                c.set(x, y, blend(base, p.radar[3], glow));
                if d2 >= (r - size / 24 - 1) * (r - size / 24 - 1) {
                    c.set(x, y, p.radar[3]);
                }
            }
        }
    }
    for k in 1..3 {
        let rr = r * k / 3;
        for s in 0..(rr * 8) {
            let a = s as f32 / (rr * 8) as f32 * 2.0 * PI;
            c.set(
                cx + (a.cos() * rr as f32) as i32,
                cy + (a.sin() * rr as f32) as i32,
                p.radar[2],
            );
        }
    }
    let d = Data::get();
    if let Some(t) = d.vehicle("tank") {
        let cs = (size / 7).max(4);
        let s = sprites::vehicle(t, 0, cs, &p.hull, false);
        blit(&mut c, &s, cx - s.w / 2, cy - s.h / 2 + size / 8, 1.0);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sectors_fit_beside_each_other_on_every_board() {
        for s in &Data::get().sizes {
            let (lx, ly, cs) = sector(s.n, true);
            let (rx, _, _) = sector(s.n, false);
            let size = cs * s.n as i32;
            assert!(lx > 8 && ly >= TOP && ly + size < BAR_Y - 14, "{}", s.n);
            assert!(lx + size + 16 < rx, "{}", s.n);
            assert!(rx + size < W - 2, "{}", s.n);
            assert!(cs >= 12, "cells too small at {}", s.n);
            let (px, py, pcs) = place_origin(s.n);
            assert!(px + pcs * s.n as i32 + 8 < ROSTER_X && py + pcs * s.n as i32 <= H - 10);
            let most = s.roster.len() + Data::get().unlockable().len();
            assert!(ROSTER_Y + most as i32 * ROSTER_H <= 184);
        }
    }

    #[test]
    fn wrap_keeps_words() {
        let w = wrap("aaa bbb ccc ddd", 7);
        assert_eq!(w, vec!["aaa bbb", "ccc ddd"]);
    }
}
