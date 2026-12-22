use crate::board::{BOARD_CELLS, BOARD_SIZE, Board, Pos, Stone};

/// Locked 15x15 Gomoku board geometry in input frame pixel coordinates.
#[derive(Debug, Clone, Copy)]
pub struct BoardGeometry {
    pub origin_x: f32,
    pub origin_y: f32,
    pub step_x: f32,
    pub step_y: f32,
    pub confidence: f32,
}

impl BoardGeometry {
    #[inline]
    pub fn cell_xy(&self, pos: Pos) -> (f32, f32) {
        (
            self.origin_x + pos.x as f32 * self.step_x,
            self.origin_y + pos.y as f32 * self.step_y,
        )
    }
}

/// Borrowed view directly over an iOS CVPixelBuffer BGRA8 memory buffer (zero copy!).
pub struct BgraView<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

impl<'a> BgraView<'a> {
    #[inline]
    pub fn rgb_f32(&self, x: i32, y: i32) -> [f32; 3] {
        let cx = x.clamp(0, self.width as i32 - 1) as usize;
        let cy = y.clamp(0, self.height as i32 - 1) as usize;
        let idx = cy * self.stride + cx * 4;
        // BGRA8 byte order from Apple CVPixelBuffer (kCVPixelFormatType_32BGRA)
        let b = self.data[idx] as f32;
        let g = self.data[idx + 1] as f32;
        let r = self.data[idx + 2] as f32;
        [r, g, b]
    }

    #[inline]
    pub fn rgb_u8(&self, x: usize, y: usize) -> [u8; 3] {
        let cx = x.min(self.width.saturating_sub(1));
        let cy = y.min(self.height.saturating_sub(1));
        let idx = cy * self.stride + cx * 4;
        [self.data[idx + 2], self.data[idx + 1], self.data[idx]]
    }

    #[inline]
    pub fn luma_i32(&self, x: usize, y: usize) -> i32 {
        let idx = y * self.stride + x * 4;
        let b = self.data[idx] as i32;
        let g = self.data[idx + 1] as i32;
        let r = self.data[idx + 2] as i32;
        (77 * r + 150 * g + 29 * b) >> 8
    }
}

#[derive(Debug, Clone, Copy)]
struct CombCandidate {
    start: f32,
    pitch: f32,
    score: f32,
    hit_ratio: f32,
}

/// Pure-vision 15x15 Gomoku board detector tuned for BOTH iPhone portrait (9:19.5 WeChat/apps)
/// and landscape tablets/desktops. Ignores tiny corner PiP windows by enforcing minimum pitch ratio.
pub fn detect_board(frame: &BgraView<'_>, min_confidence: f32) -> Option<BoardGeometry> {
    if frame.width < 180 || frame.height < 180 {
        return None;
    }

    let max_side = frame.width.max(frame.height);
    let ds: usize = if max_side > 1600 {
        3
    } else if max_side > 900 {
        2
    } else {
        1
    };
    let sw = frame.width / ds;
    let sh = frame.height / ds;
    if sw < 96 || sh < 96 {
        return None;
    }

    // Box-average downsampling so 1px gridlines on odd coordinates are never skipped
    let mut luma = vec![0i16; sw * sh];
    let area = (ds * ds) as i32;
    for y in 0..sh {
        let row_off = y * sw;
        let fy0 = y * ds;
        for x in 0..sw {
            let fx0 = x * ds;
            let mut acc = 0i32;
            for dy in 0..ds {
                for dx in 0..ds {
                    acc += frame.luma_i32(fx0 + dx, fy0 + dy);
                }
            }
            luma[row_off + x] = (acc / area) as i16;
        }
    }

    let mut ridge_h = vec![0.0f32; sw * sh];
    let mut ridge_v = vec![0.0f32; sw * sh];
    compute_directional_ridges(&luma, sw, sh, &mut ridge_h, &mut ridge_v);

    let int_h = IntegralImage::build(&ridge_h, sw, sh);
    let int_v = IntegralImage::build(&ridge_v, sw, sh);
    let rois = propose_candidate_rois(&int_h, &int_v, sw, sh);

    // On iPhone portrait screens, real boards occupy >= 50% of screen width; rejecting tiny pitches
    // ensures we NEVER accidentally lock onto our own small corner PiP floating board!
    let min_board_span = (sw.min(sh) as f32) * 0.42;
    let min_pitch = (min_board_span / 14.0).max(7.0);

    let mut best_coarse: Option<(f32, f32, f32, f32, f32)> = None;

    for (rx0, ry0, rx1, ry1) in rois {
        let rw = rx1.saturating_sub(rx0);
        let rh = ry1.saturating_sub(ry0);
        if rw < 84 || rh < 84 {
            continue;
        }

        let mut px_prof = vec![0.0f32; rw];
        let inv_rh = 1.0 / rh as f32;
        for i in 0..rw {
            let x = rx0 + i;
            px_prof[i] = int_v.rect_sum(x, ry0, x + 1, ry1) * inv_rh;
        }

        let mut py_prof = vec![0.0f32; rh];
        let inv_rw = 1.0 / rw as f32;
        for j in 0..rh {
            let y = ry0 + j;
            py_prof[j] = int_h.rect_sum(rx0, y, rx1, y + 1) * inv_rw;
        }

        let max_pitch = ((rw.min(rh) as f32 - 3.0) / 14.0).min((sw.min(sh) as f32) / 14.0);
        if max_pitch < min_pitch + 0.8 {
            continue;
        }

        let cands_x = search_15_comb(&px_prof, min_pitch, max_pitch, 6);
        let cands_y = search_15_comb(&py_prof, min_pitch, max_pitch, 6);

        for cx in &cands_x {
            for cy in &cands_y {
                let ratio_diff = (cx.pitch - cy.pitch).abs() / cx.pitch.max(cy.pitch);
                if ratio_diff > 0.065 {
                    continue;
                }
                let gx0 = rx0 as f32 + cx.start;
                let gy0 = ry0 as f32 + cy.start;

                let score = verify_2d_board(
                    frame,
                    ds,
                    &int_h,
                    &int_v,
                    sw,
                    sh,
                    gx0,
                    gy0,
                    cx.pitch,
                    cy.pitch,
                    cx.hit_ratio,
                    cy.hit_ratio,
                );
                // Slight preference for larger board span (main board vs any small widget/PiP)
                let size_bonus = ((cx.pitch / max_pitch).clamp(0.4, 1.0)) * 0.06;
                let total = score + size_bonus;
                if best_coarse.map_or(true, |b| total > b.4) {
                    best_coarse = Some((gx0, gy0, cx.pitch, cy.pitch, total));
                }
            }
        }
    }

    let (cx0, cy0, cpx, cpy, coarse_conf) = best_coarse?;
    if coarse_conf < min_confidence * 0.72 {
        return None;
    }

    let scale = ds as f32;
    let approx = BoardGeometry {
        origin_x: cx0 * scale,
        origin_y: cy0 * scale,
        step_x: cpx * scale,
        step_y: cpy * scale,
        confidence: coarse_conf,
    };

    let refined = refine_full_res(frame, approx)?;
    if refined.confidence >= min_confidence {
        Some(refined)
    } else {
        None
    }
}

