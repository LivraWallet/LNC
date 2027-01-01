use super::canvas::{blend, grain, Canvas, Ink, FOREST, GROUND, LIME, MINT, RED, TEXT};
use livra_link::{Tiles, SIDE};
use std::f32::consts::TAU;

pub const LOGO: &[&str] = &["###.....", "###....x", "###...xx", "###..xxx", "###.xxxx", "###.....", "###.....", "#######.", "######..", "#####..."];
pub const SERVER: &[&str] = &[".########.", ".#......#.", ".#.x.++.#.", ".#......#.", ".########.", ".#......#.", ".#.x.++.#.", ".#......#.", ".########.", "....++....", ".++++++++."];
pub const LENS: &[&str] = &["..####....", ".#....#...", "#..++..#..", "#.+....#..", "#......#..", ".#....#...", "..####x...", ".......x..", "........x.", ".........x"];
pub const ONION: &[&str] = &[".....#.....", "....##.....", "....#......", "...###.....", "..#.+.#....", ".#.+x+.#...", "#.+.x.+.#..", "#.+.x.+.#..", "#.+.x.+.#..", ".#.+x+.#...", "..#.+.#....", "...###....."];
pub const PHONE: &[&str] = &[".######.", ".#....#.", ".#.++.#.", ".#.++.#.", ".#....#.", ".#.xx.#.", ".#.xx.#.", ".#....#.", ".######.", ".#.++.#.", ".######."];
pub const CHECK: &[&str] = &[".........#", "........##", ".......##.", "......##..", "x....##...", "xx..##....", ".xx##.....", "..xx......"];
pub const CROSS: &[&str] = &["!......!", "!!....!!", ".!!..!!.", "..!!!!..", "..!!!!..", ".!!..!!.", "!!....!!", "!......!"];
pub const MESH: &[&str] = &[".....##.....", ".....##.....", "....+..+....", "...+....+...", "..+..xx..+..", "##+++xx+++##", "##+++xx+++##", "..+..xx..+..", "...+....+...", "....+..+....", ".....##.....", ".....##....."];

const LIT: [Ink; 4] = [LIME, (143, 227, 184), (223, 247, 192), (120, 224, 178)];

#[derive(Clone, Copy)]
struct Piece {
    x: f32,
    y: f32,
    ink: Ink,
}

pub struct Picture(Vec<Piece>);

impl Picture {
    pub fn of(rows: &[&str]) -> Self {
        let (width, height) = (rows.first().map_or(0, |row| row.len()) as f32, rows.len() as f32);
        let place = |(y, row): (usize, &&str)| {
            row.bytes()
                .enumerate()
                .filter_map(|(x, kind)| {
                    let ink = match kind {
                        b'#' => LIME,
                        b'+' => blend(FOREST, MINT, 0.62),
                        b'x' => TEXT,
                        b'!' => RED,
                        _ => return None,
                    };
                    Some(Piece { x: x as f32 - width / 2.0, y: y as f32 - height / 2.0, ink })
                })
                .collect::<Vec<_>>()
        };
        Self(rows.iter().enumerate().flat_map(place).collect())
    }

    pub fn of_code(tiles: &Tiles) -> Self {
        let middle = SIDE as f32 / 2.0;
        Self(lit(tiles).map(|(row, column)| Piece { x: column as f32 - middle, y: row as f32 - middle, ink: hue(row, column) }).collect())
    }
}

fn lit(tiles: &Tiles) -> impl Iterator<Item = (usize, usize)> + '_ {
    tiles.iter().enumerate().flat_map(|(row, line)| line.iter().enumerate().filter(|(_, lit)| **lit).map(move |(column, _)| (row, column)))
}

fn hue(row: usize, column: usize) -> Ink {
    LIT[(grain(column as i32, row as i32, 5) * LIT.len() as f32) as usize % LIT.len()]
}

pub fn ease(share: f32) -> f32 {
    1.0 - (1.0 - share.clamp(0.0, 1.0)).powi(3)
}

