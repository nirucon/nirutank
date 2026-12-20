//! Pixel art made at run time, so it fits every cell size and palette:
//! top-down vehicles (drawn facing right, then turned with the cells),
//! burnt wrecks, terrain tiles, and the tiny coordinate font.
//!
//! Every vehicle is drawn on a transparent canvas, then outlined and given
//! a light upper edge and a shaded lower edge, so all of them share one
//! look whatever their shape.
use super::canvas::{blend, Canvas};
use super::palette::{Palette, LOOKS};
use crate::data::Data;

/// The transparent colour of sprite canvases.
pub const KEY: u32 = 0xff00ff;

/// Colours a vehicle is drawn with: outline, shade, body, light, detail.
pub type Hull = [u32; 5];

/// Wreck colours from a palette.
pub fn wreck_hull(p: &Palette) -> Hull {
    [
        0x000000,
        p.wreck[0],
        p.wreck[1],
        p.wreck[2],
        blend(p.wreck[2], p.fire[0], 0.4),
    ]
}

fn hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add((y as u32).wrapping_mul(0x85eb_ca77))
        .wrapping_add(salt.wrapping_mul(0xc2b2_ae3d));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h
}

fn disc(c: &mut Canvas, cx: i32, cy: i32, r: i32, col: u32) {
    for y in -r..=r {
        for x in -r..=r {
            if x * x + y * y <= r * r + r / 2 {
                c.set(cx + x, cy + y, col);
            }
        }
    }
}

