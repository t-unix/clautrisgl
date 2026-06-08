//! Spiel-Logik — direkte Portierung aus clautris.py / index.html.

use crate::audio::Synth;
use crate::util::Rng;
use std::time::Instant;

pub const W: usize = 10;
pub const H: usize = 20;

// Reihenfolge: I, O, T, S, Z, J, L
pub const SHAPES: [[(i32, i32); 4]; 7] = [
    [(0, 1), (1, 1), (2, 1), (3, 1)], // I
    [(1, 0), (2, 0), (1, 1), (2, 1)], // O
    [(1, 0), (0, 1), (1, 1), (2, 1)], // T
    [(1, 0), (2, 0), (0, 1), (1, 1)], // S
    [(0, 0), (1, 0), (1, 1), (2, 1)], // Z
    [(0, 0), (0, 1), (1, 1), (2, 1)], // J
    [(2, 0), (0, 1), (1, 1), (2, 1)], // L
];

// Neon-Palette (RGB 0..1) — identisch zur GL-Version
pub const COLORS: [[f32; 3]; 7] = [
    [0.10, 0.95, 1.00], // I
    [1.00, 0.92, 0.15], // O
    [0.85, 0.25, 1.00], // T
    [0.25, 1.00, 0.55], // S
    [1.00, 0.20, 0.55], // Z
    [0.30, 0.55, 1.00], // J
    [1.00, 0.55, 0.10], // L
];

const SCORE_TABLE: [u64; 5] = [0, 100, 300, 500, 800];

#[derive(Clone)]
pub struct Piece {
    pub kind: usize,
    pub cells: [(i32, i32); 4],
    pub x: i32,
    pub y: i32,
}

impl Piece {
    fn new(kind: usize) -> Self {
        Piece {
            kind,
            cells: SHAPES[kind],
            x: (W as i32 >> 1) - 2,
            y: 0,
        }
    }

    /// Weltkoordinaten der vier Zellen, optional verschoben / mit anderen Zellen.
    pub fn coords(&self, cells: Option<&[(i32, i32); 4]>, dx: i32, dy: i32) -> [(i32, i32); 4] {
        let cs = cells.unwrap_or(&self.cells);
        let mut out = [(0, 0); 4];
        for i in 0..4 {
            out[i] = (self.x + cs[i].0 + dx, self.y + cs[i].1 + dy);
        }
        out
    }
}

fn rotate_cells(cells: &[(i32, i32); 4]) -> [(i32, i32); 4] {
    let mut r = [(0, 0); 4];
    for i in 0..4 {
        r[i] = (-cells[i].1, cells[i].0);
    }
    let mnx = r.iter().map(|c| c.0).min().unwrap();
    let mny = r.iter().map(|c| c.1).min().unwrap();
    for c in r.iter_mut() {
        c.0 -= mnx;
        c.1 -= mny;
    }
    r
}

pub struct Game {
    pub board: Vec<Option<usize>>, // W*H, Some(kind)
    pub piece: Piece,
    pub upcoming: Piece,
    pub score: u64,
    pub lines: u64,
    pub level: u64,
    pub fall: f64, // Sekunden bis zum nächsten Schritt
    pub last_drop: Instant,
    pub over: bool,
    pub paused: bool,
    pub flash: f32,
    pub shake: f32,
    bag: Vec<usize>,
    rng: Rng,
}

impl Game {
    pub fn new(seed: u64) -> Self {
        let mut g = Game {
            board: vec![None; W * H],
            piece: Piece::new(0),
            upcoming: Piece::new(0),
            score: 0,
            lines: 0,
            level: 1,
            fall: 0.5,
            last_drop: Instant::now(),
            over: false,
            paused: false,
            flash: 0.0,
            shake: 0.0,
            bag: Vec::new(),
            rng: Rng::seeded(seed),
        };
        g.reset(None);
        g
    }

    pub fn reset(&mut self, synth: Option<&Synth>) {
        for c in self.board.iter_mut() {
            *c = None;
        }
        self.bag.clear();
        self.piece = self.next_from_bag();
        self.upcoming = self.next_from_bag();
        self.score = 0;
        self.lines = 0;
        self.level = 1;
        self.fall = 0.5;
        self.last_drop = Instant::now();
        self.over = false;
        self.paused = false;
        self.flash = 0.0;
        self.shake = 0.0;
        if let Some(s) = synth {
            s.set_level(1);
        }
    }