pub fn morph(canvas: &mut Canvas, center: (i32, i32), from: Option<&Picture>, to: &Picture, seconds: f32) {
    let count = from.map_or(0, |from| from.0.len()).max(to.0.len());
    for index in 0..count {
        let target = to.0[index * to.0.len() / count];
        let delay = grain(index as i32, 3, 9) * 0.35;
        let share = ease((seconds - delay) / 0.55);
        let source = match from {
            Some(from) => from.0[index * from.0.len() / count],
            None => {
                let angle = grain(index as i32, 1, 4) * TAU;
                let away = 9.0 + grain(index as i32, 2, 8) * 7.0;
                Piece { x: target.x + angle.cos() * away, y: target.y + angle.sin() * away * 0.7, ink: GROUND }
            }
        };
        if from.is_none() && share <= 0.0 {
            continue;
        }
        let (x, y) = (source.x + (target.x - source.x) * share, source.y + (target.y - source.y) * share);
        let shine = if share >= 1.0 { ((seconds * 1.6 - (target.x + target.y) * 0.09).rem_euclid(4.2) - 0.25).abs() } else { 1.0 };
        let ink = blend(source.ink, target.ink, share);
        canvas.tile(center.0 + x.round() as i32 * 2, center.1 + y.round() as i32, if shine < 0.25 { blend(ink, TEXT, 0.55) } else { ink });
    }
}

pub fn field(canvas: &mut Canvas, center: (i32, i32), reach: (i32, i32), seconds: f32) {
    for row in -reach.1..=reach.1 {
        for column in -reach.0..=reach.0 {
            let away = (column as f32 / reach.0 as f32).hypot(row as f32 / reach.1 as f32);
            let seed = grain(column, row, 21);
            if away >= 1.0 || seed > 0.34 {
                continue;
            }
            let wave = 0.5 + 0.5 * (seconds * (0.5 + seed * 1.6) + seed * 40.0).sin();
            canvas.tile(center.0 + column * 2, center.1 + row, blend(GROUND, MINT, (1.0 - away) * 0.34 * wave));
        }
    }
}

pub fn sweep(canvas: &mut Canvas, center: (i32, i32), seconds: f32) {
    for row in -7i32..=7 {
        for column in -7i32..=7 {
            let away = (column as f32).hypot(row as f32);
            if away > 7.3 {
                continue;
            }
            let turn = ((row as f32).atan2(column as f32) - seconds * 2.6).rem_euclid(TAU) / TAU;
            let glow = turn.powi(4) * 0.5 + if (away - (seconds * 4.0) % 8.0).abs() < 0.6 { 0.16 } else { 0.0 };
            canvas.tile(center.0 + column * 2, center.1 + row, blend(GROUND, MINT, 0.05 + glow));
        }
    }
}

pub fn code(canvas: &mut Canvas, corner: (i32, i32), tiles: &Tiles, large: bool, shown: f32) {
    let side = SIDE as i32;
    let quiet = if large { 1 } else { 2 };
    for row in -quiet..side + quiet {
        for column in -2..side + 2 {
            let inside = (0..side).contains(&row) && (0..side).contains(&column);
            let on = inside && tiles[row as usize][column as usize] && grain(column, row, 33) <= shown;
            let ink = if on { hue(row as usize, column as usize) } else { FOREST };
            if large {
                canvas.tile(corner.0 + (column + 2) * 2, corner.1 + row + quiet, ink);
            } else {
                canvas.half(corner.0 + column + 2, corner.1 * 2 + row + quiet, ink);
            }
        }
    }
}

pub fn code_size(large: bool) -> (i32, i32) {
    let side = SIDE as i32;
    if large { ((side + 4) * 2, side + 2) } else { (side + 4, (side + 4) / 2) }
}

pub fn pulse(canvas: &mut Canvas, x: i32, y: i32, width: i32, seconds: f32) {
    let head = (seconds * 14.0) % (width as f32 + 6.0);
    for place in 0..width {
        let behind = head - place as f32;
        let glow = if (0.0..6.0).contains(&behind) { 1.0 - behind / 6.0 } else { 0.0 };
        canvas.tile(x + place * 2, y, blend(FOREST, LIME, glow));
    }
}
