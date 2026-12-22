pub mod board;
pub mod builtin_ai;
pub mod vision;

use crate::board::{BOARD_CELLS, Board, Pos, RuleSet, Stone};
use crate::builtin_ai::BuiltinEngine;
use crate::vision::{BgraView, BoardGeometry, classify_stones, detect_board, verify_and_track};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;

/// Opaque vision context holding locked grid geometry and multi-frame anti-flicker debouncer.
pub struct GomokuVisionCtx {
    stability_frames: u32,
    min_confidence: f32,
    locked_geom: Option<BoardGeometry>,
    consecutive_misses: u32,
    stabilized_board: Board,
    has_stabilized: bool,
    pending_cells: Option<[Stone; BOARD_CELLS]>,
    pending_streak: u32,
    last_move: Option<Pos>,
    last_bg_rgb: [u8; 3],
}

impl GomokuVisionCtx {
    pub fn new(stability_frames: u32, min_confidence: f32) -> Self {
        Self {
            stability_frames: stability_frames.clamp(1, 10),
            min_confidence: min_confidence.clamp(0.20, 0.90),
            locked_geom: None,
            consecutive_misses: 0,
            stabilized_board: Board::new(),
            has_stabilized: false,
            pending_cells: None,
            pending_streak: 0,
            last_move: None,
            last_bg_rgb: [222, 184, 126],
        }
    }

    pub fn reset(&mut self) {
        self.locked_geom = None;
        self.consecutive_misses = 0;
        self.stabilized_board.clear();
        self.has_stabilized = false;
        self.pending_cells = None;
        self.pending_streak = 0;
        self.last_move = None;
    }

    pub fn process_frame(
        &mut self,
        frame: &BgraView<'_>,
        rule: RuleSet,
    ) -> GomokuVisionFrameResult {
        let mut out = GomokuVisionFrameResult::default();

        // 1. Track existing locked board or scan for a new 15x15 grid
        if let Some(prev) = self.locked_geom {
            if let Some(updated) = verify_and_track(frame, prev, self.min_confidence) {
                self.locked_geom = Some(updated);
                self.consecutive_misses = 0;
            } else {
                self.consecutive_misses += 1;
                if self.consecutive_misses >= 4 {
                    self.locked_geom = detect_board(frame, self.min_confidence);
                    if self.locked_geom.is_some() {
                        self.consecutive_misses = 0;
                    }
                }
            }
        } else {
            self.locked_geom = detect_board(frame, self.min_confidence);
            self.consecutive_misses = 0;
        }

        let Some(geom) = self.locked_geom else {
            return out;
        };

        // 2. Classify all 225 intersections
        let (observed, bg_rgb) = classify_stones(frame, &geom);
        self.last_bg_rgb = bg_rgb;
        let obs_cells = *observed.cells();

        // 3. Multi-frame debounce (prevents transient animations / finger tap flicker)
        let mut board_changed = false;
        if !self.has_stabilized {
            if self.pending_cells.as_ref() == Some(&obs_cells) {
                self.pending_streak += 1;
            } else {
                self.pending_cells = Some(obs_cells);
                self.pending_streak = 1;
            }
            if self.pending_streak >= self.stability_frames {
                let (_, maybe_mv) = self.stabilized_board.sync_from_visual(&observed);
                self.has_stabilized = true;
                self.last_move = maybe_mv.or_else(|| self.stabilized_board.last_move().map(|(p, _)| p));
                self.pending_cells = None;
                self.pending_streak = 0;
                board_changed = true;
            }
        } else if obs_cells == *self.stabilized_board.cells() {
            self.pending_cells = None;
            self.pending_streak = 0;
        } else {
            if self.pending_cells.as_ref() == Some(&obs_cells) {
                self.pending_streak += 1;
            } else {
                self.pending_cells = Some(obs_cells);
                self.pending_streak = 1;
            }
            if self.pending_streak >= self.stability_frames {
                let (changed, maybe_mv) = self.stabilized_board.sync_from_visual(&observed);
                if changed {
                    self.last_move =
                        maybe_mv.or_else(|| self.stabilized_board.last_move().map(|(p, _)| p));
                    board_changed = true;
                }
                self.pending_cells = None;
                self.pending_streak = 0;
            }
        }

        // 4. Populate C-ABI struct
        out.locked = 1;
        out.board_changed = i32::from(board_changed);
        out.confidence = geom.confidence;
        out.origin_x = geom.origin_x;
        out.origin_y = geom.origin_y;
        out.step_x = geom.step_x;
        out.step_y = geom.step_y;

        let active_board = if self.has_stabilized {
            &self.stabilized_board
        } else {
            &observed
        };

        for (i, &st) in active_board.cells().iter().enumerate() {
            out.cells[i] = st as u8;
        }
        out.black_count = active_board.black_count() as i32;
        out.white_count = active_board.white_count() as i32;
        out.side_to_move = active_board.side_to_move() as i32;
        if let Some(lm) = self.last_move {
            out.last_move_x = lm.x as i32;
            out.last_move_y = lm.y as i32;
        } else {
            out.last_move_x = -1;
            out.last_move_y = -1;
        }
        out.winner = active_board.winner_code(rule);
        out.bg_r = self.last_bg_rgb[0];
        out.bg_g = self.last_bg_rgb[1];
        out.bg_b = self.last_bg_rgb[2];

        let ordered = active_board.ordered_moves();
        let count = ordered.len().min(BOARD_CELLS);
        out.ordered_count = count as i32;
        for (i, &(p, _)) in ordered.iter().take(count).enumerate() {
            out.ordered_xy[i * 2] = p.x as i32;
            out.ordered_xy[i * 2 + 1] = p.y as i32;
        }

        out
    }
}

