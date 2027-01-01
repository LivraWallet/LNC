use crate::code::{understand, Inner, Part, EDGE, INNER, SIDE};

const SMALLEST: usize = 40;
const LEAST_CONTRAST: f32 = 24.0;
const LIFT: u32 = 6;
const SPOTS: [f32; 5] = [0.26, 0.38, 0.5, 0.62, 0.74];

type Point = (f32, f32);

struct Picture {
    light: Vec<u8>,
    width: usize,
    height: usize,
}

struct Run {
    row: usize,
    start: usize,
    end: usize,
    label: usize,
}

#[derive(Clone)]
struct Blob {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    area: usize,
}

impl Picture {
    fn reduced(luma: &[u8], width: usize, height: usize, stride: usize, by: usize) -> Option<Self> {
        if width == 0 || height == 0 || by == 0 || stride < width || luma.len() < stride * (height - 1) + width {
            return None;
        }
        let (across, down) = (width / by, height / by);
        let mut light = Vec::with_capacity(across * down);
        for row in 0..down {
            for column in 0..across {
                let sum: usize = (0..by).map(|y| luma[(row * by + y) * stride + column * by..][..by].iter().map(|value| usize::from(*value)).sum::<usize>()).sum();
                light.push((sum / (by * by)) as u8);
            }
        }
        Some(Self { light, width: across, height: down })
    }

    fn bright(&self) -> Vec<bool> {
        let (width, height) = (self.width, self.height);
        let across = width + 1;
        let mut sums = vec![0u32; across * (height + 1)];
        for row in 0..height {
            let mut line = 0;
            for column in 0..width {
                line += u32::from(self.light[row * width + column]);
                sums[(row + 1) * across + column + 1] = sums[row * across + column + 1] + line;
            }
        }
        let reach = (width.min(height) / 10).max(8);
        let mut bright = Vec::with_capacity(width * height);
        for row in 0..height {
            let (top, bottom) = (row.saturating_sub(reach), (row + reach + 1).min(height));
            for column in 0..width {
                let (left, right) = (column.saturating_sub(reach), (column + reach + 1).min(width));
                let sum = sums[bottom * across + right] + sums[top * across + left] - sums[top * across + right] - sums[bottom * across + left];
                let count = ((bottom - top) * (right - left)) as u32;
                bright.push(u32::from(self.light[row * width + column]) * count > sum + LIFT * count);
            }
        }
        bright
    }

    fn at(&self, (x, y): Point) -> Option<f32> {
        let inside = x >= 0.0 && y >= 0.0 && x < self.width as f32 && y < self.height as f32;
        inside.then(|| f32::from(self.light[y as usize * self.width + x as usize]))
    }
}

fn root(parents: &mut [usize], mut label: usize) -> usize {
    while parents[label] != label {
        parents[label] = parents[parents[label]];
        label = parents[label];
    }
    label
}

fn runs(bright: &[bool], width: usize) -> (Vec<Run>, Vec<usize>) {
    let mut list: Vec<Run> = Vec::new();
    let mut parents: Vec<usize> = Vec::new();
    let mut above = 0..0;
    for (row, line) in bright.chunks(width).enumerate() {
        let first = list.len();
        let mut column = 0;
        let mut look = above.start;
        while column < width {
            if !line[column] {
                column += 1;
                continue;
            }
            let start = column;
            while column < width && line[column] {
                column += 1;
            }
            let label = parents.len();
            parents.push(label);
            while look < above.end && list[look].end < start {
                look += 1;
            }
            let mut other = look;
            while other < above.end && list[other].start <= column {
                let (one, two) = (root(&mut parents, label), root(&mut parents, list[other].label));
                parents[one.max(two)] = one.min(two);
                other += 1;
            }
            list.push(Run { row, start, end: column, label });
        }
        above = first..list.len();
    }
    (list, parents)
}

fn distance((ax, ay): Point, (bx, by): Point) -> f32 {
    (ax - bx).powi(2) + (ay - by).powi(2)
}

fn furthest(points: &[Point], score: impl Fn(Point) -> f32) -> Point {
    points.iter().copied().max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or_default()
}

fn corners(points: &[Point], middle: Point) -> Option<[Point; 4]> {
    let first = furthest(points, |point| distance(point, middle));
    let third = furthest(points, |point| distance(point, first));
    let side = |point: Point| (third.0 - first.0) * (point.1 - first.1) - (third.1 - first.1) * (point.0 - first.0);
    let second = furthest(points, |point| -side(point));
    let fourth = furthest(points, side);
    let length = distance(first, third);
    let balanced = |point: Point| side(point).abs() > length * 0.2;
    (balanced(second) && balanced(fourth)).then_some([first, second, third, fourth])
}

struct Plane([f32; 8]);