fn line(c: &mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, col: u32) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    loop {
        c.set(x, y, col);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// Tracks along the top and bottom edge of a hull.
fn tracks(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, t: i32, col: &Hull) {
    for (ty, th) in [(y, t), (y + h - t, t)] {
        c.fill(x, ty, w, th, col[1]);
        let step = (t + 1).max(3);
        let mut xx = x + 1;
        while xx < x + w - 1 {
            c.fill(xx, ty, 1, th, col[0]);
            xx += step;
        }
    }
}

/// Draw vehicle `v` facing right into a canvas of its orientation-0 size.
fn design(v: usize, cs: i32, col: &Hull, wreck: bool) -> Canvas {
    let d = Data::get();
    let veh = &d.vehicles[v];
    let (w, h) = (veh.w * cs, veh.h * cs);
    let mut c = Canvas::new(w, h);
    c.clear(KEY);
    let m = (cs / 8).max(1);
    let s = |f: f32| ((cs as f32) * f).round() as i32;
    let body = col[2];
    let light = col[3];
    let dark = col[1];
    let detail = col[4];
    match veh.sprite.as_str() {
        "jeep" => {
            let (x0, y0, bw, bh) = (m * 2, s(0.22), w - m * 4, cs - s(0.44));
            // Wheels.
            for wx in [x0 + s(0.2), x0 + bw - s(0.55)] {
                c.fill(wx, y0 - s(0.1), s(0.35), s(0.14), col[0]);
                c.fill(wx, y0 + bh - s(0.04), s(0.35), s(0.14), col[0]);
            }
            c.fill(x0, y0, bw, bh, body);
            c.fill(x0 + bw - s(0.6), y0 + m, s(0.45), bh - 2 * m, light);
            // Windscreen and seats.
            c.fill(x0 + bw - s(0.75), y0 + m, m.max(1), bh - 2 * m, detail);
            c.fill(x0 + s(0.5), y0 + m * 2, s(0.3), bh - m * 4, dark);
            c.fill(x0 + s(0.9), y0 + m * 2, s(0.3), bh - m * 4, dark);
            // Spare wheel at the back.
            disc(&mut c, x0 + m, y0 + bh / 2, s(0.12).max(1), col[0]);
        }
        "truck" | "radar" => {
            let len = if veh.sprite == "radar" { 3 * cs } else { w };
            let (y0, bh) = (s(0.18), cs - s(0.36));
            // Wheels in pairs.
            for k in 0..(len / cs) {
                let wx = k * cs + s(0.3);
                c.fill(wx, y0 - s(0.08), s(0.4), s(0.12), col[0]);
                c.fill(wx, y0 + bh - s(0.04), s(0.4), s(0.12), col[0]);
            }
            // Cargo bed with canvas ribs, cab at the front.
            let cab = s(0.85);
            c.fill(m, y0, len - cab - m * 2, bh, body);
            let mut rx = m + s(0.3);
            while rx < len - cab - m {
                c.fill(rx, y0, 1, bh, light);
                rx += s(0.35).max(2);
            }
            c.fill(len - cab, y0 + m, cab - m, bh - 2 * m, light);
            c.fill(len - cab + m, y0 + m * 2, s(0.25), bh - 4 * m, detail);
            if veh.sprite == "radar" {
                // The dish on its trailer in the cell below the back.
                let (cx, cy) = (cs / 2, cs + cs / 2);
                c.fill(cx - 1, cs - s(0.2), 2, s(0.4), col[0]);
                disc(&mut c, cx, cy, s(0.36), body);
                disc(&mut c, cx, cy, s(0.24), light);
                disc(&mut c, cx, cy, s(0.08).max(1), detail);
                line(&mut c, cx, cy, cx + s(0.3), cy - s(0.3), dark);
            }
        }
        "tank" => {
            let (y0, bh) = (s(0.1), cs - s(0.2));
            tracks(&mut c, m, y0, w - 2 * m, bh, s(0.2).max(2), col);
            c.fill(m * 2, y0 + s(0.2), w - 4 * m, bh - s(0.4), body);
            // Turret and gun.
            let tx = w * 4 / 10;
            disc(&mut c, tx, cs / 2, s(0.32), light);
            disc(&mut c, tx, cs / 2, s(0.2), body);
            c.fill(
                tx,
                cs / 2 - m.max(1) / 2 - 1,
                w - tx - m,
                (m + 1).max(2),
                dark,
            );
            c.fill(w - m * 3, cs / 2 - m - 1, m * 2, m * 2 + 2, col[0]);
            c.set(tx - s(0.1), cs / 2 - s(0.1), detail);
        }
        "command" => {
            let (y0, bh) = (s(0.14), cs - s(0.28));
            for k in 0..(w / cs) {
                let wx = k * cs + s(0.3);
                c.fill(wx, y0 - s(0.06), s(0.4), s(0.12), col[0]);
                c.fill(wx, y0 + bh - s(0.06), s(0.4), s(0.12), col[0]);
            }
            c.fill(m, y0, w - 2 * m, bh, body);
            c.fill(w - s(0.9), y0 + m, s(0.75), bh - 2 * m, light);
            // Roof boxes, hatches and antennas.
            c.fill(s(0.5), y0 + m * 2, s(1.4), bh - 4 * m, dark);
            c.fill(s(2.2), y0 + m * 2, s(1.0), bh - 4 * m, light);
            for ax in [s(0.8), s(1.6), s(3.4)] {
                line(&mut c, ax, cs / 2, ax - s(0.4), y0 - s(0.05), detail);
                c.set(ax, cs / 2, col[0]);
            }
        }
        "antiair" => {
            let (y0, bh) = (s(0.12), cs - s(0.24));
            tracks(&mut c, m, y0, w - 2 * m, bh, s(0.2).max(2), col);
            c.fill(m * 2, y0 + s(0.2), w - 4 * m, bh - s(0.4), body);
            let tx = w / 2 - s(0.2);
            disc(&mut c, tx, cs / 2, s(0.3), light);
            // Twin barrels raised toward the front.
            for off in [-s(0.12), s(0.12)] {
                line(
                    &mut c,
                    tx,
                    cs / 2 + off,
                    w - m,
                    cs / 2 + off - s(0.25),
                    col[0],
                );
            }
            c.fill(tx - s(0.5), cs / 2 - s(0.1), s(0.25), s(0.2), detail);
        }
        "artillery" => {
            // Trail legs at the back, wheels, shield and a long barrel.
            line(&mut c, m, s(0.2), s(1.1), cs / 2, dark);
            line(&mut c, m, cs - s(0.2), s(1.1), cs / 2, dark);
            line(&mut c, m + 1, s(0.2), s(1.1) + 1, cs / 2, dark);
            line(&mut c, m + 1, cs - s(0.2), s(1.1) + 1, cs / 2, dark);
            c.fill(s(1.1), s(0.08), s(0.5), s(0.2), col[0]);
            c.fill(s(1.1), cs - s(0.28), s(0.5), s(0.2), col[0]);
            c.fill(s(1.0), s(0.25), s(0.8), cs - s(0.5), body);
            c.fill(s(1.75), s(0.15), s(0.2), cs - s(0.3), light);
            c.fill(s(1.6), cs / 2 - 1, w - s(1.6) - m, 3.max(m + 1), dark);
            c.fill(w - m * 3, cs / 2 - 2, m * 2, 5, col[0]);
        }
        "carrier" => {
            let (y0, bh) = (s(0.1), cs - s(0.2));
            for k in 0..(w / cs) {
                let wx = k * cs + s(0.3);
                c.fill(wx, y0 - s(0.04), s(0.42), s(0.14), col[0]);
                c.fill(wx, y0 + bh - s(0.1), s(0.42), s(0.14), col[0]);
            }
            c.fill(m, y0 + s(0.06), w - 2 * m - s(0.3), bh - s(0.12), body);
            // A sloped front plate.
            for i in 0..s(0.3) {
                c.fill(
                    w - m - s(0.3) + i,
                    y0 + s(0.06) + i,
                    1,
                    bh - s(0.12) - 2 * i,
                    light,
                );
            }
            // Armour seams and hatches.
            let mut sx = s(0.8);
            while sx < w - s(0.6) {
                c.fill(sx, y0 + s(0.1), 1, bh - s(0.2), dark);
                sx += cs;
            }
            c.fill(s(0.3), cs / 2 - s(0.15), s(0.3), s(0.3), detail);
            c.fill(s(1.5), cs / 2 - s(0.15), s(0.3), s(0.3), detail);
        }
        "snowcat" => {
            // Two broad tracks, a cabin with windows and a blade in front.
            let t = s(0.45);
            tracks(&mut c, m, m, w - 2 * m - s(0.25), h - 2 * m, t, col);
            c.fill(s(0.35), t + m, w - s(0.9), h - 2 * t - 2 * m, body);
            c.fill(s(0.6), t + m * 2, s(0.9), h - 2 * t - 4 * m, light);
            let mut wy = t + m * 3;
            while wy < h - t - m * 3 {
                c.fill(s(1.2), wy, s(0.2), m.max(1), detail);
                wy += m * 3;
            }
            c.fill(w - s(0.3), m, s(0.2), h - 2 * m, light);
            c.fill(w - s(0.12), m, m, h - 2 * m, col[0]);
        }
        _ => {
            // A plain hull over every cell.
            for &(x, y) in &veh.orients[0] {
                c.fill(x * cs + m, y * cs + m, cs - 2 * m, cs - 2 * m, body);
            }
            for &(x, y) in &veh.orients[0] {
                for &(nx, ny) in &veh.orients[0] {
                    if nx == x + 1 && ny == y {
                        c.fill(x * cs + cs - m, y * cs + m, 2 * m, cs - 2 * m, body);
                    }
                    if ny == y + 1 && nx == x {
                        c.fill(x * cs + m, y * cs + cs - m, cs - 2 * m, 2 * m, body);
                    }
                }
            }
        }
    }
    if wreck {
        // Burn holes and soot.
        for y in 0..h {
            for x in 0..w {
                if c.get(x, y) != KEY {
                    let r = hash(x, y, v as u32) % 100;
                    if r < 14 {
                        c.set(x, y, col[0]);
                    } else if r < 22 {
                        c.set(x, y, col[4]);
                    }
                }
            }
        }
    }
    finish(&mut c, col);
    c
}

/// Outline the shape and give it a light top and a dark bottom edge.
fn finish(c: &mut Canvas, col: &Hull) {
    let src = c.clone();
    let solid = |x: i32, y: i32| x >= 0 && y >= 0 && x < src.w && y < src.h && src.get(x, y) != KEY;
    for y in 0..c.h {
        for x in 0..c.w {
            if solid(x, y) {
                if !solid(x, y - 1) || !solid(x - 1, y) {
                    let v = src.get(x, y);
                    c.set(x, y, blend(v, col[3], 0.55));
                }
                if !solid(x, y + 1) || !solid(x + 1, y) {
                    let v = src.get(x, y);
                    c.set(x, y, blend(v, col[0], 0.45));
                }
                if !solid(x - 1, y) && !solid(x + 1, y) && !solid(x, y - 1) && !solid(x, y + 1) {
                    c.set(x, y, col[0]);
                }
            } else if solid(x - 1, y) || solid(x + 1, y) || solid(x, y - 1) || solid(x, y + 1) {
                c.set(x, y, col[0]);
            }
        }
    }
}

/// Turn a canvas by `o` quarter turns clockwise.
pub fn rotate(src: &Canvas, o: u8) -> Canvas {
    match o % 4 {
        0 => src.clone(),
        1 => {
            let mut c = Canvas::new(src.h, src.w);
            for y in 0..src.h {
                for x in 0..src.w {
                    c.set(src.h - 1 - y, x, src.get(x, y));
                }
            }
            c
        }
        2 => {
            let mut c = Canvas::new(src.w, src.h);
            for y in 0..src.h {
                for x in 0..src.w {
                    c.set(src.w - 1 - x, src.h - 1 - y, src.get(x, y));
                }
            }
            c
        }
        _ => {
            let mut c = Canvas::new(src.h, src.w);
            for y in 0..src.h {
                for x in 0..src.w {
                    c.set(y, src.w - 1 - x, src.get(x, y));
                }
            }
            c
        }
    }
}

/// A vehicle sprite in orientation `o` for cells of `cs` pixels.
pub fn vehicle(v: usize, o: u8, cs: i32, col: &Hull, wreck: bool) -> Canvas {
    rotate(&design(v, cs, col, wreck), o)
}

/// Copy a sprite onto `c` at (x, y), skipping transparent pixels; with
/// `alpha` < 1 it is mixed into what is below.
pub fn blit(c: &mut Canvas, s: &Canvas, x: i32, y: i32, alpha: f32) {
    for yy in 0..s.h {
        for xx in 0..s.w {
            let v = s.get(xx, yy);
            if v == KEY {
                continue;
            }
            if alpha >= 1.0 {
                c.set(x + xx, y + yy, v);
            } else {
                let under = c.get(x + xx, y + yy);
                c.set(x + xx, y + yy, blend(under, v, alpha));
            }
        }
    }
}

/// One terrain tile at (x, y) of `cs` pixels for map cell (mx, my).
/// `pair` is (base, detail); `look` picks the drawing.
#[allow(clippy::too_many_arguments)]
pub fn tile(
    c: &mut Canvas,
    x: i32,
    y: i32,
    cs: i32,
    look: usize,
    pair: (u32, u32),
    mx: i32,
    my: i32,
) {
    let (base, det) = pair;
    c.fill(x, y, cs, cs, base);
    let s = |f: f32| ((cs as f32) * f).round() as i32;
    let hh = |k: u32| hash(mx, my, k);
    match LOOKS.get(look).copied().unwrap_or("open") {
        "forest" | "palms" => {
            let palms = LOOKS[look] == "palms";
            let n = if cs >= 15 { 3 } else { 2 };
            for k in 0..n as u32 {
                let tx = x + s(0.2) + (hh(k) % (cs as u32 - s(0.4) as u32).max(1)) as i32;
                let ty = y + s(0.2) + (hh(k + 7) % (cs as u32 - s(0.4) as u32).max(1)) as i32;
                let r = s(0.22).max(2);
                if palms {
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1)] {
                        line(c, tx, ty, tx + dx * r, ty + dy * r, det);
                    }
                    c.set(tx, ty, blend(det, 0x000000, 0.4));
                } else {
                    disc(c, tx + 1, ty + 1, r, blend(det, 0x000000, 0.35));
                    disc(c, tx, ty, r, det);
                    c.set(tx - r / 2, ty - r / 2, blend(det, 0xffffff, 0.25));
                }
            }
        }
        "hills" | "dunes" => {
            // Contour arcs.
            let phase = (hh(1) % 3) as i32;
            for k in 0..3 {
                let yy = y + s(0.25) + k * s(0.25) + phase - 1;
                let x0 = x + s(0.15) + k;
                let x1 = x + cs - s(0.15) - k;
                for xx in x0..x1 {
                    let t = (xx - x0) as f32 / ((x1 - x0).max(1)) as f32;
                    let bump = ((t * std::f32::consts::PI).sin() * s(0.12) as f32) as i32;
                    c.set(xx, yy - bump, det);
                }
            }
        }
        "water" | "ice" => {
            let ice = LOOKS[look] == "ice";
            for k in 0..2 {
                let yy = y + s(0.3) + k * s(0.4);
                let xx = x + (hh(k as u32) % (cs as u32 / 2).max(1)) as i32;
                let len = s(0.35);
                if ice {
                    line(c, xx, yy, xx + len, yy + s(0.15), det);
                } else {
                    c.fill(xx, yy, len / 2, 1, det);
                    c.fill(xx + len / 2, yy - 1, len / 2, 1, det);
                }
            }
        }
        "ruins" => {
            let w = s(0.35);
            for k in 0..2u32 {
                let bx = x + s(0.1) + (hh(k) % (cs as u32 - w as u32).max(1)) as i32;
                let by = y + s(0.1) + (hh(k + 3) % (cs as u32 - w as u32).max(1)) as i32;
                c.fill(bx, by, w, s(0.12).max(1), det);
                c.fill(bx, by, s(0.12).max(1), w, det);
            }
            for k in 0..4u32 {
                let px = x + (hh(k + 10) % cs as u32) as i32;
                let py = y + (hh(k + 20) % cs as u32) as i32;
                c.set(px, py, blend(det, 0xffffff, 0.2));
            }
        }
        _ => {
            // Open ground, sand and snow: tufts, grains or sparkle.
            for k in 0..3u32 {
                let px = x + (hh(k) % cs as u32) as i32;
                let py = y + (hh(k + 5) % cs as u32) as i32;
                c.set(px, py, det);
                if k == 0 {
                    c.set(px + 1, py, det);
                }
            }
        }
    }
}