pub fn verify_and_track(
    frame: &BgraView<'_>,
    prev: BoardGeometry,
    min_confidence: f32,
) -> Option<BoardGeometry> {
    let refined = refine_full_res(frame, prev)?;
    let pitch_drift = ((refined.step_x - prev.step_x).abs() / prev.step_x.max(1.0))
        .max((refined.step_y - prev.step_y).abs() / prev.step_y.max(1.0));
    let origin_drift = (refined.origin_x - prev.origin_x)
        .abs()
        .max((refined.origin_y - prev.origin_y).abs());

    if refined.confidence >= min_confidence * 0.82
        && pitch_drift < 0.04
        && origin_drift < prev.step_x * 0.45
    {
        let alpha = if origin_drift > 1.5 { 0.85 } else { 0.25 };
        Some(BoardGeometry {
            origin_x: prev.origin_x * (1.0 - alpha) + refined.origin_x * alpha,
            origin_y: prev.origin_y * (1.0 - alpha) + refined.origin_y * alpha,
            step_x: prev.step_x * (1.0 - alpha) + refined.step_x * alpha,
            step_y: prev.step_y * (1.0 - alpha) + refined.step_y * alpha,
            confidence: refined.confidence,
        })
    } else {
        None
    }
}

fn refine_full_res(frame: &BgraView<'_>, approx: BoardGeometry) -> Option<BoardGeometry> {
    let span_x = (BOARD_SIZE as f32 - 1.0) * approx.step_x;
    let span_y = (BOARD_SIZE as f32 - 1.0) * approx.step_y;
    let margin_x = (approx.step_x * 0.35).ceil();
    let margin_y = (approx.step_y * 0.35).ceil();

    let x_start = (approx.origin_x - margin_x).floor().max(3.0) as usize;
    let y_start = (approx.origin_y - margin_y).floor().max(3.0) as usize;
    let x_end = (approx.origin_x + span_x + margin_x)
        .ceil()
        .min((frame.width as f32) - 4.0) as usize;
    let y_end = (approx.origin_y + span_y + margin_y)
        .ceil()
        .min((frame.height as f32) - 4.0) as usize;

    if x_end <= x_start + 50 || y_end <= y_start + 50 {
        return None;
    }

    let roi_w = x_end - x_start;
    let roi_h = y_end - y_start;
    let mut prof_x = vec![0.0f32; roi_w];
    let mut prof_y = vec![0.0f32; roi_h];

    let y_stride = (roi_h / 96).clamp(2, 6);
    let mut y_samples = 0usize;
    let mut y = y_start + 3;
    while y + 3 < y_end {
        y_samples += 1;
        for dx in 0..roi_w {
            let x = x_start + dx;
            let c = frame.luma_i32(x, y);
            let r1 = thin_line_ridge(frame.luma_i32(x - 1, y), c, frame.luma_i32(x + 1, y));
            let r2 = thin_line_ridge(frame.luma_i32(x - 2, y), c, frame.luma_i32(x + 2, y));
            let r3 = thin_line_ridge(frame.luma_i32(x - 3, y), c, frame.luma_i32(x + 3, y));
            let along = (frame.luma_i32(x, y - 2) - frame.luma_i32(x, y + 2)).abs();
            prof_x[dx] += (r1.max(r2).max(r3) as f32 - 0.45 * along as f32).clamp(0.0, 42.0);
        }
        y += y_stride;
    }
    if y_samples == 0 {
        return None;
    }
    let inv_ys = 1.0 / y_samples as f32;
    for v in &mut prof_x {
        *v *= inv_ys;
    }

    let x_stride = (roi_w / 96).clamp(2, 6);
    let mut x_samples = 0usize;
    let mut x = x_start + 3;
    while x + 3 < x_end {
        x_samples += 1;
        for dy in 0..roi_h {
            let y = y_start + dy;
            let c = frame.luma_i32(x, y);
            let r1 = thin_line_ridge(frame.luma_i32(x, y - 1), c, frame.luma_i32(x, y + 1));
            let r2 = thin_line_ridge(frame.luma_i32(x, y - 2), c, frame.luma_i32(x, y + 2));
            let r3 = thin_line_ridge(frame.luma_i32(x, y - 3), c, frame.luma_i32(x, y + 3));
            let along = (frame.luma_i32(x - 2, y) - frame.luma_i32(x + 2, y)).abs();
            prof_y[dy] += (r1.max(r2).max(r3) as f32 - 0.45 * along as f32).clamp(0.0, 42.0);
        }
        x += x_stride;
    }
    if x_samples == 0 {
        return None;
    }
    let inv_xs = 1.0 / x_samples as f32;
    for v in &mut prof_y {
        *v *= inv_xs;
    }

    let search_r_x = (approx.step_x * 0.22).clamp(3.0, 10.0) as isize;
    let search_r_y = (approx.step_y * 0.22).clamp(3.0, 10.0) as isize;

    let (ox, sx, conf_x) = fit_15_lines(
        &prof_x,
        approx.origin_x - x_start as f32,
        approx.step_x,
        search_r_x,
    )?;
    let (oy, sy, conf_y) = fit_15_lines(
        &prof_y,
        approx.origin_y - y_start as f32,
        approx.step_y,
        search_r_y,
    )?;

    let final_ox = x_start as f32 + ox;
    let final_oy = y_start as f32 + oy;

    let sq_err = (sx - sy).abs() / sx.max(sy).max(1.0);
    if sq_err > 0.06 || sx < 12.0 || sy < 12.0 {
        return None;
    }
    if final_ox < 0.0
        || final_oy < 0.0
        || final_ox + 14.0 * sx >= frame.width as f32
        || final_oy + 14.0 * sy >= frame.height as f32
    {
        return None;
    }

    let bg_score = measure_cell_center_uniformity(frame, final_ox, final_oy, sx, sy);
    let grid_score = (conf_x * conf_y).sqrt();
    let square_factor = (1.0 - sq_err * 6.0).clamp(0.5, 1.0);
    let confidence = (grid_score * 0.72 + bg_score * 0.28) * square_factor;

    Some(BoardGeometry {
        origin_x: final_ox,
        origin_y: final_oy,
        step_x: sx,
        step_y: sy,
        confidence: confidence.clamp(0.0, 0.999),
    })
}