/// C-ABI result struct mirroring `rust-core/include/gomoku_core.h`.
#[repr(C)]
pub struct GomokuVisionFrameResult {
    pub locked: i32,
    pub board_changed: i32,
    pub confidence: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub step_x: f32,
    pub step_y: f32,
    pub cells: [u8; 225],
    pub black_count: i32,
    pub white_count: i32,
    pub side_to_move: i32,
    pub last_move_x: i32,
    pub last_move_y: i32,
    pub winner: i32,
    pub bg_r: u8,
    pub bg_g: u8,
    pub bg_b: u8,
    pub _pad: u8,
    pub ordered_count: i32,
    pub ordered_xy: [i32; 450],
}

impl Default for GomokuVisionFrameResult {
    fn default() -> Self {
        Self {
            locked: 0,
            board_changed: 0,
            confidence: 0.0,
            origin_x: 0.0,
            origin_y: 0.0,
            step_x: 0.0,
            step_y: 0.0,
            cells: [0u8; 225],
            black_count: 0,
            white_count: 0,
            side_to_move: 1,
            last_move_x: -1,
            last_move_y: -1,
            winner: 0,
            bg_r: 222,
            bg_g: 184,
            bg_b: 126,
            _pad: 0,
            ordered_count: 0,
            ordered_xy: [0i32; 450],
        }
    }
}

/// C-ABI result struct mirroring `GomokuBuiltinResult` in `gomoku_core.h`.
#[repr(C)]
pub struct GomokuBuiltinResult {
    pub ok: i32,
    pub best_x: i32,
    pub best_y: i32,
    pub eval_cp: i32,
    pub mate_plies: i32,
    pub winrate: f32,
    pub depth: u32,
    pub nodes: u64,
    pub pv_len: u32,
    pub pv_x: [i32; 16],
    pub pv_y: [i32; 16],
}