impl Plane {
    fn through([a, b, c, d]: [Point; 4]) -> Option<Self> {
        let (dx1, dx2, dx3) = (b.0 - c.0, d.0 - c.0, a.0 - b.0 + c.0 - d.0);
        let (dy1, dy2, dy3) = (b.1 - c.1, d.1 - c.1, a.1 - b.1 + c.1 - d.1);
        let base = dx1 * dy2 - dx2 * dy1;
        if base.abs() < f32::EPSILON {
            return None;
        }
        let g = (dx3 * dy2 - dx2 * dy3) / base;
        let h = (dx1 * dy3 - dx3 * dy1) / base;
        Some(Self([b.0 - a.0 + g * b.0, d.0 - a.0 + h * d.0, a.0, b.1 - a.1 + g * b.1, d.1 - a.1 + h * d.1, a.1, g, h]))
    }

    fn place(&self, column: f32, row: f32) -> Point {
        let (u, v) = (column / SIDE as f32, row / SIDE as f32);
        let [a, b, c, d, e, f, g, h] = self.0;
        let depth = g * u + h * v + 1.0;
        ((a * u + b * v + c) / depth, (d * u + e * v + f) / depth)
    }
}

fn tile(picture: &Picture, plane: &Plane, row: usize, column: usize) -> Option<f32> {
    let mut sum = 0.0;
    for y in SPOTS {
        for x in SPOTS {
            sum += picture.at(plane.place(column as f32 + x, row as f32 + y))?;
        }
    }
    Some(sum / (SPOTS.len() * SPOTS.len()) as f32)
}

fn examine(picture: &Picture, plane: &Plane) -> Option<Part> {
    let far = SIDE - 1;
    let line = |from: usize, to: usize, place: &dyn Fn(usize) -> (usize, usize)| -> Option<Vec<f32>> { (from..=to).map(place).map(|(row, column)| tile(picture, plane, row, column)).collect() };
    let mut levels = [0.0; 4];
    let sides: [(usize, bool); 4] = [(0, true), (far, true), (0, false), (far, false)];
    for (level, (edge, flat)) in levels.iter_mut().zip(sides) {
        let inner = if edge == 0 { 1 } else { far - 1 };
        let at = |fixed: usize| move |moving: usize| if flat { (fixed, moving) } else { (moving, fixed) };
        let ring = line(0, far, &at(edge))?;
        let gap = line(1, far - 1, &at(inner))?;
        let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
        let (light, dark) = (mean(&ring), mean(&gap));
        let middle = (light + dark) / 2.0;
        let strays = ring.iter().filter(|value| **value < middle).count() + gap.iter().filter(|value| **value > middle).count();
        if light - dark < LEAST_CONTRAST || strays > 6 {
            return None;
        }
        *level = middle;
    }
    let [top, bottom, left, right] = levels;
    let mut inner: Inner = [[false; INNER]; INNER];
    for (row, tiles) in inner.iter_mut().enumerate() {
        for (column, lit) in tiles.iter_mut().enumerate() {
            let (x, y) = ((column as f32 + 0.5) / INNER as f32, (row as f32 + 0.5) / INNER as f32);
            let level = (top * (1.0 - y) + bottom * y + left * (1.0 - x) + right * x) / 2.0;
            *lit = tile(picture, plane, row + EDGE, column + EDGE)? > level;
        }
    }
    understand(inner)
}

fn search(picture: &Picture) -> Option<Part> {
    let (runs, mut parents) = runs(&picture.bright(), picture.width);
    let empty = Blob { left: usize::MAX, right: 0, top: usize::MAX, bottom: 0, area: 0 };
    let mut blobs = vec![empty; parents.len()];
    for run in &runs {
        let blob = &mut blobs[root(&mut parents, run.label)];
        blob.left = blob.left.min(run.start);
        blob.right = blob.right.max(run.end);
        blob.top = blob.top.min(run.row);
        blob.bottom = blob.bottom.max(run.row + 1);
        blob.area += run.end - run.start;
    }
    let mut likely: Vec<(usize, Blob)> = blobs
        .into_iter()
        .enumerate()
        .filter(|(_, blob)| {
            if blob.area == 0 {
                return false;
            }
            let (width, height) = (blob.right - blob.left, blob.bottom - blob.top);
            let filled = blob.area as f32 / (width * height) as f32;
            width.min(height) >= SMALLEST && width.max(height) < width.min(height) * 3 && (0.05..0.4).contains(&filled)
        })
        .collect();
    likely.sort_by_key(|(_, blob)| std::cmp::Reverse(blob.area));
    likely.into_iter().take(8).find_map(|(label, blob)| {
        let points: Vec<Point> = runs
            .iter()
            .filter(|run| root(&mut parents, run.label) == label)
            .flat_map(|run| [(run.start, run.row), (run.end, run.row), (run.start, run.row + 1), (run.end, run.row + 1)])
            .map(|(x, y)| (x as f32, y as f32))
            .collect();
        let middle = ((blob.left + blob.right) as f32 / 2.0, (blob.top + blob.bottom) as f32 / 2.0);
        examine(picture, &Plane::through(corners(&points, middle)?)?)
    })
}

pub fn read(luma: &[u8], width: usize, height: usize, stride: usize) -> Option<Part> {
    [2, 1, 3].into_iter().find_map(|by| search(&Picture::reduced(luma, width, height, stride, by)?))
}
