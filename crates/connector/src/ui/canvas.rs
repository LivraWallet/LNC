use crossterm::style::{Attribute, Color, Print, SetAttribute, SetBackgroundColor, SetForegroundColor};
use crossterm::{cursor, queue, terminal};
use std::io::{self, Write};

pub type Ink = (u8, u8, u8);

pub const GROUND: Ink = (13, 31, 25);
pub const SURFACE: Ink = (23, 57, 46);
pub const FOREST: Ink = (16, 50, 40);
pub const EDGE: Ink = (43, 84, 69);
pub const FAINT: Ink = (110, 140, 126);
pub const TEXT: Ink = (242, 248, 244);
pub const SOFT: Ink = (162, 184, 172);
pub const LIME: Ink = (185, 244, 108);
pub const MINT: Ink = (111, 217, 172);
pub const AMBER: Ink = (255, 200, 61);
pub const RED: Ink = (255, 122, 133);

pub fn blend(from: Ink, to: Ink, share: f32) -> Ink {
    let share = share.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * share).round() as u8;
    (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

pub fn grain(x: i32, y: i32, salt: i32) -> f32 {
    let mut value = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ salt.wrapping_mul(982_451_653)) as u32;
    value = (value ^ (value >> 13)).wrapping_mul(1_274_126_177);
    ((value ^ (value >> 16)) & 0xffff) as f32 / 65_535.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    letter: char,
    ink: Ink,
    ground: Ink,
    bold: bool,
}

const EMPTY: Cell = Cell { letter: ' ', ink: TEXT, ground: GROUND, bold: false };

#[derive(Clone)]
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    cells: Vec<Cell>,
}

impl Canvas {
    pub fn new(width: u16, height: u16) -> Self {
        Self { width: i32::from(width), height: i32::from(height), cells: vec![EMPTY; usize::from(width) * usize::from(height)] }
    }

    fn cell(&mut self, x: i32, y: i32) -> Option<&mut Cell> {
        let inside = x >= 0 && y >= 0 && x < self.width && y < self.height;
        if inside { self.cells.get_mut((y * self.width + x) as usize) } else { None }
    }

    pub fn write(&mut self, x: i32, y: i32, text: &str, ink: Ink) {
        self.letters(x, y, text, ink, false);
    }

    pub fn title(&mut self, x: i32, y: i32, text: &str, ink: Ink) {
        self.letters(x, y, text, ink, true);
    }

    fn letters(&mut self, x: i32, y: i32, text: &str, ink: Ink, bold: bool) {
        for (place, letter) in text.chars().enumerate() {
            if let Some(cell) = self.cell(x + place as i32, y) {
                *cell = Cell { letter, ink, ground: cell.ground, bold };
            }
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, ground: Ink) {
        for row in y..y + height {
            for column in x..x + width {
                if let Some(cell) = self.cell(column, row) {
                    *cell = Cell { ground, ..EMPTY };
                }
            }
        }
    }

    pub fn tile(&mut self, x: i32, y: i32, ink: Ink) {
        self.fill(x, y, 2, 1, ink);
    }

    pub fn half(&mut self, x: i32, y: i32, ink: Ink) {
        if let Some(cell) = self.cell(x, y.div_euclid(2)) {
            let (upper, lower) = match cell.letter {
                '\u{2580}' => (cell.ink, cell.ground),
                _ => (cell.ground, cell.ground),
            };
            let (upper, lower) = if y.rem_euclid(2) == 0 { (ink, lower) } else { (upper, ink) };
            *cell = if upper == lower { Cell { ground: upper, ..EMPTY } } else { Cell { letter: '\u{2580}', ink: upper, ground: lower, bold: false } };
        }
    }

    pub fn dissolve(&mut self, before: &Canvas, share: f32) {
        if before.width != self.width || before.height != self.height {
            return;
        }
        for y in 0..self.height {
            for x in 0..self.width {
                let moment = grain(x / 2, y, 71) * 0.7 + x as f32 / self.width.max(1) as f32 * 0.3;
                let place = (y * self.width + x) as usize;
                if share < moment {
                    self.cells[place] = before.cells[place];
                } else if share < moment + 0.07 && self.cells[place] != before.cells[place] {
                    self.cells[place] = Cell { ground: blend(GROUND, MINT, 0.45), ..EMPTY };
                }
            }
        }
    }
}

pub fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().map_or(0, |line| line.chars().count());
        if line > 0 && line + 1 + word.chars().count() > width {
            lines.push(word.to_string());
        } else if let Some(last) = lines.last_mut() {
            if line > 0 {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    lines
}

pub struct Screen {
    shown: Option<Canvas>,
    rich: bool,
}

impl Screen {
    pub fn open() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        queue!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide, terminal::SetTitle("Livra Node Connector"))?;
        io::stdout().flush()?;
        let told = |name: &str| std::env::var(name).unwrap_or_default();
        let rich = cfg!(windows) || ["truecolor", "24bit"].contains(&told("COLORTERM").as_str()) || told("TERM").contains("direct") || !told("WT_SESSION").is_empty();
        Ok(Self { shown: None, rich })
    }