/// Adaptive multi-ring black & white stone classifier (resists 3D glare, shadows, red last-move dots).
pub fn classify_stones(frame: &BgraView<'_>, geom: &BoardGeometry) -> (Board, [u8; 3]) {
    let (bg_rgb, bg_luma, bg_chroma) = estimate_board_background(frame, geom);
    let mut cells = [Stone::Empty; BOARD_CELLS];
    let step = 0.5 * (geom.step_x + geom.step_y);
    let body_radii = [0.17 * step, 0.25 * step, 0.33 * step];
    let rim_inner_r = 0.34 * step;
    let rim_outer_r = 0.50 * step;

    let mut trig12 = [(0.0f32, 0.0f32); 12];
    for (i, slot) in trig12.iter_mut().enumerate() {
        let a = (i as f32) * (std::f32::consts::TAU / 12.0) + 0.13;
        *slot = (a.cos(), a.sin());
    }

    for y in 0..BOARD_SIZE {
        for x in 0..BOARD_SIZE {
            let pos = Pos::new(x, y);
            let (cx, cy) = geom.cell_xy(pos);

            let mut lumas = Vec::with_capacity(36);
            let mut rs = Vec::with_capacity(36);
            let mut gs = Vec::with_capacity(36);
            let mut bs = Vec::with_capacity(36);

            for &rad in &body_radii {
                for &(ca, sa) in &trig12 {
                    let rgb = frame.rgb_f32((cx + ca * rad).round() as i32, (cy + sa * rad).round() as i32);
                    if is_vivid_ui_marker(rgb, bg_rgb) {
                        continue;
                    }
                    lumas.push(0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]);
                    rs.push(rgb[0]);
                    gs.push(rgb[1]);
                    bs.push(rgb[2]);
                }
            }

            if lumas.len() < 8 {
                lumas.clear();
                rs.clear();
                gs.clear();
                bs.clear();
                for &rad in &body_radii {
                    for &(ca, sa) in &trig12 {
                        let rgb = frame.rgb_f32((cx + ca * rad).round() as i32, (cy + sa * rad).round() as i32);
                        lumas.push(0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]);
                        rs.push(rgb[0]);
                        gs.push(rgb[1]);
                        bs.push(rgb[2]);
                    }
                }
            }

            let body_l = trimmed_mean(&mut lumas);
            let body_r = trimmed_mean(&mut rs);
            let body_g = trimmed_mean(&mut gs);
            let body_b = trimmed_mean(&mut bs);
            let body_chroma = body_r.max(body_g).max(body_b) - body_r.min(body_g).min(body_b);

            let dr = body_r - bg_rgb[0];
            let dg = body_g - bg_rgb[1];
            let db = body_b - bg_rgb[2];
            let color_dist = (dr * dr + dg * dg + db * db).sqrt();
            let delta_l = body_l - bg_luma;

            let mut rim_diffs = [0.0f32; 12];
            for (i, &(ca, sa)) in trig12.iter().enumerate() {
                let in_rgb = frame.rgb_f32(
                    (cx + ca * rim_inner_r).round() as i32,
                    (cy + sa * rim_inner_r).round() as i32,
                );
                let out_rgb = frame.rgb_f32(
                    (cx + ca * rim_outer_r).round() as i32,
                    (cy + sa * rim_outer_r).round() as i32,
                );
                let in_l = 0.299 * in_rgb[0] + 0.587 * in_rgb[1] + 0.114 * in_rgb[2];
                let out_l = 0.299 * out_rgb[0] + 0.587 * out_rgb[1] + 0.114 * out_rgb[2];
                rim_diffs[i] = (in_l - out_l).abs();
            }
            rim_diffs.sort_by(|a, b| a.total_cmp(b));
            let rim_contrast = rim_diffs[6];
            let iqr_l = if lumas.len() >= 4 {
                lumas[lumas.len() * 3 / 4] - lumas[lumas.len() / 4]
            } else {
                0.0
            };

            let is_neutral = body_chroma <= 54.0;
            let black_score = if is_neutral && body_l < 105.0 {
                let darkness = ((96.0 - body_l) / 72.0).clamp(0.0, 1.0);
                let rel_dark = if bg_luma > 95.0 {
                    ((-delta_l - 22.0) / 55.0).clamp(0.0, 1.0)
                } else {
                    ((-delta_l - 8.0) / 30.0).clamp(0.0, 1.0)
                        * ((rim_contrast / 12.0).clamp(0.35, 1.0))
                };
                let dist_term = ((color_dist - 16.0) / 45.0).clamp(0.0, 1.0);
                darkness * 0.40 + rel_dark * 0.40 + dist_term * 0.20
            } else {
                0.0
            };

            let white_score = if is_neutral && body_l > 165.0 {
                let brightness = ((body_l - 162.0) / 75.0).clamp(0.0, 1.0);
                let rel_bright = if bg_luma < 185.0 {
                    ((delta_l - 18.0) / 50.0).clamp(0.0, 1.0)
                } else {
                    let chroma_drop = ((bg_chroma - body_chroma) / 25.0).clamp(0.0, 1.0);
                    let rim_term = ((rim_contrast - 4.0) / 18.0).clamp(0.0, 1.0);
                    let l_bump = ((delta_l - 4.0) / 22.0).clamp(0.0, 1.0);
                    chroma_drop * 0.35 + rim_term * 0.45 + l_bump * 0.20
                };
                let dist_term = ((color_dist - 14.0) / 45.0).clamp(0.0, 1.0);
                brightness * 0.40 + rel_bright * 0.40 + dist_term * 0.20
            } else {
                0.0
            };

            let boost = if rim_contrast > 14.0 && iqr_l < 65.0 {
                0.08
            } else {
                0.0
            };
            let b_sc = (black_score + if black_score > 0.25 { boost } else { 0.0 }).min(1.0);
            let w_sc = (white_score + if white_score > 0.25 { boost } else { 0.0 }).min(1.0);

            cells[pos.index()] = if b_sc >= 0.48 && b_sc > w_sc {
                Stone::Black
            } else if w_sc >= 0.48 && w_sc > b_sc {
                Stone::White
            } else {
                Stone::Empty
            };
        }
    }

    (
        Board::from_cells(cells),
        [
            bg_rgb[0].round().clamp(0.0, 255.0) as u8,
            bg_rgb[1].round().clamp(0.0, 255.0) as u8,
            bg_rgb[2].round().clamp(0.0, 255.0) as u8,
        ],
    )
}