/// The 3x5 font of the coordinates (A to Z and 0 to 9).
#[rustfmt::skip]
const TINY: [(char, [u8; 5]); 36] = [
    ('0', [7, 5, 5, 5, 7]), ('1', [2, 6, 2, 2, 7]), ('2', [7, 1, 7, 4, 7]),
    ('3', [7, 1, 3, 1, 7]), ('4', [5, 5, 7, 1, 1]), ('5', [7, 4, 7, 1, 7]),
    ('6', [7, 4, 7, 5, 7]), ('7', [7, 1, 1, 2, 2]), ('8', [7, 5, 7, 5, 7]),
    ('9', [7, 5, 7, 1, 7]), ('A', [2, 5, 7, 5, 5]), ('B', [6, 5, 6, 5, 6]),
    ('C', [3, 4, 4, 4, 3]), ('D', [6, 5, 5, 5, 6]), ('E', [7, 4, 6, 4, 7]),
    ('F', [7, 4, 6, 4, 4]), ('G', [3, 4, 5, 5, 3]), ('H', [5, 5, 7, 5, 5]),
    ('I', [7, 2, 2, 2, 7]), ('J', [1, 1, 1, 5, 2]), ('K', [5, 5, 6, 5, 5]),
    ('L', [4, 4, 4, 4, 7]), ('M', [5, 7, 7, 5, 5]), ('N', [6, 5, 5, 5, 5]),
    ('O', [2, 5, 5, 5, 2]), ('P', [6, 5, 6, 4, 4]), ('Q', [2, 5, 5, 6, 3]),
    ('R', [6, 5, 6, 5, 5]), ('S', [3, 4, 2, 1, 6]), ('T', [7, 2, 2, 2, 2]),
    ('U', [5, 5, 5, 5, 7]), ('V', [5, 5, 5, 5, 2]), ('W', [5, 5, 7, 7, 5]),
    ('X', [5, 5, 2, 5, 5]), ('Y', [5, 5, 2, 2, 2]), ('Z', [7, 1, 2, 4, 7]),
];