    fn next_from_bag(&mut self) -> Piece {
        if self.bag.is_empty() {
            self.bag = (0..7).collect();
            // Fisher-Yates
            for i in (1..self.bag.len()).rev() {
                let j = self.rng.below(i + 1);
                self.bag.swap(i, j);
            }
        }
        Piece::new(self.bag.pop().unwrap())
    }

    pub fn at(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || x >= W as i32 || y < 0 || y >= H as i32 {
            return None;
        }
        self.board[y as usize * W + x as usize]
    }

    pub fn collide(&self, cs: &[(i32, i32); 4]) -> bool {
        for &(x, y) in cs.iter() {
            if x < 0 || x >= W as i32 || y >= H as i32 {
                return true;
            }
            if y >= 0 && self.board[y as usize * W + x as usize].is_some() {
                return true;
            }
        }
        false
    }

    pub fn ghost_y(&self) -> i32 {
        let mut gy = self.piece.y;
        while !self.collide(&self.piece.coords(None, 0, gy - self.piece.y + 1)) {
            gy += 1;
        }
        gy
    }

    pub fn move_(&mut self, dx: i32, synth: Option<&Synth>) {
        if !self.collide(&self.piece.coords(None, dx, 0)) {
            self.piece.x += dx;
            if let Some(s) = synth {
                s.sfx_move();
            }
        }
    }

    pub fn soft(&mut self, synth: Option<&Synth>) {
        if !self.collide(&self.piece.coords(None, 0, 1)) {
            self.piece.y += 1;
            self.score += 1;
            if let Some(s) = synth {
                s.sfx_soft();
            }
        }
    }

    pub fn rotate(&mut self, synth: Option<&Synth>) {
        let r = rotate_cells(&self.piece.cells);
        for dx in [0, -1, 1, -2, 2] {
            if !self.collide(&self.piece.coords(Some(&r), dx, 0)) {
                self.piece.cells = r;
                self.piece.x += dx;
                if let Some(s) = synth {
                    s.sfx_rotate();
                }
                return;
            }
        }
    }

    pub fn hard_drop(&mut self, synth: Option<&Synth>) {
        while !self.collide(&self.piece.coords(None, 0, 1)) {
            self.piece.y += 1;
            self.score += 2;
        }
        if let Some(s) = synth {
            s.sfx_hard();
        }
        self.shake = 1.0;
        self.lock(synth);
    }

    fn lock(&mut self, synth: Option<&Synth>) {
        for &(x, y) in self.piece.coords(None, 0, 0).iter() {
            if y >= 0 {
                self.board[y as usize * W + x as usize] = Some(self.piece.kind);
            }
        }
        // volle Zeilen entfernen
        let mut cleared = 0u64;
        let mut y = H as i32 - 1;
        while y >= 0 {
            let full = (0..W).all(|x| self.board[y as usize * W + x].is_some());
            if full {
                // Zeile entfernen, alles darüber eine Reihe nach unten
                for yy in (1..=y as usize).rev() {
                    for x in 0..W {
                        self.board[yy * W + x] = self.board[(yy - 1) * W + x];
                    }
                }
                for x in 0..W {
                    self.board[x] = None;
                }
                cleared += 1;
            } else {
                y -= 1;
            }
        }
        if cleared > 0 {
            let prev = self.level;
            self.score += SCORE_TABLE[cleared as usize] * self.level;
            self.lines += cleared;
            self.level = 1 + self.lines / 10;
            self.fall = (0.5 - (self.level as f64 - 1.0) * 0.04).max(0.05);
            self.flash = 1.0;
            self.shake = 1.0;
            if let Some(s) = synth {
                s.sfx_clear(cleared as u32);
                if self.level > prev {
                    s.set_level(self.level);
                    s.sfx_levelup();
                }
            }
        } else if let Some(s) = synth {
            s.sfx_lock();
            s.bump(0.05);
        }
        self.piece = std::mem::replace(&mut self.upcoming, Piece::new(0));
        self.upcoming = self.next_from_bag();
        if self.collide(&self.piece.coords(None, 0, 0)) {
            self.over = true;
            if let Some(s) = synth {
                s.sfx_over();
            }
        }
    }

    pub fn tick(&mut self, synth: Option<&Synth>) {
        if self.last_drop.elapsed().as_secs_f64() >= self.fall {
            self.last_drop = Instant::now();
            if !self.collide(&self.piece.coords(None, 0, 1)) {
                self.piece.y += 1;
            } else {
                self.lock(synth);
            }
        }
    }
}
