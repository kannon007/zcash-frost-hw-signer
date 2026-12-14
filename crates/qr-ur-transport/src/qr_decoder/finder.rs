//! QR Code finder pattern (`1:1:3:1:1`) and alignment pattern (`1:1:1:1:1`) detection.
//!
//! Runs directly on the packed 1-bit [`BitImage`] with fixed-cap candidate buffers
//! (< 2 KB working memory).

use alloc::vec::Vec;

use crate::error::QrDecodeError;
use crate::math::{abs_f32, round_to_i32, sqrt_f32};
use crate::qr_decoder::binarize::BitImage;

/// Maximum clustered finder candidates retained per frame (bounds RAM strictly).
const MAX_CANDIDATES: usize = 32;

/// A detected QR finder pattern center with estimated module pitch.
#[derive(Debug, Clone, Copy)]
pub struct FinderCenter {
    /// Sub-pixel X coordinate of finder center.
    pub x: f32,
    /// Sub-pixel Y coordinate of finder center.
    pub y: f32,
    /// Estimated pixel width of one QR module at this finder.
    pub module_size: f32,
    /// Number of horizontal scanline confirmations merged into this cluster.
    pub count: u32,
}

/// Oriented triplet of QR finder patterns (`Top-Left`, `Top-Right`, `Bottom-Left`).
#[derive(Debug, Clone, Copy)]
pub struct FinderTriplet {
    /// Top-left finder pattern center `(module 3.5, 3.5)`.
    pub top_left: FinderCenter,
    /// Top-right finder pattern center `(module N - 3.5, 3.5)`.
    pub top_right: FinderCenter,
    /// Bottom-left finder pattern center `(module 3.5, N - 3.5)`.
    pub bottom_left: FinderCenter,
}

impl FinderTriplet {
    /// Average estimated module size across the three finder patterns.
    #[inline]
    #[must_use]
    pub fn avg_module_size(&self) -> f32 {
        (self.top_left.module_size + self.top_right.module_size + self.bottom_left.module_size)
            / 3.0
    }

    /// Estimate the QR version (`1..=40`) from finder-to-finder distances and module pitch.
    #[must_use]
    pub fn estimate_version(&self) -> u8 {
        let d_top = dist(self.top_left, self.top_right);
        let d_left = dist(self.top_left, self.bottom_left);
        let mod_size = self.avg_module_size().max(0.5);
        let avg_span = 0.5 * (d_top + d_left);
        let est_dim = (avg_span / mod_size) + 7.0;
        let est_ver = round_to_i32((est_dim - 17.0) * 0.25);
        est_ver.clamp(1, 40) as u8
    }
}