/// Draw tiny text (3x5 glyphs, 4 pixels apart).
pub fn tiny(c: &mut Canvas, x: i32, y: i32, text: &str, col: u32) {
    let mut cx = x;
    for ch in text.chars() {
        let up = ch.to_ascii_uppercase();
        if let Some((_, rows)) = TINY.iter().find(|(k, _)| *k == up) {
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..3 {
                    if bits & (4 >> rx) != 0 {
                        c.set(cx + rx, y + ry as i32, col);
                    }
                }
            }
        }
        cx += 4;
    }
}

pub fn tiny_width(text: &str) -> i32 {
    text.chars().count() as i32 * 4 - 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{cells_of, Placed};

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn sprites_cover_their_cells_in_every_turn() {
        let d = Data::get();
        let p = Palette::builtin("field");
        for v in 0..d.vehicles.len() {
            for o in 0..4u8 {
                for cs in [14, 19, 24] {
                    let s = vehicle(v, o, cs, &p.hull, false);
                    let cells = cells_of(v, Placed { x: 0, y: 0, o });
                    let w = cells.iter().map(|c| c.0).max().unwrap() + 1;
                    let h = cells.iter().map(|c| c.1).max().unwrap() + 1;
                    assert_eq!((s.w, s.h), (w * cs, h * cs), "{} {o}", d.vehicles[v].id);
                    // Every cell of the shape shows some of the vehicle.
                    for (cx, cy) in cells {
                        let mut any = false;
                        for y in cy * cs..(cy + 1) * cs {
                            for x in cx * cs..(cx + 1) * cs {
                                any |= s.get(x, y) != KEY;
                            }
                        }
                        assert!(
                            any,
                            "{} o{o} cs{cs}: cell {cx},{cy} empty",
                            d.vehicles[v].id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rotation_round_trip() {
        let mut c = Canvas::new(5, 3);
        for (i, px) in c.px.iter_mut().enumerate() {
            *px = i as u32;
        }
        let r = rotate(&rotate(&rotate(&rotate(&c, 1), 1), 1), 1);
        assert_eq!(r.px, c.px);
        assert_eq!(rotate(&c, 2).px, rotate(&rotate(&c, 1), 1).px);
        assert_eq!(rotate(&c, 3).px, rotate(&rotate(&c, 2), 1).px);
    }

    #[test]
    fn tiny_font_has_every_coordinate() {
        let mut c = Canvas::new(80, 8);
        tiny(&mut c, 0, 0, "ABCDEFGHIJKLMNOP0123456789", 0xffffff);
        assert!(c.px.iter().filter(|&&p| p != 0).count() > 100);
    }
}
