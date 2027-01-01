use livra_link::{code, collect, gather, reader, Invite, Part, Tiles, SIDE};

fn noise(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % 10_000) as f32 / 10_000.0
}

fn invite(seed: u64) -> Invite {
    let mut seed = seed;
    let mut fill = || std::array::from_fn(|_| (noise(&mut seed) * 255.0) as u8);
    let (key, secret) = (fill(), fill());
    Invite { id: key[..16].try_into().unwrap(), key, secret }
}

struct View {
    size: f32,
    angle: f32,
    lean: f32,
    grain: f32,
    wall: f32,
    blur: usize,
}

fn photograph(tiles: &Tiles, view: &View, seed: u64) -> (Vec<u8>, usize, usize) {
    let (width, height) = (1280, 720);
    let mut seed = seed;
    let mut picture = vec![0f32; width * height];
    let (sin, cos) = view.angle.to_radians().sin_cos();
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x as f32 - 660.0, y as f32 - 350.0);
            let depth = 1.0 + view.lean * dx / 640.0;
            let (u, v) = ((cos * dx + sin * dy) / depth / view.size, (cos * dy - sin * dx) / depth / view.size);
            let (column, row) = ((u + 0.5) * SIDE as f32, (v + 0.5) * SIDE as f32);
            let quiet = (-2.0..SIDE as f32 + 2.0).contains(&column) && (-2.0..SIDE as f32 + 2.0).contains(&row);
            let inside = column >= 0.0 && row >= 0.0 && column < SIDE as f32 && row < SIDE as f32;
            let light = if inside && tiles[row as usize][column as usize] { 190.0 } else if quiet { 42.0 } else { view.wall };
            picture[y * width + x] = light * (0.7 + 0.3 * x as f32 / width as f32);
        }
    }
    let reach = view.blur;
    let soft = (0..width * height)
        .map(|at| {
            let (x, y) = (at % width, at / width);
            let mut sum = 0.0;
            let mut count = 0.0;
            for row in y.saturating_sub(reach)..(y + reach + 1).min(height) {
                for column in x.saturating_sub(reach)..(x + reach + 1).min(width) {
                    sum += picture[row * width + column];
                    count += 1.0;
                }
            }
            (sum / count + (noise(&mut seed) - 0.5) * view.grain).clamp(0.0, 255.0) as u8
        })
        .collect();
    (soft, width, height)
}

fn seen(tiles: &Tiles, view: &View, seed: u64) -> Option<Part> {
    let (picture, width, height) = photograph(tiles, view, seed);
    reader::read(&picture, width, height, width)
}

#[test]
fn every_frame_is_read_from_a_tilted_noisy_picture() {
    let views = [
        View { size: 420.0, angle: 0.0, lean: 0.0, grain: 0.0, wall: 30.0, blur: 0 },
        View { size: 300.0, angle: 12.0, lean: 0.15, grain: 40.0, wall: 220.0, blur: 2 },
        View { size: 380.0, angle: 45.0, lean: -0.2, grain: 30.0, wall: 120.0, blur: 2 },
        View { size: 260.0, angle: 93.0, lean: 0.1, grain: 30.0, wall: 180.0, blur: 2 },
        View { size: 200.0, angle: 181.0, lean: 0.0, grain: 20.0, wall: 90.0, blur: 1 },
        View { size: 340.0, angle: -100.0, lean: 0.25, grain: 50.0, wall: 42.0, blur: 3 },
    ];
    for (place, view) in views.iter().enumerate() {
        let invite = invite(77 + place as u64);
        let parts: Vec<Part> = invite.tiles().iter().enumerate().map(|(index, tiles)| seen(tiles, view, 5 + index as u64).unwrap_or_else(|| panic!("view {place} frame {index}"))).collect();
        assert!(gather(&parts).invite == Some(invite), "view {place}");
    }
}

#[test]
fn parts_arrive_in_any_order_and_from_one_invite_only() {
    let (one, two) = (invite(1), invite(2));
    let view = View { size: 400.0, angle: 3.0, lean: 0.0, grain: 10.0, wall: 30.0, blur: 1 };
    let read = |invite: &Invite| invite.tiles().iter().map(|tiles| seen(tiles, &view, 9).unwrap()).collect::<Vec<_>>();
    let (first, second) = (read(&one), read(&two));
    let total = first.len();
    let mut parts = vec![first[2], first[0], first[0]];
    assert_eq!((gather(&parts).count, gather(&parts).total), (2, total));
    parts.push(second[1]);
    assert_eq!(gather(&parts).count, 1);
    parts.extend(second.iter().rev());
    assert!(gather(&parts).invite == Some(two));
    assert!(gather(&[]).invite.is_none());
}

#[test]
fn codes_of_another_kind_are_kept_apart() {
    let view = View { size: 400.0, angle: 0.0, lean: 0.0, grain: 0.0, wall: 30.0, blur: 0 };
    let parts: Vec<Part> = (0..2).map(|index| Part { kind: 1, index, total: 2, tag: 7, content: [index + 1; code::CONTENT] }).collect();
    let read: Vec<Part> = parts.iter().map(|part| seen(&code::draw(part), &view, 1).unwrap()).collect();
    assert_eq!(read, parts);
    let found = collect(&read).unwrap();
    assert_eq!((found.kind, found.count, found.total), (1, 2, 2));
    assert_eq!(found.bytes.unwrap(), [[1; code::CONTENT], [2; code::CONTENT]].concat());
    assert_eq!(gather(&read).total, 0);
    let mixed = [read[0], seen(&invite(8).tiles()[0], &view, 1).unwrap()];
    assert_eq!(gather(&mixed).count, 1);
}

#[test]
fn a_damaged_frame_is_repaired_or_ignored() {
    let invite = invite(4);
    let view = View { size: 400.0, angle: 0.0, lean: 0.0, grain: 0.0, wall: 30.0, blur: 0 };
    let clean = seen(&invite.tiles()[0], &view, 1).unwrap();
    let mut tiles = invite.tiles()[0];
    for tile in tiles[6][4..18].iter_mut() {
        *tile = false;
    }
    assert_eq!(seen(&tiles, &view, 1), Some(clean));
    for row in tiles[3..14].iter_mut() {
        row[3..19].fill(true);
    }
    assert_eq!(seen(&tiles, &view, 1), None);
}

#[test]
fn ordinary_pictures_hold_no_code() {
    let mut seed = 3;
    let picture: Vec<u8> = (0..1280 * 720).map(|at| ((at % 1280) / 6) as u8 / 2 + (noise(&mut seed) * 90.0) as u8).collect();
    assert_eq!(reader::read(&picture, 1280, 720, 1280), None);
    assert_eq!(reader::read(&picture, 1280, 720, 640), None);
    assert_eq!(reader::read(&[], 0, 0, 0), None);
}