/// Detect all valid finder pattern clusters and return up to `max_triplets` best-scoring
/// oriented `(TL, TR, BL)` finder triplets.
pub fn find_finder_triplets(img: &BitImage) -> Result<Vec<FinderTriplet>, QrDecodeError> {
    let mut candidates: Vec<FinderCenter> = Vec::with_capacity(MAX_CANDIDATES);
    let w = img.width();
    let h = img.height();

    // Scan every row for 320x240 images so even small 2px/module QR symbols are caught reliably.
    let row_step = if h > 320 { 2 } else { 1 };

    let mut y = 0usize;
    while y < h {
        let mut counts = [0u32; 5];
        let mut state = 0usize; // 0=D, 1=L, 2=D(3x), 3=L, 4=D

        for x in 0..w {
            if img.is_dark(x, y) {
                if (state & 1) == 1 {
                    state += 1;
                }
                counts[state] += 1;
            } else if (state & 1) == 0 {
                if state == 4 {
                    if check_finder_ratio(&counts) {
                        try_confirm_candidate(img, &counts, x, y, &mut candidates);
                        state = 3;
                        counts[0] = counts[2];
                        counts[1] = counts[3];
                        counts[2] = counts[4];
                        counts[3] = 1;
                        counts[4] = 0;
                    } else {
                        counts[0] = counts[2];
                        counts[1] = counts[3];
                        counts[2] = counts[4];
                        counts[3] = 1;
                        counts[4] = 0;
                        state = 3;
                    }
                } else {
                    state += 1;
                    counts[state] += 1;
                }
            } else {
                counts[state] += 1;
            }
        }
        if state == 4 && check_finder_ratio(&counts) {
            try_confirm_candidate(img, &counts, w, y, &mut candidates);
        }
        y += row_step;
    }

    if candidates.len() < 3 {
        return Err(QrDecodeError::FindersNotFound);
    }

    // Sort candidates by confirmation count descending and retain top 12.
    candidates.sort_by(|a, b| b.count.cmp(&a.count));
    if candidates.len() > 12 {
        candidates.truncate(12);
    }

    // Score all candidate triples for right-angle & module-size consistency.
    let mut scored: Vec<(f32, FinderTriplet)> = Vec::new();
    let n = candidates.len();
    for i in 0..n {
        for j in (i + 1)..n {
            for k in (j + 1)..n {
                if let Some((score, triplet)) =
                    evaluate_triplet(candidates[i], candidates[j], candidates[k])
                {
                    scored.push((score, triplet));
                }
            }
        }
    }

    if scored.is_empty() {
        return Err(QrDecodeError::FindersNotFound);
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(scored.into_iter().take(4).map(|(_, t)| t).collect())
}

/// Locate up to 4 candidate bottom-right alignment pattern centers `(N - 6.5, N - 6.5)`
/// sorted by distance from the parallelogram prediction (closest first).
///
/// Crucially, the outer dark ring of an alignment pattern can merge with adjacent dark
/// data modules, so only the isolated inner `light:dark:light` (`1:1:1`) core is ratio-checked
/// while requiring dark flanking borders (`>= 1` pixel) on both sides.
pub fn find_alignment_candidates(
    img: &BitImage,
    triplet: &FinderTriplet,
    version: u8,
) -> Vec<(f32, f32)> {
    if version < 2 {
        return Vec::new();
    }
    let dim = (version as usize) * 4 + 17;
    let span = (dim - 7) as f32;
    let ratio = (dim - 10) as f32 / span;

    let tl = triplet.top_left;
    let tr = triplet.top_right;
    let bl = triplet.bottom_left;

    // Predicted parallelogram coordinate for module (N - 6.5, N - 6.5).
    let est_x = tl.x + ratio * ((tr.x - tl.x) + (bl.x - tl.x));
    let est_y = tl.y + ratio * ((tr.y - tl.y) + (bl.y - tl.y));
    let mod_size = triplet.avg_module_size().max(1.0);

    let radius = round_to_i32((mod_size * 7.5).max(18.0));
    let cx_i = round_to_i32(est_x);
    let cy_i = round_to_i32(est_y);

    let x_min_i = cx_i.saturating_sub(radius).max(1);
    let x_max_i = cx_i.saturating_add(radius).min(img.width() as i32 - 2);
    let y_min_i = cy_i.saturating_sub(radius).max(1);
    let y_max_i = cy_i.saturating_add(radius).min(img.height() as i32 - 2);
    if x_min_i >= x_max_i || y_min_i >= y_max_i {
        return Vec::new();
    }
    let x_min = x_min_i as usize;
    let x_max = x_max_i as usize;
    let y_min = y_min_i as usize;
    let y_max = y_max_i as usize;

    let mut clusters: Vec<(f32, f32, u32)> = Vec::new(); // (x, y, count)

    for y in y_min..=y_max {
        // Scan for D - L - D - L - D where inner L-D-L matches 1:1:1 and outer Ds >= 1.
        let mut counts = [0u32; 5];
        let mut state = 0usize;
        for x in x_min..=x_max {
            if img.is_dark(x, y) {
                if (state & 1) == 1 {
                    state += 1;
                }
                counts[state] += 1;
            } else if (state & 1) == 0 {
                if state == 4 {
                    if check_alignment_inner_ratio(&counts, mod_size) {
                        let hx = center_from_end(&counts, x);
                        if let Some((ax, ay)) = confirm_alignment_vertical(img, hx, y, mod_size) {
                            merge_alignment_cluster(&mut clusters, ax, ay, mod_size);
                        }
                    }
                    counts[0] = counts[2];
                    counts[1] = counts[3];
                    counts[2] = counts[4];
                    counts[3] = 1;
                    counts[4] = 0;
                    state = 3;
                } else {
                    state += 1;
                    counts[state] += 1;
                }
            } else {
                counts[state] += 1;
            }
        }
        if state == 4 && check_alignment_inner_ratio(&counts, mod_size) {
            let hx = center_from_end(&counts, x_max + 1);
            if let Some((ax, ay)) = confirm_alignment_vertical(img, hx, y, mod_size) {
                merge_alignment_cluster(&mut clusters, ax, ay, mod_size);
            }
        }
    }

    // Score by proximity to parallelogram prediction (preferring multi-row confirmed clusters).
    let mut scored: Vec<(f32, f32, f32)> = clusters
        .into_iter()
        .map(|(ax, ay, cnt)| {
            let dx = ax - est_x;
            let dy = ay - est_y;
            let dist_sq = dx * dx + dy * dy;
            let bonus = if cnt >= 2 { 0.6 } else { 1.0 };
            (dist_sq * bonus, ax, ay)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().take(4).map(|(_, x, y)| (x, y)).collect()
}

fn merge_alignment_cluster(clusters: &mut Vec<(f32, f32, u32)>, ax: f32, ay: f32, mod_size: f32) {
    let tol = (mod_size * 1.2).max(2.0);
    for c in clusters.iter_mut() {
        if abs_f32(c.0 - ax) <= tol && abs_f32(c.1 - ay) <= tol {
            let n = c.2 as f32;
            c.0 = (c.0 * n + ax) / (n + 1.0);
            c.1 = (c.1 * n + ay) / (n + 1.0);
            c.2 = c.2.saturating_add(1);
            return;
        }
    }
    if clusters.len() < 16 {
        clusters.push((ax, ay, 1));
    }
}

#[inline]
fn center_from_end(counts: &[u32; 5], end_x: usize) -> f32 {
    (end_x as f32) - (counts[4] as f32) - (counts[3] as f32) - (counts[2] as f32) * 0.5
}

fn check_finder_ratio(counts: &[u32; 5]) -> bool {
    let mut total = 0u32;
    for &c in counts {
        if c == 0 {
            return false;
        }
        total += c;
    }
    if total < 7 {
        return false;
    }
    let mod_size = (total as f32) / 7.0;
    let max_var = if mod_size < 2.5 {
        mod_size * 0.78
    } else {
        mod_size * 0.58
    };
    abs_f32(counts[0] as f32 - mod_size) < max_var
        && abs_f32(counts[1] as f32 - mod_size) < max_var
        && abs_f32(counts[2] as f32 - 3.0 * mod_size) < 3.0 * max_var
        && abs_f32(counts[3] as f32 - mod_size) < max_var
        && abs_f32(counts[4] as f32 - mod_size) < max_var
}

fn check_finder_ratio_diag(counts: &[u32; 5]) -> bool {
    let mut total = 0u32;
    for &c in counts {
        if c == 0 {
            return false;
        }
        total += c;
    }
    if total < 7 {
        return false;
    }
    let mod_size = (total as f32) / 7.0;
    let max_var = mod_size * 0.85;
    abs_f32(counts[0] as f32 - mod_size) < max_var
        && abs_f32(counts[1] as f32 - mod_size) < max_var
        && abs_f32(counts[2] as f32 - 3.0 * mod_size) < 3.0 * max_var
        && abs_f32(counts[3] as f32 - mod_size) < max_var
        && abs_f32(counts[4] as f32 - mod_size) < max_var
}

fn check_alignment_inner_ratio(counts: &[u32; 5], mod_size: f32) -> bool {
    // Outer dark borders (counts[0], counts[4]) only need >= 1 px since adjacent data modules
    // may also be dark and extend the outer run. Inner L-D-L must match ~1:1:1.
    let min_outer = ((mod_size * 0.5) as u32).max(1);
    if counts[0] < min_outer || counts[4] < min_outer {
        return false;
    }
    if counts[1] == 0 || counts[2] == 0 || counts[3] == 0 {
        return false;
    }
    let max_var = (mod_size * 0.72).max(1.25);
    abs_f32(counts[1] as f32 - mod_size) <= max_var
        && abs_f32(counts[2] as f32 - mod_size) <= max_var
        && abs_f32(counts[3] as f32 - mod_size) <= max_var
}

fn confirm_alignment_vertical(
    img: &BitImage,
    hx: f32,
    start_y: usize,
    mod_size: f32,
) -> Option<(f32, f32)> {
    let ix = round_to_i32(hx);
    if ix < 0 || (ix as usize) >= img.width() {
        return None;
    }
    let ux = ix as usize;
    // Allow generous outer dark run because adjacent data modules can touch the outer ring.
    let max_inner = ((mod_size * 2.5) as u32).max(4);
    let max_outer = ((mod_size * 12.0) as u32).max(16);
    let (v_counts, v_end) = scan_axis_asymmetric(img, ux, start_y, 0, 1, max_inner, max_outer)?;
    if !check_alignment_inner_ratio(&v_counts, mod_size) {
        return None;
    }
    let vy = center_from_end(&v_counts, v_end);
    let iy = round_to_i32(vy);
    if iy < 0 || (iy as usize) >= img.height() {
        return None;
    }
    let (h_counts, h_end) = scan_axis_asymmetric(img, ux, iy as usize, 1, 0, max_inner, max_outer)?;
    if !check_alignment_inner_ratio(&h_counts, mod_size) {
        return None;
    }
    let refined_x = center_from_end(&h_counts, h_end);
    Some((refined_x, vy))
}

fn scan_axis_asymmetric(
    img: &BitImage,
    cx: usize,
    cy: usize,
    dx: i32,
    dy: i32,
    max_inner: u32,
    max_outer: u32,
) -> Option<([u32; 5], usize)> {
    if !img.is_dark(cx, cy) {
        return None;
    }
    let w = img.width() as i32;
    let h = img.height() as i32;
    let mut counts = [0u32; 5];

    let mut x = cx as i32;
    let mut y = cy as i32;
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[2] += 1;
        if counts[2] > max_inner {
            return None;
        }
        x -= dx;
        y -= dy;
    }
    while in_bounds(x, y, w, h) && !img.is_dark(x as usize, y as usize) {
        counts[1] += 1;
        if counts[1] > max_inner {
            return None;
        }
        x -= dx;
        y -= dy;
    }
    if counts[1] == 0 {
        return None;
    }
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[0] += 1;
        if counts[0] > max_outer {
            break;
        }
        x -= dx;
        y -= dy;
    }
    if counts[0] == 0 {
        return None;
    }

    x = cx as i32 + dx;
    y = cy as i32 + dy;
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[2] += 1;
        if counts[2] > max_inner {
            return None;
        }
        x += dx;
        y += dy;
    }
    while in_bounds(x, y, w, h) && !img.is_dark(x as usize, y as usize) {
        counts[3] += 1;
        if counts[3] > max_inner {
            return None;
        }
        x += dx;
        y += dy;
    }
    if counts[3] == 0 {
        return None;
    }
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[4] += 1;
        if counts[4] > max_outer {
            break;
        }
        x += dx;
        y += dy;
    }
    if counts[4] == 0 {
        return None;
    }

    let end_coord = if dy == 0 {
        x.max(0) as usize
    } else {
        y.max(0) as usize
    };
    Some((counts, end_coord))
}

