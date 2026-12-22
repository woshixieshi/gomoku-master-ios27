pub const BOARD_SIZE: usize = 15;
pub const BOARD_CELLS: usize = BOARD_SIZE * BOARD_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Stone {
    #[default]
    Empty = 0,
    Black = 1,
    White = 2,
}

impl Stone {
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Stone::Black => Stone::White,
            Stone::White => Stone::Black,
            Stone::Empty => Stone::Empty,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Stone::Black,
            2 => Stone::White,
            _ => Stone::Empty,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    pub x: usize,
    pub y: usize,
}

impl Pos {
    #[inline]
    pub const fn new(x: usize, y: usize) -> Self {
        Self { x, y }
    }

    #[inline]
    pub const fn is_valid(self) -> bool {
        self.x < BOARD_SIZE && self.y < BOARD_SIZE
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.y * BOARD_SIZE + self.x
    }

    #[inline]
    pub const fn from_index(idx: usize) -> Self {
        Self {
            x: idx % BOARD_SIZE,
            y: idx / BOARD_SIZE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RuleSet {
    #[default]
    Freestyle,
    Standard,
    Renju,
}

impl RuleSet {
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => RuleSet::Standard,
            4 => RuleSet::Renju,
            _ => RuleSet::Freestyle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    cells: [Stone; BOARD_CELLS],
    history: Vec<(Pos, Stone)>,
    black_count: usize,
    white_count: usize,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

const DIRS: [(isize, isize); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];

impl Board {
    pub fn new() -> Self {
        Self {
            cells: [Stone::Empty; BOARD_CELLS],
            history: Vec::with_capacity(64),
            black_count: 0,
            white_count: 0,
        }
    }

    pub fn from_cells(cells: [Stone; BOARD_CELLS]) -> Self {
        let mut black_count = 0;
        let mut white_count = 0;
        for &s in &cells {
            match s {
                Stone::Black => black_count += 1,
                Stone::White => white_count += 1,
                Stone::Empty => {}
            }
        }
        Self {
            cells,
            history: Vec::new(),
            black_count,
            white_count,
        }
    }

    #[inline]
    pub fn cells(&self) -> &[Stone; BOARD_CELLS] {
        &self.cells
    }

    #[inline]
    pub fn get(&self, pos: Pos) -> Stone {
        if pos.is_valid() {
            self.cells[pos.index()]
        } else {
            Stone::Empty
        }
    }

    #[inline]
    pub fn get_xy(&self, x: usize, y: usize) -> Stone {
        if x < BOARD_SIZE && y < BOARD_SIZE {
            self.cells[y * BOARD_SIZE + x]
        } else {
            Stone::Empty
        }
    }

    #[inline]
    pub fn black_count(&self) -> usize {
        self.black_count
    }

    #[inline]
    pub fn white_count(&self) -> usize {
        self.white_count
    }

    #[inline]
    pub fn stone_count(&self) -> usize {
        self.black_count + self.white_count
    }

    #[inline]
    pub fn side_to_move(&self) -> Stone {
        if self.black_count <= self.white_count {
            Stone::Black
        } else {
            Stone::White
        }
    }

    #[inline]
    pub fn last_move(&self) -> Option<(Pos, Stone)> {
        self.history.last().copied()
    }

    pub fn clear(&mut self) {
        self.cells.fill(Stone::Empty);
        self.history.clear();
        self.black_count = 0;
        self.white_count = 0;
    }

    pub fn place(&mut self, pos: Pos, stone: Stone) -> bool {
        if !pos.is_valid() || stone == Stone::Empty || self.cells[pos.index()] != Stone::Empty {
            return false;
        }
        self.cells[pos.index()] = stone;
        self.history.push((pos, stone));
        match stone {
            Stone::Black => self.black_count += 1,
            Stone::White => self.white_count += 1,
            Stone::Empty => {}
        }
        true
    }

    /// Sync from visually observed board, returning whether board changed and any single newly added move.
    pub fn sync_from_visual(&mut self, observed: &Board) -> (bool, Option<Pos>) {
        if self.cells == observed.cells {
            return (false, None);
        }

        let mut added = Vec::new();
        let mut removed_or_changed = false;
        for idx in 0..BOARD_CELLS {
            let a = self.cells[idx];
            let b = observed.cells[idx];
            if a == b {
                continue;
            }
            if a == Stone::Empty && b != Stone::Empty {
                added.push((Pos::from_index(idx), b));
            } else {
                removed_or_changed = true;
            }
        }

        if !removed_or_changed && added.len() == 1 {
            let (p, st) = added[0];
            self.place(p, st);
            return (true, Some(p));
        }

        if !removed_or_changed && !added.is_empty() {
            let blacks: Vec<Pos> = added.iter().filter(|(_, s)| *s == Stone::Black).map(|(p, _)| *p).collect();
            let whites: Vec<Pos> = added.iter().filter(|(_, s)| *s == Stone::White).map(|(p, _)| *p).collect();
            let (mut bi, mut wi) = (0, 0);
            while bi < blacks.len() || wi < whites.len() {
                if self.side_to_move() == Stone::Black && bi < blacks.len() {
                    self.place(blacks[bi], Stone::Black);
                    bi += 1;
                } else if wi < whites.len() {
                    self.place(whites[wi], Stone::White);
                    wi += 1;
                } else if bi < blacks.len() {
                    self.place(blacks[bi], Stone::Black);
                    bi += 1;
                }
            }
            return (true, self.history.last().map(|(p, _)| *p));
        }

        // Full reset or undo/divergence
        self.cells = observed.cells;
        self.black_count = observed.black_count;
        self.white_count = observed.white_count;
        self.history = self.build_alternating();
        (true, None)
    }

    /// Alternating (Black, White, Black, White...) move list for Rapfi.
    pub fn ordered_moves(&self) -> Vec<(Pos, Stone)> {
        if self.history.len() == self.stone_count()
            && !self.history.is_empty()
            && self.history[0].1 == Stone::Black
        {
            let mut ok = true;
            for (i, &(p, st)) in self.history.iter().enumerate() {
                let expected = if i % 2 == 0 { Stone::Black } else { Stone::White };
                if self.cells[p.index()] != st || st != expected {
                    ok = false;
                    break;
                }
            }
            if ok {
                return self.history.clone();
            }
        }
        self.build_alternating()
    }

    fn build_alternating(&self) -> Vec<(Pos, Stone)> {
        let mut blacks = Vec::with_capacity(self.black_count);
        let mut whites = Vec::with_capacity(self.white_count);
        for y in 0..BOARD_SIZE {
            for x in 0..BOARD_SIZE {
                match self.get_xy(x, y) {
                    Stone::Black => blacks.push(Pos::new(x, y)),
                    Stone::White => whites.push(Pos::new(x, y)),
                    Stone::Empty => {}
                }
            }
        }
        let mut out = Vec::with_capacity(blacks.len() + whites.len());
        let (mut bi, mut wi) = (0, 0);
        while bi < blacks.len() || wi < whites.len() {
            if bi < blacks.len() {
                out.push((blacks[bi], Stone::Black));
                bi += 1;
            }
            if wi < whites.len() {
                out.push((whites[wi], Stone::White));
                wi += 1;
            }
        }
        out
    }

    /// Return 0=Ongoing, 1=Black win, 2=White win, 3=Draw.
    pub fn winner_code(&self, rule: RuleSet) -> i32 {
        for y in 0..BOARD_SIZE {
            for x in 0..BOARD_SIZE {
                let st = self.get_xy(x, y);
                if st == Stone::Empty {
                    continue;
                }
                for &(dx, dy) in &DIRS {
                    let px = x as isize - dx;
                    let py = y as isize - dy;
                    if px >= 0
                        && py >= 0
                        && (px as usize) < BOARD_SIZE
                        && (py as usize) < BOARD_SIZE
                        && self.get_xy(px as usize, py as usize) == st
                    {
                        continue;
                    }
                    let mut len = 1usize;
                    let mut cx = x as isize + dx;
                    let mut cy = y as isize + dy;
                    while cx >= 0
                        && cy >= 0
                        && (cx as usize) < BOARD_SIZE
                        && (cy as usize) < BOARD_SIZE
                        && self.get_xy(cx as usize, cy as usize) == st
                    {
                        len += 1;
                        cx += dx;
                        cy += dy;
                    }
                    let win = match rule {
                        RuleSet::Freestyle => len >= 5,
                        RuleSet::Standard => len == 5,
                        RuleSet::Renju => {
                            if st == Stone::Black {
                                len == 5
                            } else {
                                len >= 5
                            }
                        }
                    };
                    if win {
                        return st as i32;
                    }
                }
            }
        }
        if self.stone_count() == BOARD_CELLS {
            3
        } else {
            0
        }
    }
}
