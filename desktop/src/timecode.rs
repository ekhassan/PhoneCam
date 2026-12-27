//! A 12-bit picture code: shown on the monitor, filmed by the phone, read back on the PC.
//!
//! Layout in cells: a white frame around 7 x 4 cells. The top-left corner cell is white and
//! the other three corners black, which gives rotation and mirroring. The other 24 cells
//! hold the Gray-coded number and its inverse, so each bit is judged by comparing two
//! cells, not by a brightness limit. Neighbouring numbers differ in one bit, so a camera
//! exposure that catches two codes still reads as one of them.

pub const MODULUS: u32 = 1 << BITS;
const BITS: usize = 12;
const COLS: usize = 7;
const ROWS: usize = 4;

/// Total size in cells, with the white frame and a black margin.
pub const WIDTH: usize = COLS + 4;
pub const HEIGHT: usize = ROWS + 4;

/// Data cells in reading order, skipping the corners.
fn data_cells() -> impl Iterator<Item = (usize, usize)> {
    (0..ROWS)
        .flat_map(|r| (0..COLS).map(move |c| (c, r)))
        .filter(|&(c, r)| !((c == 0 || c == COLS - 1) && (r == 0 || r == ROWS - 1)))
}

/// White rectangles `(x, y, w, h)` in cells, on a black `WIDTH` x `HEIGHT` background.
pub fn white_rects(code: u32) -> Vec<(usize, usize, usize, usize)> {
    let gray = (code % MODULUS) ^ ((code % MODULUS) >> 1);
    let mut out = vec![
        (1, 1, COLS + 2, 1),
        (1, ROWS + 2, COLS + 2, 1),
        (1, 1, 1, ROWS + 2),
        (COLS + 2, 1, 1, ROWS + 2),
        (2, 2, 1, 1),
    ];
    for (i, (c, r)) in data_cells().enumerate() {
        let bit = gray >> (i % BITS) & 1 == 1;
        if bit != (i >= BITS) {
            out.push((c + 2, r + 2, 1, 1));
        }
    }
    out
}

type Point = (f32, f32);

/// Finds and reads the code in an 8-bit grey picture.
pub fn read(img: &[u8], w: usize, h: usize) -> Option<u32> {
    let (lo, hi) = (*img.iter().min()? as f32, *img.iter().max()? as f32);
    if hi - lo < 40.0 {
        return None;
    }
    [0.5, 0.35, 0.65, 0.8].iter().find_map(|k| {
        bright_shapes(img, w, h, (lo + (hi - lo) * k) as u8)
            .into_iter()
            .find_map(|corners| read_quad(img, w, h, corners))
    })
}