fn try_confirm_candidate(
    img: &BitImage,
    h_counts: &[u32; 5],
    end_x: usize,
    y: usize,
    candidates: &mut Vec<FinderCenter>,
) {
    let h_total: u32 = h_counts.iter().sum();
    let cx = center_from_end(h_counts, end_x);
    let ix = round_to_i32(cx);
    if ix < 0 || (ix as usize) >= img.width() {
        return;
    }
    let max_run = h_counts[2].saturating_mul(2).max(4);

    // 1. Vertical cross-check.
    let Some((v_counts, v_end)) = scan_axis(img, ix as usize, y, 0, 1, max_run) else {
        return;
    };
    let v_total: u32 = v_counts.iter().sum();
    if !check_finder_ratio(&v_counts)
        || 5 * v_total.abs_diff(h_total) >= 2 * h_total.max(v_total)
    {
        return;
    }
    let cy = center_from_end(&v_counts, v_end);
    let iy = round_to_i32(cy);
    if iy < 0 || (iy as usize) >= img.height() {
        return;
    }

    // 2. Horizontal re-check through refined Y.
    let Some((h2_counts, h2_end)) = scan_axis(img, ix as usize, iy as usize, 1, 0, max_run) else {
        return;
    };
    let h2_total: u32 = h2_counts.iter().sum();
    if !check_finder_ratio(&h2_counts)
        || 5 * h2_total.abs_diff(v_total) >= 2 * h2_total.max(v_total)
    {
        return;
    }
    let refined_x = center_from_end(&h2_counts, h2_end);
    let rix = round_to_i32(refined_x);
    if rix < 0 || (rix as usize) >= img.width() {
        return;
    }

    // 3. Diagonal cross-check (eliminates false positives inside data modules).
    let Some((d_counts, _)) = scan_axis(img, rix as usize, iy as usize, 1, 1, max_run) else {
        return;
    };
    if !check_finder_ratio_diag(&d_counts) {
        return;
    }

    let est_mod = ((h2_total + v_total) as f32) / 14.0;
    merge_candidate(candidates, refined_x, cy, est_mod);
}

