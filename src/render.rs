//! Renderer — CPU-Framebuffer (RGB f32) -> Truecolor-Halbblöcke (▀).
//! Spiegelt die WebGL/Python-Optik: animierter Regenbogen-Hintergrund, additive
//! Glow-Halos, bevelte Neon-Blöcke, Geister-Stück, Flash, pulsierender Rahmen,
//! HUD-Panel als Zeichen-Overlay. Ausgabe mit Zeilen-Diff + Run-Length.

use crate::audio::Synth;
use crate::game::{Game, COLORS, H, W};
use std::f32::consts::PI;
use std::fmt::Write as _;

// Hintergrund-Paletten: 4 farbige Blobs je (Farbe, Basis-x, Basis-y)
type Pal = [([f32; 3], f32, f32); 4];
const PALETTES: [Pal; 4] = [
    // rainbow
    [([1.00, 0.00, 0.67], 0.20, 0.30), ([0.00, 0.90, 1.00], 0.80, 0.20),
     ([0.67, 0.00, 1.00], 0.70, 0.80), ([0.00, 1.00, 0.58], 0.30, 0.75)],
    // ice
    [([0.00, 0.90, 1.00], 0.25, 0.30), ([0.30, 0.45, 1.00], 0.75, 0.25),
     ([0.67, 0.20, 1.00], 0.65, 0.80), ([0.10, 0.95, 0.95], 0.30, 0.75)],
    // sunset
    [([1.00, 0.20, 0.45], 0.22, 0.30), ([1.00, 0.55, 0.10], 0.78, 0.25),
     ([1.00, 0.85, 0.20], 0.70, 0.78), ([0.85, 0.10, 0.55], 0.30, 0.72)],
    // matrix
    [([0.10, 1.00, 0.35], 0.25, 0.30), ([0.00, 0.80, 0.40], 0.75, 0.25),
     ([0.40, 1.00, 0.20], 0.65, 0.80), ([0.05, 0.90, 0.60], 0.30, 0.75)],
];
pub const PAL_NAMES: [&str; 4] = ["rainbow", "ice", "sunset", "matrix"];
pub const BG_NAMES: [&str; 3] = ["bg:anim", "bg:fix", "bg:off"];

const DARK: [f32; 3] = [0.020, 0.024, 0.047];

#[derive(Clone, Copy, PartialEq)]
struct Cell {
    top: [u8; 3],
    bot: [u8; 3],
    ch: char,
}

fn quant(c: [f32; 3]) -> [u8; 3] {
    let f = |v: f32| (((v.clamp(0.0, 1.0)) * 255.0) as u8) & 0xF8;
    [f(c[0]), f(c[1]), f(c[2])]
}

fn hsv2rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let i = (h6.floor() as i32).rem_euclid(6);
    let f = h6 - h6.floor();
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn grad_color(i: usize, n: usize) -> [f32; 3] {
    let stops = [[0.10, 0.90, 1.0], [1.0, 0.0, 0.67], [0.0, 1.0, 0.58]];
    let f = i as f32 / (n.max(2) - 1) as f32 * (stops.len() - 1) as f32;
    let a = f.floor() as usize;
    let b = (a + 1).min(stops.len() - 1);
    let t = f - a as f32;
    [
        stops[a][0] * (1.0 - t) + stops[b][0] * t,
        stops[a][1] * (1.0 - t) + stops[b][1] * t,
        stops[a][2] * (1.0 - t) + stops[b][2] * t,
    ]
}

struct Metrics {
    t0: usize,
    sz: usize,
    field_px: usize,
    next_label: usize,
    next_row: usize,
    keys_row: usize,
}

pub struct Renderer {
    pub cols: usize,
    pub rows: usize,
    wpx: usize,
    hpx: usize,
    hud_w: usize,
    cell: usize,
    board_w: usize,
    board_h: usize,
    bx: i32,
    by: i32,
    hud_x: usize,
    aspect: f32,
    pub palette: usize,
    pub bg_mode: u8, // 0 animiert, 1 eingefroren, 2 aus
    pub glow: bool,
    frozen_t: f32,
    fb: Vec<f32>,
    cells: Vec<Cell>,
    prev: Vec<Cell>,
    force: bool,
}

const KEYS: [(&str, &str); 10] = [
    ("bewegen", "< >"), ("drehen", "^"), ("soft/hard", "v Spc"), ("pause", "P"),
    ("sound", "M"), ("vol", "+ -"), ("hintergrund", "B"), ("palette", "C"),
    ("glow", "G"), ("quit", "Q"),
];