/// Corners (clockwise from top-left) of the largest connected bright areas, largest first.
fn bright_shapes(img: &[u8], w: usize, h: usize, limit: u8) -> Vec<[Point; 4]> {
    let mut seen = vec![false; w * h];
    let mut stack = vec![];
    let mut found = vec![];
    for start in 0..w * h {
        if seen[start] || img[start] <= limit {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let first = ((start % w) as i32, (start / w) as i32);
        let (mut tl, mut tr, mut br, mut bl) = (first, first, first, first);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            if x + y < tl.0 + tl.1 {
                tl = (x, y);
            }
            if x + y > br.0 + br.1 {
                br = (x, y);
            }
            if x - y > tr.0 - tr.1 {
                tr = (x, y);
            }
            if x - y < bl.0 - bl.1 {
                bl = (x, y);
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let n = ny as usize * w + nx as usize;
                if !seen[n] && img[n] > limit {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        let quad = [tl, tr, br, bl].map(|(x, y)| (x as f32, y as f32));
        let area = (0..4)
            .map(|i| quad[i].0 * quad[(i + 1) % 4].1 - quad[(i + 1) % 4].0 * quad[i].1)
            .sum::<f32>()
            / 2.0;
        if area > 1500.0 {
            found.push((area, quad));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().take(5).map(|(_, q)| q).collect()
}

fn read_quad(img: &[u8], w: usize, h: usize, mut q: [Point; 4]) -> Option<u32> {
    let len = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
    if len(q[0], q[1]) < len(q[1], q[2]) {
        q.rotate_left(1); // the phone is held sideways: make the long side the top
    }
    let map = square_to_quad(q);
    // The quad is the outside of the white frame, which is COLS + 2 by ROWS + 2 cells.
    let cell = |c: usize, r: usize| {
        let (x, y) = map(
            (c as f32 + 1.5) / (COLS + 2) as f32,
            (r as f32 + 1.5) / (ROWS + 2) as f32,
        );
        let (x, y) = (x.round() as i32, y.round() as i32);
        let mut sum = 0.0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let px = (x + dx).clamp(0, w as i32 - 1) as usize;
                let py = (y + dy).clamp(0, h as i32 - 1) as usize;
                sum += img[py * w + px] as f32;
            }
        }
        sum / 9.0
    };
    let corners = [
        (cell(0, 0), false, false),
        (cell(COLS - 1, 0), true, false),
        (cell(0, ROWS - 1), false, true),
        (cell(COLS - 1, ROWS - 1), true, true),
    ];
    let (white, flip_x, flip_y) = *corners.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let black = (corners.iter().map(|c| c.0).sum::<f32>() - white) / 3.0;
    let contrast = white - black;
    if contrast < 25.0
        || corners
            .iter()
            .filter(|c| c.0 > black + contrast / 2.0)
            .count()
            != 1
    {
        return None;
    }
    let cells: Vec<f32> = data_cells()
        .map(|(c, r)| {
            cell(
                if flip_x { COLS - 1 - c } else { c },
                if flip_y { ROWS - 1 - r } else { r },
            )
        })
        .collect();
    let (mut gray, mut weak) = (0, 0);
    for i in 0..BITS {
        let diff = cells[i] - cells[i + BITS];
        gray |= ((diff > 0.0) as u32) << i;
        weak += (diff.abs() < contrast * 0.3) as u32;
    }
    if weak > 1 {
        return None; // one unclear bit is a code change mid-exposure; more is a misread
    }
    let mut code = gray;
    for shift in [8, 4, 2, 1] {
        code ^= code >> shift;
    }
    Some(code)
}

/// Perspective map from the unit square to a quad given clockwise from top-left.
fn square_to_quad(q: [Point; 4]) -> impl Fn(f32, f32) -> Point {
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = q;
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
    let det = dx1 * dy2 - dx2 * dy1;
    let g = (sx * dy2 - dx2 * sy) / det;
    let k = (dx1 * sy - sx * dy1) / det;
    let (a, b) = (x1 - x0 + g * x1, x3 - x0 + k * x3);
    let (d, e) = (y1 - y0 + g * y1, y3 - y0 + k * y3);
    move |u, v| {
        let z = g * u + k * v + 1.0;
        ((a * u + b * v + x0) / z, (d * u + e * v + y0) / z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 360;

    /// Draws `code` as a camera might see it: `place` maps code cells to picture pixels.
    fn film(codes: &[u32], quad: [Point; 4]) -> Vec<u8> {
        let map = square_to_quad(quad);
        let mut sum = vec![0f32; W * H];
        for &code in codes {
            let mut one = vec![40f32; W * H];
            for (x, y, w, h) in white_rects(code) {
                let steps = 60;
                for i in 0..w * steps {
                    for j in 0..h * steps {
                        let u = (x as f32 + i as f32 / steps as f32) / WIDTH as f32;
                        let v = (y as f32 + j as f32 / steps as f32) / HEIGHT as f32;
                        let (px, py) = map(u, v);
                        if px >= 0.0 && py >= 0.0 && px < W as f32 && py < H as f32 {
                            one[py as usize * W + px as usize] = 200.0;
                        }
                    }
                }
            }
            sum.iter_mut().zip(one).for_each(|(s, o)| *s += o);
        }
        // Light blur and noise.
        let mut seed = 7u32;
        (0..W * H)
            .map(|i| {
                let (x, y) = (i % W, i / W);
                let mut v = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    v += sum[(y + dy).min(H - 1) * W + (x + dx).min(W - 1)];
                }
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (v / 4.0 / codes.len() as f32 + (seed >> 28) as f32) as u8
            })
            .collect()
    }

    const STRAIGHT: [Point; 4] = [(100., 40.), (540., 40.), (540., 330.), (100., 330.)];

    #[test]
    fn every_code_reads_back() {
        for code in (0..MODULUS).step_by(97).chain([MODULUS - 1]) {
            assert_eq!(read(&film(&[code], STRAIGHT), W, H), Some(code));
        }
    }

    #[test]
    fn tilted_mirrored_and_turned_views_read_back() {
        let tilted = [(120., 60.), (520., 30.), (560., 320.), (90., 290.)];
        let [a, b, c, d] = tilted;
        let mirrored = [b, a, d, c];
        let upside_down = [c, d, a, b];
        let portrait = [(420., 10.), (425., 345.), (200., 350.), (195., 15.)];
        for quad in [tilted, mirrored, upside_down, portrait] {
            assert_eq!(read(&film(&[1234], quad), W, H), Some(1234), "{quad:?}");
        }
    }

    #[test]
    fn an_exposure_across_two_codes_reads_as_one_of_them() {
        for code in [7, 255, 2047, 3000] {
            let got = read(&film(&[code, code + 1], STRAIGHT), W, H).unwrap();
            assert!(got == code || got == code + 1, "{code} read as {got}");
        }
    }

    #[test]
    fn pictures_without_a_code_are_rejected() {
        assert_eq!(read(&vec![90; W * H], W, H), None);
        let mut lamp = vec![20u8; W * H];
        for y in 100..250 {
            lamp[y * W + 200..y * W + 480].fill(250);
        }
        assert_eq!(read(&lamp, W, H), None);
        let far_apart = film(&[0, 0b1010_1010_1010], STRAIGHT);
        assert_eq!(read(&far_apart, W, H), None);
    }
}