/// Starting from a dark center pixel `(cx, cy)`, measure the 5-run dark-light-dark-light-dark
/// sequence along direction `(dx, dy)` and `(-dx, -dy)`.
fn scan_axis(
    img: &BitImage,
    cx: usize,
    cy: usize,
    dx: i32,
    dy: i32,
    max_run: u32,
) -> Option<([u32; 5], usize)> {
    if !img.is_dark(cx, cy) {
        return None;
    }
    let w = img.width() as i32;
    let h = img.height() as i32;
    let mut counts = [0u32; 5];

    // Walk backward from center: center dark -> prev light -> outer dark.
    let mut x = cx as i32;
    let mut y = cy as i32;
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[2] += 1;
        if counts[2] > max_run {
            return None;
        }
        x -= dx;
        y -= dy;
    }
    while in_bounds(x, y, w, h) && !img.is_dark(x as usize, y as usize) {
        counts[1] += 1;
        if counts[1] > max_run {
            return None;
        }
        x -= dx;
        y -= dy;
    }
    if counts[1] == 0 {
        return None;
    }
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[0] += 1;
        if counts[0] > max_run {
            return None;
        }
        x -= dx;
        y -= dy;
    }
    if counts[0] == 0 {
        return None;
    }

    // Walk forward from center + 1 step: rest of center dark -> next light -> outer dark.
    x = cx as i32 + dx;
    y = cy as i32 + dy;
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[2] += 1;
        if counts[2] > max_run {
            return None;
        }
        x += dx;
        y += dy;
    }
    while in_bounds(x, y, w, h) && !img.is_dark(x as usize, y as usize) {
        counts[3] += 1;
        if counts[3] > max_run {
            return None;
        }
        x += dx;
        y += dy;
    }
    if counts[3] == 0 {
        return None;
    }
    while in_bounds(x, y, w, h) && img.is_dark(x as usize, y as usize) {
        counts[4] += 1;
        if counts[4] > max_run {
            return None;
        }
        x += dx;
        y += dy;
    }
    if counts[4] == 0 {
        return None;
    }

    let end_coord = if dy == 0 {
        x.max(0) as usize
    } else {
        y.max(0) as usize
    };
    Some((counts, end_coord))
}

