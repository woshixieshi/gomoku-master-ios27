use crate::board::{BOARD_CELLS, BOARD_SIZE, Pos, RuleSet, Stone};
use std::time::{Duration, Instant};

const INF: i32 = 1_000_000;
const MATE: i32 = 900_000;
const DIRS: [(isize, isize); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];

#[derive(Debug, Clone)]
pub struct BuiltinOutput {
    pub best_pos: Pos,
    pub eval_cp: i32,
    pub mate_plies: i32,
    pub winrate: f32,
    pub depth: u32,
    pub nodes: u64,
    pub pv: Vec<Pos>,
}

#[derive(Clone, Copy)]
struct TtEntry {
    hash: u64,
    depth: i8,
    flag: u8,
    score: i32,
    best_move: u8,
}

/// Pure-Rust zero-dependency Gomoku engine (VCF + PVS Alpha-Beta + Transposition Table).
/// Serves as an instant mobile fallback if external Mix9sVQ NNUE weights are not bundled.
pub struct BuiltinEngine {
    zobrist: [[u64; 2]; BOARD_CELLS],
    tt: Vec<TtEntry>,
}

impl Default for BuiltinEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl BuiltinEngine {
    pub fn new() -> Self {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_u64 = || {
            seed ^= seed >> 12;
            seed ^= seed << 25;
            seed ^= seed >> 27;
            seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let mut zobrist = [[0u64; 2]; BOARD_CELLS];
        for slot in &mut zobrist {
            slot[0] = next_u64();
            slot[1] = next_u64();
        }
        let tt_size = 1 << 17; // 131k entries (~2 MB, lightweight for iOS)
        Self {
            zobrist,
            tt: vec![
                TtEntry {
                    hash: 0,
                    depth: -1,
                    flag: 0,
                    score: 0,
                    best_move: 255,
                };
                tt_size
            ],
        }
    }

    pub fn search(
        &mut self,
        initial_cells: &[Stone; BOARD_CELLS],
        side: Stone,
        rule: RuleSet,
        time_limit_ms: u64,
    ) -> BuiltinOutput {
        let start = Instant::now();
        let deadline = start + Duration::from_millis(time_limit_ms.clamp(40, 15_000));

        let stone_count = initial_cells.iter().filter(|&&s| s != Stone::Empty).count();
        if stone_count == 0 {
            let best = Pos::new(BOARD_SIZE / 2, BOARD_SIZE / 2);
            return BuiltinOutput {
                best_pos: best,
                eval_cp: 35,
                mate_plies: 0,
                winrate: 0.54,
                depth: 1,
                nodes: 1,
                pv: vec![best],
            };
        }

        let mut cells = *initial_cells;
        let mut hash = 0u64;
        for (idx, &st) in cells.iter().enumerate() {
            match st {
                Stone::Black => hash ^= self.zobrist[idx][0],
                Stone::White => hash ^= self.zobrist[idx][1],
                Stone::Empty => {}
            }
        }

        let candidates = generate_candidates(&cells, side, rule);
        if candidates.is_empty() {
            let fallback = Pos::new(7, 7);
            return BuiltinOutput {
                best_pos: fallback,
                eval_cp: 0,
                mate_plies: 0,
                winrate: 0.5,
                depth: 0,
                nodes: 0,
                pv: vec![fallback],
            };
        }

        // Immediate winning five
        for &(pos, _) in &candidates {
            if makes_five(&cells, pos, side, rule) {
                return BuiltinOutput {
                    best_pos: pos,
                    eval_cp: 30_000,
                    mate_plies: 1,
                    winrate: 0.999,
                    depth: 1,
                    nodes: 1,
                    pv: vec![pos],
                };
            }
        }

        // Immediate forced block against opponent's five threat
        let opp = side.opposite();
        let opp_fives: Vec<Pos> = candidates
            .iter()
            .filter(|&&(p, _)| makes_five(&cells, p, opp, rule))
            .map(|&(p, _)| p)
            .collect();
        if opp_fives.len() == 1 {
            let forced = opp_fives[0];
            let ev = evaluate_board(&cells, side) / 10;
            return BuiltinOutput {
                best_pos: forced,
                eval_cp: ev,
                mate_plies: 0,
                winrate: cp_to_winrate(ev),
                depth: 1,
                nodes: candidates.len() as u64,
                pv: vec![forced],
            };
        }

        // Fast VCF check (up to 11 plies)
        let mut nodes = 0u64;
        let mut vcf_pv = Vec::new();
        if vcf_search(&mut cells, side, rule, 11, deadline, &mut nodes, &mut vcf_pv) {
            if let Some(&best) = vcf_pv.first() {
                let plies = vcf_pv.len().max(1) as i32;
                return BuiltinOutput {
                    best_pos: best,
                    eval_cp: 30_000 - plies,
                    mate_plies: plies,
                    winrate: 0.999,
                    depth: plies as u32,
                    nodes,
                    pv: vcf_pv,
                };
            }
        }

        let mut best_pos = candidates[0].0;
        let mut best_score = 0i32;
        let mut best_depth = 1u32;
        let mut best_pv = vec![best_pos];
        let mut root_order: Vec<Pos> = candidates.iter().take(22).map(|&(p, _)| p).collect();
        let max_depth = 6i32;

        for depth in 1..=max_depth {
            if Instant::now() >= deadline {
                break;
            }
            let mut scored_roots: Vec<(Pos, i32, Vec<Pos>)> = Vec::with_capacity(root_order.len());
            let mut alpha = -INF;
            let beta = INF;
            let mut aborted = false;

            for (idx, &mv) in root_order.iter().enumerate() {
                if idx > 0 && Instant::now() >= deadline {
                    aborted = true;
                    break;
                }
                let ci = mv.index();
                cells[ci] = side;
                let next_hash = hash ^ self.zobrist[ci][stone_z_idx(side)];

                let score = if idx == 0 {
                    -self.negamax(
                        &mut cells,
                        next_hash,
                        opp,
                        rule,
                        depth - 1,
                        1,
                        -beta,
                        -alpha,
                        deadline,
                        &mut nodes,
                    )
                } else {
                    let mut sc = -self.negamax(
                        &mut cells,
                        next_hash,
                        opp,
                        rule,
                        depth - 1,
                        1,
                        -alpha - 1,
                        -alpha,
                        deadline,
                        &mut nodes,
                    );
                    if sc > alpha && sc < beta && Instant::now() < deadline {
                        sc = -self.negamax(
                            &mut cells,
                            next_hash,
                            opp,
                            rule,
                            depth - 1,
                            1,
                            -beta,
                            -alpha,
                            deadline,
                            &mut nodes,
                        );
                    }
                    sc
                };

                cells[ci] = Stone::Empty;

                let mut pv = vec![mv];
                self.extract_pv(&mut cells, next_hash, opp, &mut pv, depth as usize);
                scored_roots.push((mv, score, pv));
                if score > alpha {
                    alpha = score;
                }
            }

            if aborted && scored_roots.is_empty() {
                break;
            }
            scored_roots.sort_by(|a, b| b.1.cmp(&a.1));
            if let Some((top_pos, top_score, top_pv)) = scored_roots.first() {
                best_pos = *top_pos;
                best_score = *top_score;
                best_depth = depth as u32;
                best_pv = top_pv.clone();
                root_order = scored_roots.iter().map(|&(p, _, _)| p).collect();
                if best_score.abs() >= MATE - 50 {
                    break;
                }
            }
            if aborted {
                break;
            }
        }

        let (eval_cp, mate_plies, winrate) = if best_score >= MATE - 200 {
            let m = (MATE - best_score).max(1);
            (30_000 - m, m, 0.999)
        } else if best_score <= -MATE + 200 {
            let m = (MATE + best_score).max(1);
            (-30_000 + m, -m, 0.001)
        } else {
            let cp = best_score / 10;
            (cp, 0, cp_to_winrate(cp))
        };

        BuiltinOutput {
            best_pos,
            eval_cp,
            mate_plies,
            winrate,
            depth: best_depth,
            nodes,
            pv: best_pv,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn negamax(
        &mut self,
        cells: &mut [Stone; BOARD_CELLS],
        hash: u64,
        side: Stone,
        rule: RuleSet,
        depth: i32,
        ply: i32,
        mut alpha: i32,
        beta: i32,
        deadline: Instant,
        nodes: &mut u64,
    ) -> i32 {
        *nodes += 1;
        if (*nodes & 1023) == 0 && Instant::now() >= deadline {
            return evaluate_board(cells, side);
        }

        let mask = self.tt.len() - 1;
        let tt_idx = (hash as usize) & mask;
        let entry = self.tt[tt_idx];
        let mut tt_move = None;
        if entry.hash == hash && entry.depth >= 0 {
            if entry.best_move < BOARD_CELLS as u8 {
                tt_move = Some(Pos::from_index(entry.best_move as usize));
            }
            if entry.depth as i32 >= depth {
                match entry.flag {
                    0 => return entry.score,
                    1 if entry.score >= beta => return entry.score,
                    2 if entry.score <= alpha => return entry.score,
                    _ => {}
                }
            }
        }

        if depth <= 0 {
            return evaluate_board(cells, side);
        }

        let mut cands = generate_candidates(cells, side, rule);
        if cands.is_empty() {
            return 0;
        }

        for &(p, _) in &cands {
            if makes_five(cells, p, side, rule) {
                return MATE - ply;
            }
        }

        if let Some(tm) = tt_move {
            if let Some(pos_i) = cands.iter().position(|&(p, _)| p == tm) {
                cands.swap(0, pos_i);
            }
        }

        let limit = match depth {
            1 => 10,
            2 => 14,
            _ => 18,
        };
        cands.truncate(limit);

        let orig_alpha = alpha;
        let mut best_score = -INF;
        let mut best_mv = cands[0].0;
        let opp = side.opposite();

        for (i, &(mv, _)) in cands.iter().enumerate() {
            let ci = mv.index();
            cells[ci] = side;
            let next_hash = hash ^ self.zobrist[ci][stone_z_idx(side)];

            let score = if i == 0 {
                -self.negamax(
                    cells,
                    next_hash,
                    opp,
                    rule,
                    depth - 1,
                    ply + 1,
                    -beta,
                    -alpha,
                    deadline,
                    nodes,
                )
            } else {
                let mut sc = -self.negamax(
                    cells,
                    next_hash,
                    opp,
                    rule,
                    depth - 1,
                    ply + 1,
                    -alpha - 1,
                    -alpha,
                    deadline,
                    nodes,
                );
                if sc > alpha && sc < beta {
                    sc = -self.negamax(
                        cells,
                        next_hash,
                        opp,
                        rule,
                        depth - 1,
                        ply + 1,
                        -beta,
                        -alpha,
                        deadline,
                        nodes,
                    );
                }
                sc
            };

            cells[ci] = Stone::Empty;

            if score > best_score {
                best_score = score;
                best_mv = mv;
            }
            if score > alpha {
                alpha = score;
            }
            if alpha >= beta {
                break;
            }
        }

        let flag = if best_score <= orig_alpha {
            2
        } else if best_score >= beta {
            1
        } else {
            0
        };
        self.tt[tt_idx] = TtEntry {
            hash,
            depth: depth as i8,
            flag,
            score: best_score,
            best_move: best_mv.index() as u8,
        };
        best_score
    }

    fn extract_pv(
        &self,
        cells: &mut [Stone; BOARD_CELLS],
        mut hash: u64,
        mut side: Stone,
        pv: &mut Vec<Pos>,
        max_len: usize,
    ) {
        let mask = self.tt.len() - 1;
        let mut pushed = Vec::new();
        for _ in 0..max_len {
            let entry = self.tt[(hash as usize) & mask];
            if entry.hash != hash || entry.best_move >= BOARD_CELLS as u8 {
                break;
            }
            let pos = Pos::from_index(entry.best_move as usize);
            if cells[pos.index()] != Stone::Empty {
                break;
            }
            cells[pos.index()] = side;
            pushed.push(pos);
            pv.push(pos);
            hash ^= self.zobrist[pos.index()][stone_z_idx(side)];
            side = side.opposite();
        }
        for p in pushed {
            cells[p.index()] = Stone::Empty;
        }
    }
}

#[inline]
fn stone_z_idx(s: Stone) -> usize {
    match s {
        Stone::Black => 0,
        _ => 1,
    }
}

#[inline]
fn cp_to_winrate(cp: i32) -> f32 {
    1.0 / (1.0 + (-(cp as f32) / 280.0).exp())
}

fn is_renju_forbidden_black(cells: &[Stone; BOARD_CELLS], pos: Pos) -> bool {
    if cells[pos.index()] != Stone::Empty {
        return false;
    }
    let mut exact_five = false;
    let mut overline = false;
    let mut fours = 0;
    let mut open_threes = 0;

    for &(dx, dy) in &DIRS {
        let (cnt, open) = line_count_if_placed(cells, pos, dx, dy, Stone::Black);
        if cnt == 5 {
            exact_five = true;
        } else if cnt > 5 {
            overline = true;
        } else if cnt == 4 && open >= 1 {
            fours += 1;
        } else if cnt == 3 && open == 2 {
            open_threes += 1;
        }
    }
    if exact_five {
        return false;
    }
    overline || fours >= 2 || open_threes >= 2
}

fn generate_candidates(
    cells: &[Stone; BOARD_CELLS],
    side: Stone,
    rule: RuleSet,
) -> Vec<(Pos, i32)> {
    let mut near = [false; BOARD_CELLS];
    for y in 0..BOARD_SIZE {
        for x in 0..BOARD_SIZE {
            if cells[y * BOARD_SIZE + x] != Stone::Empty {
                let y0 = y.saturating_sub(2);
                let y1 = (y + 2).min(BOARD_SIZE - 1);
                let x0 = x.saturating_sub(2);
                let x1 = (x + 2).min(BOARD_SIZE - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        if cells[ny * BOARD_SIZE + nx] == Stone::Empty {
                            near[ny * BOARD_SIZE + nx] = true;
                        }
                    }
                }
            }
        }
    }

    let opp = side.opposite();
    let check_renju = rule == RuleSet::Renju && side == Stone::Black;
    let mut out = Vec::with_capacity(48);

    for (idx, &is_near) in near.iter().enumerate() {
        if !is_near {
            continue;
        }
        let pos = Pos::from_index(idx);
        if check_renju && is_renju_forbidden_black(cells, pos) {
            continue;
        }
        let atk = point_tactical_score(cells, pos, side);
        let def = point_tactical_score(cells, pos, opp);
        let center_bias = 14 - ((pos.x as i32 - 7).abs() + (pos.y as i32 - 7).abs());
        out.push((pos, atk + (def * 9 / 10) + center_bias));
    }

    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

fn makes_five(cells: &[Stone; BOARD_CELLS], pos: Pos, side: Stone, rule: RuleSet) -> bool {
    for &(dx, dy) in &DIRS {
        let mut count = 1usize;
        for dir in [-1isize, 1isize] {
            let mut cx = pos.x as isize + dx * dir;
            let mut cy = pos.y as isize + dy * dir;
            while cx >= 0
                && cy >= 0
                && (cx as usize) < BOARD_SIZE
                && (cy as usize) < BOARD_SIZE
                && cells[(cy as usize) * BOARD_SIZE + (cx as usize)] == side
            {
                count += 1;
                cx += dx * dir;
                cy += dy * dir;
            }
        }
        let win = match rule {
            RuleSet::Freestyle => count >= 5,
            RuleSet::Standard => count == 5,
            RuleSet::Renju => {
                if side == Stone::Black {
                    count == 5
                } else {
                    count >= 5
                }
            }
        };
        if win {
            return true;
        }
    }
    false
}

fn vcf_search(
    cells: &mut [Stone; BOARD_CELLS],
    attacker: Stone,
    rule: RuleSet,
    depth: i32,
    deadline: Instant,
    nodes: &mut u64,
    pv: &mut Vec<Pos>,
) -> bool {
    *nodes += 1;
    if depth <= 0 || ((*nodes & 255) == 0 && Instant::now() >= deadline) {
        return false;
    }
    let defender = attacker.opposite();

    let mut def_win_exists = false;
    let cands = generate_candidates(cells, attacker, rule);
    for &(p, _) in &cands {
        if makes_five(cells, p, attacker, rule) {
            pv.push(p);
            return true;
        }
        if makes_five(cells, p, defender, rule) {
            def_win_exists = true;
        }
    }
    if def_win_exists {
        return false;
    }

    for &(mv, _) in cands.iter().take(22) {
        cells[mv.index()] = attacker;
        let blocks = find_five_completions(cells, mv, attacker, rule);
        if blocks.len() >= 2 {
            cells[mv.index()] = Stone::Empty;
            pv.push(mv);
            return true;
        }
        if blocks.len() == 1 {
            let reply = blocks[0];
            if !makes_five(cells, reply, defender, rule) {
                cells[reply.index()] = defender;
                let mut child_pv = Vec::new();
                let won = vcf_search(cells, attacker, rule, depth - 2, deadline, nodes, &mut child_pv);
                cells[reply.index()] = Stone::Empty;
                if won {
                    cells[mv.index()] = Stone::Empty;
                    pv.push(mv);
                    pv.push(reply);
                    pv.extend(child_pv);
                    return true;
                }
            }
        }
        cells[mv.index()] = Stone::Empty;
    }
    false
}

fn find_five_completions(
    cells: &[Stone; BOARD_CELLS],
    last_mv: Pos,
    side: Stone,
    rule: RuleSet,
) -> Vec<Pos> {
    let mut completions = Vec::new();
    for &(dx, dy) in &DIRS {
        for step in -4isize..=4 {
            let cx = last_mv.x as isize + dx * step;
            let cy = last_mv.y as isize + dy * step;
            if cx >= 0 && cy >= 0 && (cx as usize) < BOARD_SIZE && (cy as usize) < BOARD_SIZE {
                let p = Pos::new(cx as usize, cy as usize);
                if cells[p.index()] == Stone::Empty
                    && !completions.contains(&p)
                    && makes_five(cells, p, side, rule)
                {
                    completions.push(p);
                }
            }
        }
    }
    completions
}

fn point_tactical_score(cells: &[Stone; BOARD_CELLS], pos: Pos, side: Stone) -> i32 {
    let mut total = 0i32;
    let mut open_threes = 0;
    let mut fours = 0;

    for &(dx, dy) in &DIRS {
        let (cnt, open_ends) = line_count_if_placed(cells, pos, dx, dy, side);
        if cnt >= 5 {
            return 500_000;
        }
        match (cnt, open_ends) {
            (4, 2) => {
                total += 80_000;
                fours += 1;
            }
            (4, 1) => {
                total += 12_000;
                fours += 1;
            }
            (3, 2) => {
                total += 7_500;
                open_threes += 1;
            }
            (3, 1) => total += 900,
            (2, 2) => total += 650,
            (2, 1) => total += 110,
            (1, 2) => total += 35,
            _ => {}
        }
    }

    if fours >= 2 {
        total += 90_000;
    } else if fours >= 1 && open_threes >= 1 {
        total += 60_000;
    } else if open_threes >= 2 {
        total += 25_000;
    }
    total
}

fn line_count_if_placed(
    cells: &[Stone; BOARD_CELLS],
    pos: Pos,
    dx: isize,
    dy: isize,
    side: Stone,
) -> (usize, usize) {
    let mut count = 1usize;
    let mut open_ends = 0usize;

    for dir in [-1isize, 1isize] {
        let mut cx = pos.x as isize + dx * dir;
        let mut cy = pos.y as isize + dy * dir;
        while cx >= 0
            && cy >= 0
            && (cx as usize) < BOARD_SIZE
            && (cy as usize) < BOARD_SIZE
            && cells[(cy as usize) * BOARD_SIZE + (cx as usize)] == side
        {
            count += 1;
            cx += dx * dir;
            cy += dy * dir;
        }
        if cx >= 0
            && cy >= 0
            && (cx as usize) < BOARD_SIZE
            && (cy as usize) < BOARD_SIZE
            && cells[(cy as usize) * BOARD_SIZE + (cx as usize)] == Stone::Empty
        {
            open_ends += 1;
        }
    }

    (count, open_ends)
}

fn evaluate_board(cells: &[Stone; BOARD_CELLS], side_to_move: Stone) -> i32 {
    let my_score = evaluate_side(cells, side_to_move);
    let opp_score = evaluate_side(cells, side_to_move.opposite());
    my_score + (my_score / 10) - opp_score
}

fn evaluate_side(cells: &[Stone; BOARD_CELLS], side: Stone) -> i32 {
    let mut total = 0i32;
    for y in 0..BOARD_SIZE {
        total += score_scan_line(cells, 0, y as isize, 1, 0, BOARD_SIZE, side);
    }
    for x in 0..BOARD_SIZE {
        total += score_scan_line(cells, x as isize, 0, 0, 1, BOARD_SIZE, side);
    }
    for x in 0..BOARD_SIZE {
        let len = BOARD_SIZE - x;
        if len >= 5 {
            total += score_scan_line(cells, x as isize, 0, 1, 1, len, side);
        }
    }
    for y in 1..BOARD_SIZE {
        let len = BOARD_SIZE - y;
        if len >= 5 {
            total += score_scan_line(cells, 0, y as isize, 1, 1, len, side);
        }
    }
    for x in 4..BOARD_SIZE {
        total += score_scan_line(cells, x as isize, 0, -1, 1, x + 1, side);
    }
    for y in 1..=(BOARD_SIZE - 5) {
        let len = BOARD_SIZE - y;
        total += score_scan_line(cells, (BOARD_SIZE - 1) as isize, y as isize, -1, 1, len, side);
    }
    total
}

fn score_scan_line(
    cells: &[Stone; BOARD_CELLS],
    sx: isize,
    sy: isize,
    dx: isize,
    dy: isize,
    len: usize,
    side: Stone,
) -> i32 {
    let mut score = 0i32;
    let mut i = 0usize;
    while i < len {
        let x = (sx + dx * i as isize) as usize;
        let y = (sy + dy * i as isize) as usize;
        if cells[y * BOARD_SIZE + x] != side {
            i += 1;
            continue;
        }
        let start = i;
        while i < len {
            let cx = (sx + dx * i as isize) as usize;
            let cy = (sy + dy * i as isize) as usize;
            if cells[cy * BOARD_SIZE + cx] == side {
                i += 1;
            } else {
                break;
            }
        }
        let run = i - start;
        let left_open = if start > 0 {
            let lx = (sx + dx * (start - 1) as isize) as usize;
            let ly = (sy + dy * (start - 1) as isize) as usize;
            cells[ly * BOARD_SIZE + lx] == Stone::Empty
        } else {
            false
        };
        let right_open = if i < len {
            let rx = (sx + dx * i as isize) as usize;
            let ry = (sy + dy * i as isize) as usize;
            cells[ry * BOARD_SIZE + rx] == Stone::Empty
        } else {
            false
        };
        let open = usize::from(left_open) + usize::from(right_open);
        score += match (run, open) {
            (r, _) if r >= 5 => 400_000,
            (4, 2) => 45_000,
            (4, 1) => 6_500,
            (3, 2) => 4_200,
            (3, 1) => 550,
            (2, 2) => 380,
            (2, 1) => 70,
            (1, 2) => 18,
            _ => 0,
        };
    }
    score
}