impl Renderer {
    pub fn new(cols: usize, rows: usize) -> Renderer {
        let mut r = Renderer {
            cols: 0, rows: 0, wpx: 0, hpx: 0, hud_w: 22, cell: 2,
            board_w: 0, board_h: 0, bx: 1, by: 1, hud_x: 0, aspect: 1.0,
            palette: 0, bg_mode: 0, glow: true, frozen_t: 0.0,
            fb: Vec::new(), cells: Vec::new(), prev: Vec::new(), force: true,
        };
        r.layout(cols, rows);
        r
    }

    pub fn layout(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(40, 220);
        let rows = rows.clamp(20, 80);
        self.cols = cols;
        self.rows = rows;
        self.wpx = cols;
        self.hpx = rows * 2;
        let gap = 2usize;
        let avail_w = self.wpx.saturating_sub(self.hud_w + gap + 4);
        let cell_w = avail_w / W;
        let cell_h = (self.hpx.saturating_sub(4)) / H;
        self.cell = cell_w.min(cell_h).clamp(2, 6);
        self.board_w = self.cell * W;
        self.board_h = self.cell * H;
        let content_w = self.board_w + gap + self.hud_w;
        self.bx = (((self.wpx as i32) - content_w as i32) / 2).max(1);
        self.by = (((self.hpx as i32) - self.board_h as i32) / 2).max(1);
        self.hud_x = self.bx as usize + self.board_w + gap;
        self.aspect = self.wpx as f32 / self.hpx as f32;
        self.fb = vec![0.0; self.wpx * self.hpx * 3];
        self.cells = vec![Cell { top: [0; 3], bot: [0; 3], ch: '▀' }; rows * cols];
        self.prev = vec![Cell { top: [1; 3], bot: [2; 3], ch: '\0' }; rows * cols];
        self.force = true;
    }

    fn metrics(&self) -> Metrics {
        let t0 = (self.by as usize) / 2;
        let sz = (self.cell.saturating_sub(1)).clamp(2, 3);
        let field_px = 5 * sz + 2;
        let next_row = t0 + 6;
        let field_rows = (field_px + 1) / 2;
        Metrics {
            t0,
            sz,
            field_px,
            next_label: t0 + 5,
            next_row,
            keys_row: next_row + field_rows + 1,
        }
    }