#[inline]
fn in_bounds(x: i32, y: i32, w: i32, h: i32) -> bool {
    x >= 0 && y >= 0 && x < w && y < h
}

fn merge_candidate(candidates: &mut Vec<FinderCenter>, x: f32, y: f32, mod_size: f32) {
    for c in candidates.iter_mut() {
        let tol = (c.module_size.max(mod_size) * 1.6).max(3.0);
        if abs_f32(c.x - x) <= tol
            && abs_f32(c.y - y) <= tol
            && abs_f32(c.module_size - mod_size) <= c.module_size.max(mod_size) * 0.45
        {
            let old = c.count as f32;
            let new_count = c.count.saturating_add(1);
            let denom = new_count as f32;
            c.x = (c.x * old + x) / denom;
            c.y = (c.y * old + y) / denom;
            c.module_size = (c.module_size * old + mod_size) / denom;
            c.count = new_count;
            return;
        }
    }
    if candidates.len() < MAX_CANDIDATES {
        candidates.push(FinderCenter {
            x,
            y,
            module_size: mod_size,
            count: 1,
        });
    }
}

#[inline]
fn dist(a: FinderCenter, b: FinderCenter) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    sqrt_f32(dx * dx + dy * dy)
}

fn evaluate_triplet(
    a: FinderCenter,
    b: FinderCenter,
    c: FinderCenter,
) -> Option<(f32, FinderTriplet)> {
    let min_mod = a.module_size.min(b.module_size).min(c.module_size);
    let max_mod = a.module_size.max(b.module_size).max(c.module_size);
    if min_mod <= 0.5 || max_mod / min_mod > 1.75 {
        return None;
    }

    let d_ab = dist(a, b);
    let d_bc = dist(b, c);
    let d_ca = dist(c, a);

    // Vertex opposite the longest side (hypotenuse) is Top-Left.
    let (tl, p1, p2, leg1, leg2) = if d_bc >= d_ab && d_bc >= d_ca {
        (a, b, c, d_ab, d_ca)
    } else if d_ca >= d_ab && d_ca >= d_bc {
        (b, a, c, d_ab, d_bc)
    } else {
        (c, a, b, d_ca, d_bc)
    };

    let avg_mod = (a.module_size + b.module_size + c.module_size) / 3.0;
    let min_leg = leg1.min(leg2);
    let max_leg = leg1.max(leg2);
    if min_leg < avg_mod * 10.0 || max_leg <= 1.0 {
        return None;
    }
    let leg_ratio = min_leg / max_leg;
    if leg_ratio < 0.65 {
        return None;
    }

    // Check near-orthogonality at TL.
    let v1x = p1.x - tl.x;
    let v1y = p1.y - tl.y;
    let v2x = p2.x - tl.x;
    let v2y = p2.y - tl.y;
    let cos_angle = abs_f32((v1x * v2x + v1y * v2y) / (leg1 * leg2));
    if cos_angle > 0.45 {
        return None;
    }

    // Orient TR and BL via 2D cross product in screen coordinates (+X right, +Y down).
    let cross = v1x * v2y - v1y * v2x;
    let (tr, bl) = if cross > 0.0 { (p1, p2) } else { (p2, p1) };

    let mod_var = (max_mod - min_mod) / avg_mod;
    let support = (tl.count + tr.count + bl.count) as f32;
    let score = support * leg_ratio * (1.0 - cos_angle) / (1.0 + mod_var * 2.0);

    Some((
        score,
        FinderTriplet {
            top_left: tl,
            top_right: tr,
            bottom_left: bl,
        },
    ))
}