#[inline]
fn thin_line_ridge(left: i32, center: i32, right: i32) -> i32 {
    let dl = left - center;
    let dr = right - center;
    if (dl > 0 && dr > 0) || (dl < 0 && dr < 0) {
        dl.abs().min(dr.abs())
    } else {
        0
    }
}

fn compute_directional_ridges(
    luma: &[i16],
    w: usize,
    h: usize,
    ridge_h: &mut [f32],
    ridge_v: &mut [f32],
) {
    for y in 2..h.saturating_sub(2) {
        let row = y * w;
        let rm1 = (y - 1) * w;
        let rp1 = (y + 1) * w;
        let rm2 = (y - 2) * w;
        let rp2 = (y + 2) * w;
        for x in 2..w.saturating_sub(2) {
            let c = luma[row + x] as i32;
            let rh1 = thin_line_ridge(luma[rm1 + x] as i32, c, luma[rp1 + x] as i32);
            let rh2 = thin_line_ridge(luma[rm2 + x] as i32, c, luma[rp2 + x] as i32);
            let ah = (luma[row + x - 2] as i32 - luma[row + x + 2] as i32).abs();
            ridge_h[row + x] = (rh1.max(rh2) as f32 - 0.45 * ah as f32).clamp(0.0, 42.0);

            let rv1 = thin_line_ridge(luma[row + x - 1] as i32, c, luma[row + x + 1] as i32);
            let rv2 = thin_line_ridge(luma[row + x - 2] as i32, c, luma[row + x + 2] as i32);
            let av = (luma[rm2 + x] as i32 - luma[rp2 + x] as i32).abs();
            ridge_v[row + x] = (rv1.max(rv2) as f32 - 0.45 * av as f32).clamp(0.0, 42.0);
        }
    }
}