    // ---------------- Framebuffer-Primitive ----------------
    fn fb_add(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 3]) {
        let xi0 = (x0.round() as i32).max(0);
        let yi0 = (y0.round() as i32).max(0);
        let xi1 = (x1.round() as i32).min(self.wpx as i32);
        let yi1 = (y1.round() as i32).min(self.hpx as i32);
        for y in yi0..yi1 {
            let row = (y as usize) * self.wpx * 3;
            for x in xi0..xi1 {
                let i = row + (x as usize) * 3;
                self.fb[i] += c[0];
                self.fb[i + 1] += c[1];
                self.fb[i + 2] += c[2];
            }
        }
    }

    fn fb_over(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 3], a: f32) {
        let xi0 = (x0.round() as i32).max(0);
        let yi0 = (y0.round() as i32).max(0);
        let xi1 = (x1.round() as i32).min(self.wpx as i32);
        let yi1 = (y1.round() as i32).min(self.hpx as i32);
        for y in yi0..yi1 {
            let row = (y as usize) * self.wpx * 3;
            for x in xi0..xi1 {
                let i = row + (x as usize) * 3;
                if a >= 1.0 {
                    self.fb[i] = c[0];
                    self.fb[i + 1] = c[1];
                    self.fb[i + 2] = c[2];
                } else {
                    self.fb[i] = self.fb[i] * (1.0 - a) + c[0] * a;
                    self.fb[i + 1] = self.fb[i + 1] * (1.0 - a) + c[1] * a;
                    self.fb[i + 2] = self.fb[i + 2] * (1.0 - a) + c[2] * a;
                }
            }
        }
    }

    fn halo(&mut self, px: f32, py: f32, size: f32, color: [f32; 3], glow: f32) {
        if !self.glow || glow <= 0.0 {
            return;
        }
        let pad = (size * 0.45).round().max(1.0);
        let g = glow * 0.6;
        self.fb_add(px - pad, py - pad, px + size + pad, py + size + pad,
                    [color[0] * g, color[1] * g, color[2] * g]);
    }

    fn solid(&mut self, px: f32, py: f32, size: f32, color: [f32; 3], fade: f32, inset: Option<f32>) {
        let [r, g, b] = color;
        if size <= 2.0 {
            self.fb_over(px, py, px + size, py + size, color, fade);
            return;
        }
        let ins = inset.unwrap_or((size * 0.14).round().max(1.0));
        self.fb_over(px, py, px + size, py + size, [r * 0.30, g * 0.30, b * 0.30], fade);
        self.fb_over(px + ins, py + ins, px + size - ins, py + size - ins, color, fade);
        let hw = (size - 2.0 * ins) * 0.5;
        let hh = ((size - 2.0 * ins) * 0.32).max(1.0);
        self.fb_over(px + ins, py + ins, px + ins + hw, py + ins + hh,
                     [(r + 0.4).min(1.0), (g + 0.4).min(1.0), (b + 0.4).min(1.0)], 0.6 * fade);
    }

    fn block(&mut self, ox: f32, oy: f32, gx: i32, gy: i32, color: [f32; 3], glow: f32, fade: f32, inset: Option<f32>) {
        let c = self.cell as f32;
        let px = ox + gx as f32 * c;
        let py = oy + gy as f32 * c;
        self.halo(px, py, c, color, glow * fade);
        self.solid(px, py, c, color, fade, inset);
    }

    // ---------------- Hintergrund ----------------
    fn background(&mut self, t: f32) {
        if self.bg_mode == 2 {
            let mut i = 0;
            while i < self.fb.len() {
                self.fb[i] = DARK[0];
                self.fb[i + 1] = DARK[1];
                self.fb[i + 2] = DARK[2];
                i += 3;
            }
            return;
        }
        let t = if self.bg_mode == 1 {
            self.frozen_t
        } else {
            self.frozen_t = t;
            t
        };
        let pal = PALETTES[self.palette];
        let mut bx = [0f32; 4];
        let mut by = [0f32; 4];
        let mut pulse = [0f32; 4];
        for idx in 0..4 {
            let ph = idx as f32 * 1.7;
            bx[idx] = pal[idx].1 + 0.10 * (t * 0.23 + ph).sin();
            by[idx] = pal[idx].2 + 0.10 * (t * 0.19 + ph * 1.3).cos();
            pulse[idx] = 0.55 + 0.45 * (t * 0.5 + ph).sin();
        }
        let aspect = self.aspect;
        let wpx = self.wpx;
        for y in 0..self.hpx {
            let yy = (y as f32 + 0.5) / self.hpx as f32;
            let rowbase = y * wpx * 3;
            for x in 0..wpx {
                let xx = (x as f32 + 0.5) / wpx as f32;
                let mut r = DARK[0];
                let mut g = DARK[1];
                let mut b = DARK[2];
                for idx in 0..4 {
                    let dx = (xx - bx[idx]) * aspect;
                    let dy = yy - by[idx];
                    let fall = (-(dx * dx + dy * dy) / 0.10).exp();
                    let f = fall * pulse[idx] * 0.9;
                    let col = pal[idx].0;
                    r += col[0] * f;
                    g += col[1] * f;
                    b += col[2] * f;
                }
                let ang = (yy - 0.5).atan2((xx - 0.5) * aspect);
                let hue = (ang / (2.0 * PI) + t * 0.04).rem_euclid(1.0);
                let rgb = hsv2rgb(hue, 0.8, 0.10);
                let i = rowbase + x * 3;
                self.fb[i] = (r + rgb[0]) * 0.62;
                self.fb[i + 1] = (g + rgb[1]) * 0.62;
                self.fb[i + 2] = (b + rgb[2]) * 0.62;
            }
        }
    }

    fn darken_panel(&mut self) {
        let x0 = self.hud_x;
        let x1 = (self.hud_x + self.hud_w).min(self.wpx);
        let pb = [0.04, 0.045, 0.086];
        for y in 0..self.hpx {
            let row = y * self.wpx * 3;
            for x in x0..x1 {
                let i = row + x * 3;
                self.fb[i] = pb[0] * 0.8 + self.fb[i] * 0.2;
                self.fb[i + 1] = pb[1] * 0.8 + self.fb[i + 1] * 0.2;
                self.fb[i + 2] = pb[2] * 0.8 + self.fb[i + 2] * 0.2;
            }
        }
    }

    fn draw_game(&mut self, game: &Game, t: f32) {
        let cell = self.cell as f32;
        let mut ox = self.bx as f32;
        let mut oy = self.by as f32;
        if game.shake > 0.0 {
            ox += (game.shake * 22.0).sin() * 2.0 * game.shake;
            oy += (game.shake * 18.0).cos() * 2.0 * game.shake;
        }
        for y in 0..H {
            for x in 0..W {
                if let Some(k) = game.board[y * W + x] {
                    self.block(ox, oy, x as i32, y as i32, COLORS[k], 0.22, 1.0, None);
                }
            }
        }
        if !game.over {
            let col = COLORS[game.piece.kind];
            let gy = game.ghost_y();
            for (x, y) in game.piece.coords(None, 0, gy - game.piece.y) {
                if y >= 0 && game.at(x, y).is_none() {
                    self.block(ox, oy, x, y, col, 0.08, 0.30, Some((cell / 3.0).max(1.0)));
                }
            }
            for (x, y) in game.piece.coords(None, 0, 0) {
                if y >= 0 {
                    self.block(ox, oy, x, y, col, 0.38, 1.0, None);
                }
            }
        }
        // pulsierender Rahmen-Glow (wie box-shadow der GL-Version)
        let pulse = 0.5 + 0.5 * (t * 1.5).sin();
        let a = 0.12 + 0.10 * pulse;
        let b2 = 0.10 * (1.0 - pulse);
        let fc = [1.0 * b2, 0.90 * a, 1.0 * a + 0.67 * b2];
        let bw = self.board_w as f32;
        let bh = self.board_h as f32;
        self.fb_add(ox - 1.0, oy - 1.0, ox + bw + 1.0, oy, fc);
        self.fb_add(ox - 1.0, oy + bh, ox + bw + 1.0, oy + bh + 1.0, fc);
        self.fb_add(ox - 1.0, oy, ox, oy + bh, fc);
        self.fb_add(ox + bw, oy, ox + bw + 1.0, oy + bh, fc);
        if game.flash > 0.0 {
            self.fb_over(ox, oy, ox + bw, oy + bh, [1.0, 1.0, 1.0], game.flash * 0.55);
        }
    }

    fn draw_next(&mut self, game: &Game) {
        let m = self.metrics();
        let sz = m.sz as f32;
        let col = COLORS[game.upcoming.kind];
        let x0 = (self.hud_x + 2) as f32;
        let y0 = (m.next_row * 2) as f32;
        let fp = m.field_px as f32;
        self.fb_over(x0 - 1.0, y0 - 1.0, x0 + fp + 1.0, y0 + fp + 1.0, [0.02, 0.024, 0.05], 1.0);
        let cs = &game.upcoming.cells;
        let mnx = cs.iter().map(|c| c.0).min().unwrap() as f32;
        let mxx = cs.iter().map(|c| c.0).max().unwrap() as f32;
        let mny = cs.iter().map(|c| c.1).min().unwrap() as f32;
        let mxy = cs.iter().map(|c| c.1).max().unwrap() as f32;
        let offx = x0 + (fp - (mxx - mnx + 1.0) * sz) / 2.0 - mnx * sz;
        let offy = y0 + (fp - (mxy - mny + 1.0) * sz) / 2.0 - mny * sz;
        for &(gx, gy) in cs.iter() {
            let px = offx + gx as f32 * sz;
            let py = offy + gy as f32 * sz;
            self.halo(px, py, sz, col, 0.30);
            self.solid(px, py, sz, col, 1.0, Some((sz / 4.0).max(1.0)));
        }
    }

    // ---------------- Framebuffer -> Zellen ----------------
    fn compose(&mut self) {
        let cols = self.cols;
        let wpx = self.wpx;
        for cy in 0..self.rows {
            for cx in 0..cols {
                let ti = ((2 * cy) * wpx + cx) * 3;
                let bi = ((2 * cy + 1) * wpx + cx) * 3;
                let top = quant([self.fb[ti], self.fb[ti + 1], self.fb[ti + 2]]);
                let bot = quant([self.fb[bi], self.fb[bi + 1], self.fb[bi + 2]]);
                self.cells[cy * cols + cx] = Cell { top, bot, ch: '▀' };
            }
        }
    }

    fn put_at(&mut self, col: usize, row: usize, text: &str, color: [f32; 3], bg: Option<[f32; 3]>) {
        if row >= self.rows {
            return;
        }
        let top = quant(color);
        for (i, chr) in text.chars().enumerate() {
            let xx = col + i;
            if xx >= self.cols {
                break;
            }
            let idx = row * self.cols + xx;
            let bot = match bg {
                Some(b) => quant(b),
                None => self.cells[idx].bot,
            };
            self.cells[idx] = Cell { top, bot, ch: chr };
        }
    }

    fn put(&mut self, cx: usize, cy: usize, text: &str, color: [f32; 3]) {
        self.put_at(self.hud_x + cx, cy, text, color, None);
    }

    fn hud(&mut self, game: &Game, synth: Option<&Synth>) {
        let m = self.metrics();
        let dim = [0.55, 0.58, 0.72];
        let cyan = [0.0, 0.90, 1.0];
        let white = [0.9, 0.93, 1.0];
        let title = "CLAUTRIS";
        for (i, chr) in title.chars().enumerate() {
            let c = grad_color(i, title.len());
            self.put(2 + i, m.t0, &chr.to_string(), c);
        }
        let score = game.score.to_string();
        let lines = game.lines.to_string();
        let level = game.level.to_string();
        self.put(2, m.t0 + 2, "Score", dim);
        self.put(self.hud_w.saturating_sub(3 + score.len()), m.t0 + 2, &score, cyan);
        self.put(2, m.t0 + 3, "Lines", dim);
        self.put(self.hud_w.saturating_sub(3 + lines.len()), m.t0 + 3, &lines, cyan);
        self.put(2, m.t0 + 4, "Level", dim);
        self.put(self.hud_w.saturating_sub(3 + level.len()), m.t0 + 4, &level, cyan);
        self.put(2, m.next_label, "Next", dim);

        let status_row = self.rows.saturating_sub(2);
        for (i, (label, key)) in KEYS.iter().enumerate() {
            let ry = m.keys_row + i;
            if ry >= status_row {
                break;
            }
            self.put(2, ry, label, dim);
            self.put(self.hud_w.saturating_sub(2 + key.len()), ry, key, white);
        }

        // Statuszeile
        let mut st = String::new();
        match synth {
            None => st.push_str("\u{266a} aus"),
            Some(s) if !s.enabled() => st.push_str("\u{266a} aus"),
            Some(s) if s.muted() => st.push_str("\u{266a} stumm"),
            Some(s) => {
                let _ = write!(st, "\u{266a} {}%", (s.volume() * 100.0).round() as i32);
            }
        }
        let _ = write!(st, " {} {}", BG_NAMES[self.bg_mode as usize], PAL_NAMES[self.palette]);
        if game.paused {
            st.push_str(" PAUSE");
        }
        let st: String = st.chars().take(self.hud_w.saturating_sub(3)).collect();
        self.put(2, status_row, &st, [1.0, 0.90, 0.0]);

        // Game-Over-Overlay mittig über dem Brett
        if game.over {
            let bg = Some([0.02, 0.024, 0.05]);
            let cy = ((self.by + self.board_h as i32 / 2) / 2) as usize;
            let bx = self.bx as usize;
            let bw = self.board_w;
            let center = |s: &str| bx + bw.saturating_sub(s.len()) / 2;
            let msg = "GAME OVER";
            let sx = center(msg);
            for (i, chr) in msg.chars().enumerate() {
                self.put_at(sx + i, cy, &chr.to_string(), grad_color(i, msg.len()), bg);
            }
            let sub = format!("Score {}", game.score);
            self.put_at(center(&sub), cy + 1, &sub, dim, bg);
            let sub2 = "Taste = neu";
            self.put_at(center(sub2), cy + 2, sub2, dim, bg);
        }
    }

    fn serialize(&mut self, out: &mut String) {
        out.clear();
        let cols = self.cols;
        for y in 0..self.rows {
            let cur = &self.cells[y * cols..(y + 1) * cols];
            let prev = &self.prev[y * cols..(y + 1) * cols];
            if !self.force && cur == prev {
                continue;
            }
            let _ = write!(out, "\x1b[{};1H", y + 1);
            let mut last: Option<([u8; 3], [u8; 3])> = None;
            for c in cur {
                let key = (c.top, c.bot);
                if last != Some(key) {
                    let _ = write!(
                        out,
                        "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                        c.top[0], c.top[1], c.top[2], c.bot[0], c.bot[1], c.bot[2]
                    );
                    last = Some(key);
                }
                out.push(c.ch);
            }
        }
        self.prev.copy_from_slice(&self.cells);
        self.force = false;
    }

    /// Kompletter Frame -> ANSI in `out`.
    pub fn frame(&mut self, game: &Game, synth: Option<&Synth>, t: f32, out: &mut String) {
        self.background(t);
        self.darken_panel();
        self.draw_game(game, t);
        self.draw_next(game);
        self.compose();
        self.hud(game, synth);
        self.serialize(out);
    }
}