impl Default for GomokuBuiltinResult {
    fn default() -> Self {
        Self {
            ok: 0,
            best_x: -1,
            best_y: -1,
            eval_cp: 0,
            mate_plies: 0,
            winrate: 0.5,
            depth: 0,
            nodes: 0,
            pv_len: 0,
            pv_x: [0; 16],
            pv_y: [0; 16],
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gomoku_vision_new(
    stability_frames: i32,
    min_confidence: f32,
) -> *mut GomokuVisionCtx {
    let sf = if stability_frames <= 0 {
        2
    } else {
        stability_frames as u32
    };
    let mc = if min_confidence <= 0.0 || !min_confidence.is_finite() {
        0.40
    } else {
        min_confidence
    };
    Box::into_raw(Box::new(GomokuVisionCtx::new(sf, mc)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gomoku_vision_reset(ctx: *mut GomokuVisionCtx) {
    if !ctx.is_null() {
        unsafe { (*ctx).reset() };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gomoku_vision_free(ctx: *mut GomokuVisionCtx) {
    if !ctx.is_null() {
        unsafe {
            drop(Box::from_raw(ctx));
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gomoku_vision_process_bgra(
    ctx: *mut GomokuVisionCtx,
    bgra_ptr: *const u8,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    rule_id: i32,
    out_result: *mut GomokuVisionFrameResult,
) -> i32 {
    if ctx.is_null() || bgra_ptr.is_null() || out_result.is_null() {
        return 0;
    }
    let w = width as usize;
    let h = height as usize;
    let stride = bytes_per_row as usize;
    if w < 180 || h < 180 || stride < w.saturating_mul(4) {
        unsafe { *out_result = GomokuVisionFrameResult::default() };
        return 0;
    }
    let Some(total_bytes) = stride.checked_mul(h) else {
        unsafe { *out_result = GomokuVisionFrameResult::default() };
        return 0;
    };

    let res = catch_unwind(AssertUnwindSafe(|| {
        let data = unsafe { slice::from_raw_parts(bgra_ptr, total_bytes) };
        let view = BgraView {
            data,
            width: w,
            height: h,
            stride,
        };
        let rule = RuleSet::from_id(rule_id);
        let ctx_ref = unsafe { &mut *ctx };
        ctx_ref.process_frame(&view, rule)
    }));

    match res {
        Ok(frame_res) => {
            unsafe { *out_result = frame_res };
            1
        }
        Err(_) => {
            unsafe { *out_result = GomokuVisionFrameResult::default() };
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gomoku_builtin_search(
    cells_225: *const u8,
    side: i32,
    rule_id: i32,
    time_limit_ms: i32,
    out_result: *mut GomokuBuiltinResult,
) -> i32 {
    if cells_225.is_null() || out_result.is_null() {
        return 0;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let raw = unsafe { slice::from_raw_parts(cells_225, BOARD_CELLS) };
        let mut cells = [Stone::Empty; BOARD_CELLS];
        for i in 0..BOARD_CELLS {
            cells[i] = Stone::from_u8(raw[i]);
        }
        let side_stone = match side {
            2 => Stone::White,
            _ => Stone::Black,
        };
        let rule = RuleSet::from_id(rule_id);
        let ms = time_limit_ms.clamp(40, 15_000) as u64;

        let mut engine = BuiltinEngine::new();
        let out = engine.search(&cells, side_stone, rule, ms);
        let mut c_out = GomokuBuiltinResult {
            ok: 1,
            best_x: out.best_pos.x as i32,
            best_y: out.best_pos.y as i32,
            eval_cp: out.eval_cp,
            mate_plies: out.mate_plies,
            winrate: out.winrate,
            depth: out.depth,
            nodes: out.nodes,
            pv_len: out.pv.len().min(16) as u32,
            pv_x: [0; 16],
            pv_y: [0; 16],
        };
        for (i, &p) in out.pv.iter().take(16).enumerate() {
            c_out.pv_x[i] = p.x as i32;
            c_out.pv_y[i] = p.y as i32;
        }
        c_out
    }));

    match res {
        Ok(c_out) => {
            unsafe { *out_result = c_out };
            1
        }
        Err(_) => {
            unsafe { *out_result = GomokuBuiltinResult::default() };
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BOARD_SIZE;

    struct TestCanvas {
        width: usize,
        height: usize,
        stride: usize,
        buf: Vec<u8>, // BGRA8 with IOSurface row padding
    }

    impl TestCanvas {
        fn new(width: usize, height: usize, row_pad: usize, rgb: [u8; 3]) -> Self {
            let stride = width * 4 + row_pad;
            let buf = vec![0xAAu8; stride * height]; // fill padding with sentinel bytes
            let mut c = Self {
                width,
                height,
                stride,
                buf,
            };
            c.fill_rect(0, 0, width as i32, height as i32, rgb);
            c
        }

        fn put_px(&mut self, x: i32, y: i32, rgb: [u8; 3]) {
            if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
                return;
            }
            let idx = (y as usize) * self.stride + (x as usize) * 4;
            self.buf[idx] = rgb[2]; // B
            self.buf[idx + 1] = rgb[1]; // G
            self.buf[idx + 2] = rgb[0]; // R
            self.buf[idx + 3] = 255; // A
        }

        fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rgb: [u8; 3]) {
            for y in y0.max(0)..y1.min(self.height as i32) {
                for x in x0.max(0)..x1.min(self.width as i32) {
                    self.put_px(x, y, rgb);
                }
            }
        }

        fn draw_circle(&mut self, cx: f32, cy: f32, r: f32, rgb: [u8; 3], gloss: Option<[u8; 3]>) {
            let r2 = r * r;
            for y in ((cy - r).floor() as i32)..=((cy + r).ceil() as i32) {
                for x in ((cx - r).floor() as i32)..=((cx + r).ceil() as i32) {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    if dx * dx + dy * dy <= r2 {
                        let mut col = rgb;
                        if let Some(g) = gloss {
                            let gx = dx + r * 0.28;
                            let gy = dy + r * 0.28;
                            if gx * gx + gy * gy < (r * 0.26) * (r * 0.26) {
                                col = g;
                            }
                        }
                        self.put_px(x, y, col);
                    }
                }
            }
        }

        fn draw_gomoku_board(
            &mut self,
            ox: f32,
            oy: f32,
            step: f32,
            wood_rgb: [u8; 3],
            line_rgb: [u8; 3],
            stones: &[(usize, usize, Stone)],
        ) {
            let margin = (step * 0.72) as i32;
            let span = (step * 14.0).round() as i32;
            self.fill_rect(
                ox as i32 - margin,
                oy as i32 - margin,
                ox as i32 + span + margin,
                oy as i32 + span + margin,
                wood_rgb,
            );
            for i in 0..BOARD_SIZE {
                let gx = (ox + i as f32 * step).round() as i32;
                let gy = (oy + i as f32 * step).round() as i32;
                let x0 = ox.round() as i32;
                let y0 = oy.round() as i32;
                let x1 = (ox + 14.0 * step).round() as i32;
                let y1 = (oy + 14.0 * step).round() as i32;
                self.fill_rect(x0, gy, x1 + 1, gy + 1, line_rgb);
                self.fill_rect(gx, y0, gx + 1, y1 + 1, line_rgb);
            }
            // Star points
            for &(sx, sy) in &[(3, 3), (11, 3), (7, 7), (3, 11), (11, 11)] {
                let px = ox + sx as f32 * step;
                let py = oy + sy as f32 * step;
                self.draw_circle(px, py, (step * 0.11).max(2.0), line_rgb, None);
            }
            // Stones
            let r = step * 0.43;
            for &(x, y, st) in stones {
                let cx = ox + x as f32 * step;
                let cy = oy + y as f32 * step;
                match st {
                    Stone::Black => {
                        self.draw_circle(cx, cy, r, [22, 24, 28], Some([78, 82, 92]));
                    }
                    Stone::White => {
                        self.draw_circle(cx, cy, r + 0.8, [165, 165, 170], None);
                        self.draw_circle(cx, cy, r - 0.5, [246, 246, 249], Some([255, 255, 255]));
                    }
                    Stone::Empty => {}
                }
            }
        }
    }

    #[test]
    fn portrait_iphone_wechat_bgra_with_stride_and_pip() {
        // Realistic iPhone 16/17 portrait 590x1280 scaled ScreenCaptureKit frame + 64B IOSurface stride
        let stones = vec![
            (7, 7, Stone::Black),
            (7, 8, Stone::White),
            (8, 8, Stone::Black),
            (6, 7, Stone::White),
            (6, 6, Stone::Black),
            (9, 9, Stone::White),
            (8, 6, Stone::Black),
            (8, 7, Stone::White),
        ];

        let themes: &[(&str, [u8; 3], [u8; 3], [u8; 3])] = &[
            ("WeChat Classic Wood", [28, 36, 48], [224, 184, 120], [48, 34, 20]),
            ("Pale Bamboo Minimal", [244, 245, 248], [238, 224, 192], [95, 84, 68]),
        ];

        for &(name, app_bg, wood_rgb, line_rgb) in themes {
            let mut canvas = TestCanvas::new(590, 1280, 64, app_bg);
            // Dynamic Island + top header bar + player avatars
            canvas.fill_rect(210, 16, 380, 50, [8, 8, 10]);
            canvas.fill_rect(24, 110, 566, 210, [44, 54, 70]);
            // Bottom action buttons (悔棋 / 认输 / 求和)
            canvas.fill_rect(24, 980, 566, 1120, [44, 54, 70]);

            // Main 15x15 portrait board centered around y=350..896
            let ox = 43.0f32;
            let oy = 356.0f32;
            let step = 36.0f32;
            canvas.draw_gomoku_board(ox, oy, step, wood_rgb, line_rgb, &stones);

            // Simulated small corner PiP floating mini-board (128x128 top-right) — MUST BE IGNORED!
            canvas.draw_gomoku_board(452.0, 96.0, 8.0, [215, 178, 120], [40, 30, 18], &stones);

            let ctx = gomoku_vision_new(2, 0.40);
            assert!(!ctx.is_null());

            let mut out = GomokuVisionFrameResult::default();
            // Frame 1: locks board, pending debounce
            let ok1 = unsafe {
                gomoku_vision_process_bgra(
                    ctx,
                    canvas.buf.as_ptr(),
                    canvas.width as u32,
                    canvas.height as u32,
                    canvas.stride as u32,
                    0,
                    &mut out,
                )
            };
            assert_eq!(ok1, 1);
            assert_eq!(out.locked, 1, "Failed to lock theme {name}");
            assert!(
                (out.origin_x - ox).abs() < 2.0 && (out.origin_y - oy).abs() < 2.0,
                "Theme {name}: expected origin ({ox},{oy}), got ({},{}) — might have locked PiP!",
                out.origin_x,
                out.origin_y
            );
            assert!(
                (out.step_x - step).abs() < 0.8 && (out.step_y - step).abs() < 0.8,
                "Theme {name}: expected step {step}, got ({},{})",
                out.step_x,
                out.step_y
            );

            // Frame 2: stabilizes board & triggers board_changed = 1
            let ok2 = unsafe {
                gomoku_vision_process_bgra(
                    ctx,
                    canvas.buf.as_ptr(),
                    canvas.width as u32,
                    canvas.height as u32,
                    canvas.stride as u32,
                    0,
                    &mut out,
                )
            };
            assert_eq!(ok2, 1);
            assert_eq!(out.board_changed, 1);
            assert_eq!(out.black_count, 4, "Theme {name}: black count mismatch");
            assert_eq!(out.white_count, 4, "Theme {name}: white count mismatch");
            assert_eq!(out.side_to_move, 1); // Black's turn
            assert_eq!(out.ordered_count, 8);
            for &(x, y, st) in &stones {
                assert_eq!(
                    out.cells[y * BOARD_SIZE + x],
                    st as u8,
                    "Theme {name}: mismatch at ({x},{y})"
                );
            }

            // Now add Move 9: Black at (9, 6), feed 2 frames, verify incremental detection!
            let mut stones2 = stones.clone();
            stones2.push((9, 6, Stone::Black));
            canvas.draw_gomoku_board(ox, oy, step, wood_rgb, line_rgb, &stones2);

            for _ in 0..2 {
                unsafe {
                    gomoku_vision_process_bgra(
                        ctx,
                        canvas.buf.as_ptr(),
                        canvas.width as u32,
                        canvas.height as u32,
                        canvas.stride as u32,
                        0,
                        &mut out,
                    );
                }
            }
            assert_eq!(out.board_changed, 1);
            assert_eq!(out.last_move_x, 9);
            assert_eq!(out.last_move_y, 6);
            assert_eq!(out.black_count, 5);
            assert_eq!(out.side_to_move, 2); // White's turn

            unsafe { gomoku_vision_free(ctx) };
        }
    }

    #[test]
    fn builtin_ai_tactical_and_ffi_roundtrip() {
        // Test 1: Immediate 5-in-a-row win for Black
        let mut cells = [0u8; BOARD_CELLS];
        for x in 5..9 {
            cells[7 * BOARD_SIZE + x] = Stone::Black as u8;
        }
        cells[7 * BOARD_SIZE + 9] = Stone::White as u8;
        cells[6 * BOARD_SIZE + 6] = Stone::White as u8;
        cells[6 * BOARD_SIZE + 7] = Stone::White as u8;
        cells[6 * BOARD_SIZE + 8] = Stone::White as u8;

        let mut res = GomokuBuiltinResult::default();
        let ok = unsafe { gomoku_builtin_search(cells.as_ptr(), 1, 0, 300, &mut res) };
        assert_eq!(ok, 1);
        assert_eq!(res.ok, 1);
        assert_eq!((res.best_x, res.best_y), (4, 7));
        assert_eq!(res.mate_plies, 1);

        // Test 2: White must immediately block Black's open-ended 4
        let ok_def = unsafe { gomoku_builtin_search(cells.as_ptr(), 2, 0, 300, &mut res) };
        assert_eq!(ok_def, 1);
        assert_eq!((res.best_x, res.best_y), (4, 7));
    }
}