struct IntegralImage {
    w: usize,
    data: Vec<f32>,
}

impl IntegralImage {
    fn build(src: &[f32], w: usize, h: usize) -> Self {
        let stride = w + 1;
        let mut data = vec![0.0f32; stride * (h + 1)];
        for y in 0..h {
            let mut row_sum = 0.0f32;
            let srow = y * w;
            let drow = (y + 1) * stride;
            let prow = y * stride;
            for x in 0..w {
                row_sum += src[srow + x];
                data[drow + x + 1] = data[prow + x + 1] + row_sum;
            }
        }
        Self { w: stride, data }
    }

    #[inline]
    fn rect_sum(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
        let s = self.w;
        self.data[y1 * s + x1] - self.data[y0 * s + x1] - self.data[y1 * s + x0]
            + self.data[y0 * s + x0]
    }
}

fn propose_candidate_rois(
    int_h: &IntegralImage,
    int_v: &IntegralImage,
    sw: usize,
    sh: usize,
) -> Vec<(usize, usize, usize, usize)> {
    let mut rois = vec![(0, 0, sw, sh)];

    // Portrait iPhone bands (WeChat Mini Programs / vertical mobile games!)
    if sh > sw * 5 / 4 {
        rois.push((0, sh / 8, sw, sh * 7 / 8));
        rois.push((0, sh / 6, sw, sh * 5 / 6));
        rois.push((0, 0, sw, sh * 2 / 3));
        rois.push((0, sh / 3, sw, sh));
    } else if sw > sh * 5 / 4 {
        // Landscape iPad / desktop bands
        rois.push((0, 0, sw * 2 / 3, sh));
        rois.push((sw / 3, 0, sw, sh));
        rois.push((sw / 6, 0, sw * 5 / 6, sh));
    }

    // Tile grid-energy connected components
    let tile = (sw.min(sh) / 14).clamp(16, 36);
    let tx_cnt = sw / tile;
    let ty_cnt = sh / tile;
    if tx_cnt >= 4 && ty_cnt >= 4 {
        let mut scores = vec![0.0f32; tx_cnt * ty_cnt];
        let area = (tile * tile) as f32;
        for ty in 0..ty_cnt {
            for tx in 0..tx_cnt {
                let x0 = tx * tile;
                let y0 = ty * tile;
                let eh = int_h.rect_sum(x0, y0, x0 + tile, y0 + tile) / area;
                let ev = int_v.rect_sum(x0, y0, x0 + tile, y0 + tile) / area;
                scores[ty * tx_cnt + tx] = eh.min(ev);
            }
        }
        let mut sorted = scores.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        for &pct in &[0.14f32, 0.28] {
            let thr = sorted[((sorted.len() as f32 * pct) as usize).min(sorted.len() - 1)].max(0.45);
            let mut vis = vec![false; tx_cnt * ty_cnt];
            for sy in 0..ty_cnt {
                for sx in 0..tx_cnt {
                    let st = sy * tx_cnt + sx;
                    if vis[st] || scores[st] < thr {
                        continue;
                    }
                    let mut stack = vec![(sx, sy)];
                    vis[st] = true;
                    let (mut min_x, mut max_x, mut min_y, mut max_y) = (sx, sx, sy, sy);
                    let mut cnt = 0usize;
                    while let Some((cx, cy)) = stack.pop() {
                        cnt += 1;
                        min_x = min_x.min(cx);
                        max_x = max_x.max(cx);
                        min_y = min_y.min(cy);
                        max_y = max_y.max(cy);
                        for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                            let nx = cx as isize + dx;
                            let ny = cy as isize + dy;
                            if nx >= 0 && ny >= 0 && (nx as usize) < tx_cnt && (ny as usize) < ty_cnt {
                                let ni = ny as usize * tx_cnt + nx as usize;
                                if !vis[ni] && scores[ni] >= thr {
                                    vis[ni] = true;
                                    stack.push((nx as usize, ny as usize));
                                }
                            }
                        }
                    }
                    if cnt >= 4 {
                        let pad = tile;
                        rois.push((
                            (min_x * tile).saturating_sub(pad),
                            (min_y * tile).saturating_sub(pad),
                            ((max_x + 1) * tile + pad).min(sw),
                            ((max_y + 1) * tile + pad).min(sh),
                        ));
                    }
                }
            }
        }
    }

    let mut dedup: Vec<(usize, usize, usize, usize)> = Vec::new();
    for r in rois {
        let dup = dedup.iter().any(|o| {
            r.0.abs_diff(o.0) < 16
                && r.1.abs_diff(o.1) < 16
                && r.2.abs_diff(o.2) < 16
                && r.3.abs_diff(o.3) < 16
        });
        if !dup {
            dedup.push(r);
        }
    }
    dedup.truncate(12);
    dedup
}