    fn color(&self, (r, g, b): Ink) -> Color {
        if self.rich {
            return Color::Rgb { r, g, b };
        }
        let level = |value: u8| if value < 48 { 0 } else if value < 115 { 1 } else { (value - 35) / 40 };
        Color::AnsiValue(16 + 36 * level(r) + 6 * level(g) + level(b))
    }

    pub fn show(&mut self, canvas: &Canvas) -> io::Result<()> {
        let same = self.shown.as_ref().filter(|shown| shown.width == canvas.width && shown.height == canvas.height);
        let mut out = io::BufWriter::with_capacity(1 << 16, io::stdout().lock());
        queue!(out, terminal::BeginSynchronizedUpdate)?;
        let mut pen: Option<Cell> = None;
        for y in 0..canvas.height {
            let mut following = false;
            for x in 0..canvas.width {
                let place = (y * canvas.width + x) as usize;
                let cell = canvas.cells[place];
                if same.is_some_and(|shown| shown.cells[place] == cell) {
                    following = false;
                    continue;
                }
                if !following {
                    queue!(out, cursor::MoveTo(x as u16, y as u16))?;
                }
                following = true;
                if pen.is_none_or(|pen| pen.bold != cell.bold) {
                    queue!(out, SetAttribute(if cell.bold { Attribute::Bold } else { Attribute::NormalIntensity }))?;
                }
                if pen.is_none_or(|pen| pen.ink != cell.ink) {
                    queue!(out, SetForegroundColor(self.color(cell.ink)))?;
                }
                if pen.is_none_or(|pen| pen.ground != cell.ground) {
                    queue!(out, SetBackgroundColor(self.color(cell.ground)))?;
                }
                queue!(out, Print(cell.letter))?;
                pen = Some(cell);
            }
        }
        queue!(out, terminal::EndSynchronizedUpdate)?;
        out.flush()?;
        self.shown = Some(canvas.clone());
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = queue!(io::stdout(), SetAttribute(Attribute::Reset), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = io::stdout().flush();
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_broken_between_words() {
        assert_eq!(wrapped("um dois tres", 7), ["um dois", "tres"]);
        assert_eq!(wrapped("", 7), [""]);
        assert_eq!(wrapped("palavralonga x", 4), ["palavralonga", "x"]);
    }

    #[test]
    fn halves_share_a_cell_and_nothing_leaves_the_screen() {
        let mut canvas = Canvas::new(4, 2);
        canvas.half(1, 2, LIME);
        canvas.half(1, 3, MINT);
        let cell = canvas.cells[5];
        assert!(cell.letter == '\u{2580}' && cell.ink == LIME && cell.ground == MINT);
        canvas.half(1, 3, LIME);
        assert!(canvas.cells[5].letter == ' ' && canvas.cells[5].ground == LIME);
        canvas.write(-3, 9, "fora", TEXT);
        canvas.fill(3, 1, 20, 20, LIME);
    }
}