fn search_15_comb(
    raw_prof: &[f32],
    min_pitch: f32,
    max_pitch: f32,
    top_k: usize,
) -> Vec<CombCandidate> {
    let n = raw_prof.len();
    if n < 80 {
        return Vec::new();
    }

    let mut prof = vec![0.0f32; n];
    for i in 0..n {
        let lo = i.saturating_sub(5);
        let hi = (i + 6).min(n);
        let mean: f32 = raw_prof[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        prof[i] = (raw_prof[i] - mean * 0.65).max(0.0);
    }

    let mut peak3 = vec![0.0f32; n];
    for i in 0..n {
        let l = if i > 0 { prof[i - 1] } else { 0.0 };
        let r = if i + 1 < n { prof[i + 1] } else { 0.0 };
        peak3[i] = l.max(prof[i]).max(r);
    }

    let mut all_best = Vec::new();
    let pitch_steps = ((max_pitch - min_pitch) * 2.0).ceil().max(1.0) as usize;
    for pi in 0..=pitch_steps {
        let p = min_pitch + pi as f32 * 0.5;
        if p > max_pitch {
            break;
        }
        let max_start = (n as f32 - 2.0 - 14.0 * p).floor() as isize;
        if max_start < 1 {
            continue;
        }
        let mut best_for_p = CombCandidate {
            start: 0.0,
            pitch: p,
            score: 0.0,
            hit_ratio: 0.0,
        };
        let step_s = if max_start > 260 { 2 } else { 1 };
        let mut si = 1usize;
        while si <= max_start as usize {
            let (sc, hr) = eval_comb_15(&prof, &peak3, si as f32, p);
            if sc > best_for_p.score {
                best_for_p = CombCandidate {
                    start: si as f32,
                    pitch: p,
                    score: sc,
                    hit_ratio: hr,
                };
            }
            si += step_s;
        }

        if best_for_p.score > 1.2 && best_for_p.hit_ratio >= 0.65 {
            let bs = best_for_p.start;
            let bp = best_for_p.pitch;
            for dp in -2isize..=2 {
                let fp = bp + dp as f32 * 0.15;
                if fp < min_pitch || fp > max_pitch {
                    continue;
                }
                for ds in -4isize..=4 {
                    let fs = bs + ds as f32 * 0.5;
                    if fs < 1.0 || fs + 14.0 * fp >= (n - 1) as f32 {
                        continue;
                    }
                    let (sc, hr) = eval_comb_15(&prof, &peak3, fs, fp);
                    if sc > best_for_p.score {
                        best_for_p = CombCandidate {
                            start: fs,
                            pitch: fp,
                            score: sc,
                            hit_ratio: hr,
                        };
                    }
                }
            }
            all_best.push(best_for_p);
        }
    }

    all_best.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<CombCandidate> = Vec::with_capacity(top_k);
    for c in all_best {
        let dup = kept
            .iter()
            .any(|k| (k.pitch - c.pitch).abs() < 1.2 && (k.start - c.start).abs() < c.pitch * 0.6);
        if !dup {
            kept.push(c);
            if kept.len() >= top_k {
                break;
            }
        }
    }
    kept
}

#[inline]
fn eval_comb_15(prof: &[f32], peak3: &[f32], start: f32, pitch: f32) -> (f32, f32) {
    let n = prof.len();
    let mut on_vals = [0.0f32; BOARD_SIZE];
    let mut on_sum = 0.0f32;
    let mut mid_sum = 0.0f32;
    for k in 0..BOARD_SIZE {
        let idx = (start + k as f32 * pitch).round() as usize;
        if idx >= n {
            return (0.0, 0.0);
        }
        let v = peak3[idx];
        on_vals[k] = v;
        on_sum += v;
        if k + 1 < BOARD_SIZE {
            let mid = (start + (k as f32 + 0.5) * pitch).round() as usize;
            if mid < n {
                mid_sum += prof[mid];
            }
        }
    }
    let mean_on = on_sum / BOARD_SIZE as f32;
    let mean_mid = mid_sum / (BOARD_SIZE - 1) as f32;
    if mean_on <= mean_mid * 1.35 + 0.4 {
        return (0.0, 0.0);
    }
    let thresh = (mean_mid * 1.45 + mean_on * 0.25).max(0.55);
    let cap = mean_on * 1.8 + 1.0;
    let mut hits = 0usize;
    let mut capped = 0.0f32;
    for &v in &on_vals {
        if v >= thresh {
            hits += 1;
        }
        capped += v.min(cap);
    }
    let hr = hits as f32 / BOARD_SIZE as f32;

    let mut out_pen = 0.0f32;
    let lo = (start - pitch).round() as isize;
    if lo >= 0 && (lo as usize) < n {
        out_pen += peak3[lo as usize] * 0.25;
    }
    let hi = (start + 15.0 * pitch).round() as isize;
    if hi >= 0 && (hi as usize) < n {
        out_pen += peak3[hi as usize] * 0.25;
    }

    let score = (capped / BOARD_SIZE as f32 - mean_mid * 1.35 - out_pen) * hr * hr;
    (score.max(0.0), hr)
}

#[allow(clippy::too_many_arguments)]
fn verify_2d_board(
    frame: &BgraView<'_>,
    ds: usize,
    int_h: &IntegralImage,
    int_v: &IntegralImage,
    sw: usize,
    sh: usize,
    gx0: f32,
    gy0: f32,
    px: f32,
    py: f32,
    hit_x: f32,
    hit_y: f32,
) -> f32 {
    let x0 = (gx0.floor() as isize).clamp(1, sw as isize - 2) as usize;
    let y0 = (gy0.floor() as isize).clamp(1, sh as isize - 2) as usize;
    let x1 = ((gx0 + 14.0 * px).ceil() as isize).clamp(x0 as isize + 1, sw as isize - 1) as usize;
    let y1 = ((gy0 + 14.0 * py).ceil() as isize).clamp(y0 as isize + 1, sh as isize - 1) as usize;
    let bw = (x1 - x0) as f32;
    let bh = (y1 - y0) as f32;

    let (mut on_v, mut mid_v, mut v_hits) = (0.0f32, 0.0f32, 0usize);
    for k in 0..BOARD_SIZE {
        let cx = (gx0 + k as f32 * px).round() as isize;
        let lx = (cx - 1).clamp(0, sw as isize - 1) as usize;
        let rx = (cx + 2).clamp((lx + 1) as isize, sw as isize) as usize;
        let e = int_v.rect_sum(lx, y0, rx, y1) / (bh * (rx - lx) as f32);
        on_v += e;
        if e > 1.2 {
            v_hits += 1;
        }
        if k + 1 < BOARD_SIZE {
            let mx = (gx0 + (k as f32 + 0.5) * px).round() as isize;
            let mlx = mx.clamp(0, sw as isize - 2) as usize;
            mid_v += int_v.rect_sum(mlx, y0, mlx + 1, y1) / bh;
        }
    }

    let (mut on_h, mut mid_h, mut h_hits) = (0.0f32, 0.0f32, 0usize);
    for k in 0..BOARD_SIZE {
        let cy = (gy0 + k as f32 * py).round() as isize;
        let ty = (cy - 1).clamp(0, sh as isize - 1) as usize;
        let by = (cy + 2).clamp((ty + 1) as isize, sh as isize) as usize;
        let e = int_h.rect_sum(x0, ty, x1, by) / (bw * (by - ty) as f32);
        on_h += e;
        if e > 1.2 {
            h_hits += 1;
        }
        if k + 1 < BOARD_SIZE {
            let my = (gy0 + (k as f32 + 0.5) * py).round() as isize;
            let mty = my.clamp(0, sh as isize - 2) as usize;
            mid_h += int_h.rect_sum(x0, mty, x1, mty + 1) / bw;
        }
    }

    let avg_on_v = on_v / BOARD_SIZE as f32;
    let avg_mid_v = mid_v / (BOARD_SIZE - 1) as f32;
    let avg_on_h = on_h / BOARD_SIZE as f32;
    let avg_mid_h = mid_h / (BOARD_SIZE - 1) as f32;

    let cv = ((avg_on_v - avg_mid_v) / (avg_on_v + avg_mid_v + 1.2)).clamp(0.0, 1.0);
    let ch = ((avg_on_h - avg_mid_h) / (avg_on_h + avg_mid_h + 1.2)).clamp(0.0, 1.0);
    let sup = ((v_hits as f32 / 15.0) * (h_hits as f32 / 15.0) * hit_x * hit_y).powf(0.25);

    let sc = ds as f32;
    let bg = measure_cell_center_uniformity(frame, gx0 * sc, gy0 * sc, px * sc, py * sc);
    let sq = (1.0 - ((px - py).abs() / px.max(py)) * 4.0).clamp(0.4, 1.0);
    ((cv * ch).sqrt() * 0.55 + sup * 0.20 + bg * 0.25) * sq
}

fn fit_15_lines(
    prof: &[f32],
    approx_origin: f32,
    approx_step: f32,
    search_r: isize,
) -> Option<(f32, f32, f32)> {
    let n = prof.len() as isize;
    let mut peaks = Vec::with_capacity(BOARD_SIZE);
    let (mut vsum, mut vcnt) = (0.0f32, 0usize);

    for k in 0..BOARD_SIZE {
        let pred = (approx_origin + k as f32 * approx_step).round() as isize;
        let lo = (pred - search_r).max(1);
        let hi = (pred + search_r).min(n - 2);
        if lo > hi {
            continue;
        }
        let mut bi = lo;
        let mut bv = -1.0f32;
        for i in lo..=hi {
            if prof[i as usize] > bv {
                bv = prof[i as usize];
                bi = i;
            }
        }
        let (mut ws, mut ps) = (0.0f32, 0.0f32);
        for d in -1isize..=1 {
            let idx = (bi + d).clamp(0, n - 1) as usize;
            let w = prof[idx].max(0.0);
            ws += w;
            ps += w * idx as f32;
        }
        let sub = if ws > 1e-4 { ps / ws } else { bi as f32 };
        peaks.push((k as f32, sub, bv));
        if k + 1 < BOARD_SIZE {
            let mid = (approx_origin + (k as f32 + 0.5) * approx_step).round() as isize;
            if mid >= 1 && mid < n - 1 {
                vsum += prof[mid as usize];
                vcnt += 1;
            }
        }
    }
    if peaks.len() < 11 {
        return None;
    }

    let (mut o, mut s) = weighted_linear_fit(&peaks)?;
    let mut res: Vec<(usize, f32)> = peaks
        .iter()
        .enumerate()
        .map(|(i, &(k, p, _))| (i, (p - (o + k * s)).abs()))
        .collect();
    res.sort_by(|a, b| a.1.total_cmp(&b.1));
    let keep = res.len().saturating_sub(3).max(10);
    let inliers: Vec<(f32, f32, f32)> = res[..keep].iter().map(|&(i, _)| peaks[i]).collect();
    if let Some((o2, s2)) = weighted_linear_fit(&inliers) {
        o = o2;
        s = s2;
    }

    let avg_v = if vcnt > 0 { vsum / vcnt as f32 } else { 0.5 };
    let mut strengths: Vec<f32> = peaks.iter().map(|p| p.2).collect();
    strengths.sort_by(|a, b| a.total_cmp(b));
    let med = strengths[strengths.len() / 2];
    let p25 = strengths[strengths.len() / 4];

    let c_ratio = ((med - avg_v) / (med + avg_v + 1.5)).clamp(0.0, 1.0);
    let sig = ((p25 - avg_v * 0.9) / 8.0).clamp(0.0, 1.0);
    let err = inliers
        .iter()
        .map(|&(k, p, _)| (p - (o + k * s)).abs())
        .sum::<f32>()
        / inliers.len() as f32;
    let prec = (1.0 - err / 2.8).clamp(0.0, 1.0);
    Some((o, s, (c_ratio * 0.45 + sig * 0.30 + prec * 0.25).clamp(0.0, 1.0)))
}

fn weighted_linear_fit(pts: &[(f32, f32, f32)]) -> Option<(f32, f32)> {
    let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
    for &(x, y, w_raw) in pts {
        let w = w_raw.max(0.25) as f64;
        let x = x as f64;
        let y = y as f64;
        sw += w;
        sx += w * x;
        sy += w * y;
        sxx += w * x * x;
        sxy += w * x * y;
    }
    let denom = sw * sxx - sx * sx;
    if denom.abs() < 1e-6 {
        return None;
    }
    let slope = (sw * sxy - sx * sy) / denom;
    let intercept = (sy - slope * sx) / sw;
    Some((intercept as f32, slope as f32))
}

fn measure_cell_center_uniformity(
    frame: &BgraView<'_>,
    ox: f32,
    oy: f32,
    sx: f32,
    sy: f32,
) -> f32 {
    let mut rs = Vec::with_capacity(196);
    let mut gs = Vec::with_capacity(196);
    let mut bs = Vec::with_capacity(196);
    for r in 0..(BOARD_SIZE - 1) {
        let cy = (oy + (r as f32 + 0.5) * sy).round() as i32;
        if cy < 0 || cy >= frame.height as i32 {
            continue;
        }
        for c in 0..(BOARD_SIZE - 1) {
            let cx = (ox + (c as f32 + 0.5) * sx).round() as i32;
            if cx < 0 || cx >= frame.width as i32 {
                continue;
            }
            let px = frame.rgb_u8(cx as usize, cy as usize);
            rs.push(px[0]);
            gs.push(px[1]);
            bs.push(px[2]);
        }
    }
    if rs.len() < 100 {
        return 0.0;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let lo = rs.len() / 5;
    let hi = rs.len() * 4 / 5;
    let spread = (rs[hi] - rs[lo]) as f32 + (gs[hi] - gs[lo]) as f32 + (bs[hi] - bs[lo]) as f32;
    (1.0 - spread / 160.0).clamp(0.0, 1.0)
}

fn estimate_board_background(frame: &BgraView<'_>, geom: &BoardGeometry) -> ([f32; 3], f32, f32) {
    let mut rs = Vec::with_capacity(196);
    let mut gs = Vec::with_capacity(196);
    let mut bs = Vec::with_capacity(196);
    for r in 0..(BOARD_SIZE - 1) {
        let cy = (geom.origin_y + (r as f32 + 0.5) * geom.step_y).round() as i32;
        for c in 0..(BOARD_SIZE - 1) {
            let cx = (geom.origin_x + (c as f32 + 0.5) * geom.step_x).round() as i32;
            let rgb = frame.rgb_f32(cx, cy);
            rs.push(rgb[0]);
            gs.push(rgb[1]);
            bs.push(rgb[2]);
        }
    }
    let mr = median_f32(&mut rs);
    let mg = median_f32(&mut gs);
    let mb = median_f32(&mut bs);
    let luma = 0.299 * mr + 0.587 * mg + 0.114 * mb;
    let chroma = mr.max(mg).max(mb) - mr.min(mg).min(mb);
    ([mr, mg, mb], luma, chroma)
}

#[inline]
fn is_vivid_ui_marker(rgb: [f32; 3], bg: [f32; 3]) -> bool {
    let chroma = rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]);
    if chroma < 72.0 {
        return false;
    }
    let dr = rgb[0] - bg[0];
    let dg = rgb[1] - bg[1];
    let db = rgb[2] - bg[2];
    (dr * dr + dg * dg + db * db).sqrt() > 68.0
}

fn trimmed_mean(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    let lo = n / 4;
    let hi = (n * 3 / 4).max(lo + 1).min(n);
    vals[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
}

fn median_f32(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 128.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    vals[vals.len() / 2]
}
