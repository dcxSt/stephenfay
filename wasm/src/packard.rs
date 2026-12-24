//! Packard hexagonal cellular automaton snow crystals for WASM.
//!
//! Faithful to Norman Packard's 1984 outer-totalistic hex-lattice rule
//! (and Stephen Fay's `packard.rs`), extended with curated rule variations,
//! multi-stage atmospheric strata rule switching, symmetric nucleation seeds,
//! and anti-aliased hexagonal facet rasterization directly in linear memory.

const SQRT3_HALF: f32 = 0.866_025_4;

pub const SNOW_SLOTS: usize = 24;
const MAX_RADIUS: i32 = 21;
const GRID_W: usize = (2 * MAX_RADIUS + 3) as usize; // 45
const GRID_N: usize = GRID_W * GRID_W; // 2025
const CENTER_C: i32 = MAX_RADIUS + 1; // 22
pub const SPRITE_DIM: usize = 96;

/// Axial hex neighbors. Cell (q, r) sits at u = q + r/2, v = r * sqrt(3)/2.
const NEAR: [(i32, i32); 6] = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];

/// Radius-2 mid-edge hex ring (strictly D6-symmetric, hollow center).
const RING2_MID: [(i32, i32); 6] = [(1, 1), (-1, 2), (-2, 1), (-1, -1), (1, -2), (2, -1)];

struct PackardSlot {
    active: bool,
    max_steps: u8,
    step: u8,
    rule_a: u8,
    rule_b: u8,
    switch_step: u8,
    switch_span: u8,
    palette: u8,
    seed_kind: u8,
    mark_gen: u16,
    froze: [i16; GRID_N],
    neighbors: [u8; GRID_N],
    touched_mark: [u16; GRID_N],
    frozen_list: Vec<u16>,
    fresh: Vec<u16>,
    touched: Vec<u16>,
}

impl PackardSlot {
    fn new() -> Self {
        Self {
            active: false,
            max_steps: 11,
            step: 0,
            rule_a: 1 << 1,
            rule_b: 1 << 1,
            switch_step: 255,
            switch_span: 0,
            palette: 0,
            seed_kind: 0,
            mark_gen: 1,
            froze: [-1; GRID_N],
            neighbors: [0; GRID_N],
            touched_mark: [0; GRID_N],
            frozen_list: Vec::with_capacity(512),
            fresh: Vec::with_capacity(128),
            touched: Vec::with_capacity(256),
        }
    }

    #[inline(always)]
    fn cell_idx(q: i32, r: i32) -> usize {
        ((r + CENTER_C) as usize) * GRID_W + ((q + CENTER_C) as usize)
    }

    #[inline(always)]
    fn hex_dist(q: i32, r: i32) -> i32 {
        q.abs().max(r.abs()).max((q + r).abs())
    }

    fn seed_cell(&mut self, q: i32, r: i32) {
        let idx = Self::cell_idx(q, r);
        if self.froze[idx] < 0 {
            self.froze[idx] = 0;
            self.frozen_list.push(idx as u16);
            self.fresh.push(idx as u16);
        }
    }

    fn init(
        &mut self,
        max_steps: u8,
        rule_a: u8,
        rule_b: u8,
        switch_step: u8,
        switch_span: u8,
        palette: u8,
        seed_kind: u8,
    ) -> u32 {
        self.active = true;
        self.max_steps = max_steps.clamp(3, MAX_RADIUS as u8);
        self.step = 0;
        self.rule_a = rule_a;
        self.rule_b = rule_b;
        self.switch_step = switch_step;
        self.switch_span = switch_span;
        self.palette = palette & 3;
        self.seed_kind = seed_kind & 3;
        self.froze.fill(-1);
        self.neighbors.fill(0);
        self.frozen_list.clear();
        self.fresh.clear();
        self.touched.clear();

        match self.seed_kind {
            0 => {
                // Classic single origin seed
                self.seed_cell(0, 0);
            }
            1 => {
                // Hollow 6-cell hex ring at radius 1
                for &(q, r) in &NEAR {
                    self.seed_cell(q, r);
                }
            }
            2 => {
                // Starburst seed: center + 6 vertices at radius 2
                self.seed_cell(0, 0);
                for &(q, r) in &NEAR {
                    self.seed_cell(q * 2, r * 2);
                }
            }
            _ => {
                // Hollow radius-2 hex rosette seed
                for &(q, r) in &RING2_MID {
                    self.seed_cell(q, r);
                }
            }
        }
        self.frozen_list.len() as u32
    }

    #[inline(always)]
    fn active_rule(&self, next_step: u8) -> u8 {
        if next_step >= self.switch_step && next_step < self.switch_step.saturating_add(self.switch_span) {
            self.rule_b
        } else {
            self.rule_a
        }
    }

    fn step_once(&mut self) -> u32 {
        if !self.active || self.step >= self.max_steps || self.fresh.is_empty() {
            return 0;
        }
        let next_step = self.step + 1;
        let rule = self.active_rule(next_step);
        let max_r = self.max_steps as i32;

        self.mark_gen = self.mark_gen.wrapping_add(1);
        if self.mark_gen == 0 {
            self.touched_mark.fill(0);
            self.mark_gen = 1;
        }
        let gen = self.mark_gen;
        self.touched.clear();

        let gw = GRID_W as i32;
        for &idx_u16 in &self.fresh {
            let idx = idx_u16 as i32;
            for &(dq, dr) in &NEAR {
                let nb = idx + dr * gw + dq;
                if nb < 0 || nb >= GRID_N as i32 {
                    continue;
                }
                let nbu = nb as usize;
                self.neighbors[nbu] = self.neighbors[nbu].saturating_add(1);
                if self.touched_mark[nbu] != gen {
                    self.touched_mark[nbu] = gen;
                    self.touched.push(nbu as u16);
                }
            }
        }

        self.fresh.clear();
        for &nb_u16 in &self.touched {
            let nbu = nb_u16 as usize;
            if self.froze[nbu] >= 0 {
                continue;
            }
            let n_cnt = self.neighbors[nbu];
            if n_cnt <= 6 && ((rule >> n_cnt) & 1) == 1 {
                let r = (nbu as i32 / gw) - CENTER_C;
                let q = (nbu as i32 % gw) - CENTER_C;
                if Self::hex_dist(q, r) <= max_r
                    && q.abs() <= MAX_RADIUS
                    && r.abs() <= MAX_RADIUS
                {
                    self.froze[nbu] = next_step as i16;
                    self.fresh.push(nb_u16);
                    self.frozen_list.push(nb_u16);
                }
            }
        }

        self.step = next_step;
        self.frozen_list.len() as u32
    }
}

pub struct SnowEngine {
    slots: Vec<PackardSlot>,
    sprite_rgba: [u8; SPRITE_DIM * SPRITE_DIM * 4],
}

static mut SNOW: Option<SnowEngine> = None;

#[inline(always)]
fn snow() -> &'static mut SnowEngine {
    unsafe {
        let slot = std::ptr::addr_of_mut!(SNOW);
        if (*slot).is_none() {
            let mut slots = Vec::with_capacity(SNOW_SLOTS);
            for _ in 0..SNOW_SLOTS {
                slots.push(PackardSlot::new());
            }
            *slot = Some(SnowEngine {
                slots,
                sprite_rgba: [0; SPRITE_DIM * SPRITE_DIM * 4],
            });
        }
        (*slot).as_mut().unwrap()
    }
}

#[inline(always)]
fn lerp_u8(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline(always)]
fn sample_palette(palette: u8, dark: bool, t: f32) -> (f32, f32, f32, [f32; 3]) {
    // 3-stop icy palettes (core -> mid -> frost tip) + facet rim color
    let (c0, c1, c2, rim): ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) = if dark {
        match palette & 3 {
            0 => ([98.0, 154.0, 214.0], [180.0, 224.0, 255.0], [248.0, 253.0, 255.0], [255.0, 255.0, 255.0]),
            1 => ([124.0, 140.0, 216.0], [198.0, 214.0, 255.0], [250.0, 251.0, 255.0], [255.0, 255.0, 255.0]),
            2 => ([86.0, 176.0, 204.0], [168.0, 236.0, 248.0], [244.0, 255.0, 255.0], [255.0, 255.0, 255.0]),
            _ => ([132.0, 150.0, 212.0], [206.0, 224.0, 252.0], [255.0, 244.0, 238.0], [255.0, 252.0, 248.0]),
        }
    } else {
        match palette & 3 {
            0 => ([116.0, 154.0, 196.0], [198.0, 226.0, 248.0], [255.0, 255.0, 255.0], [74.0, 108.0, 146.0]),
            1 => ([126.0, 144.0, 196.0], [208.0, 218.0, 246.0], [255.0, 255.0, 255.0], [82.0, 98.0, 144.0]),
            2 => ([104.0, 158.0, 182.0], [194.0, 232.0, 242.0], [253.0, 255.0, 255.0], [68.0, 114.0, 134.0]),
            _ => ([136.0, 160.0, 200.0], [222.0, 230.0, 248.0], [255.0, 250.0, 244.0], [88.0, 110.0, 148.0]),
        }
    };

    let t = t.clamp(0.0, 1.0);
    let (r, g, b) = if t < 0.55 {
        let k = t / 0.55;
        (lerp_u8(c0[0], c1[0], k), lerp_u8(c0[1], c1[1], k), lerp_u8(c0[2], c1[2], k))
    } else {
        let k = (t - 0.55) / 0.45;
        (lerp_u8(c1[0], c2[0], k), lerp_u8(c1[1], c2[1], k), lerp_u8(c1[2], c2[2], k))
    };
    (r, g, b, rim)
}

#[inline(always)]
fn blend_pixel(buf: &mut [u8], off: usize, sr: f32, sg: f32, sb: f32, sa: f32) {
    if sa <= 0.002 {
        return;
    }
    let sa = sa.clamp(0.0, 1.0);
    let da = buf[off + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        return;
    }
    let inv = 1.0 / out_a;
    let dr = buf[off] as f32;
    let dg = buf[off + 1] as f32;
    let db = buf[off + 2] as f32;
    let r = (sr * sa + dr * da * (1.0 - sa)) * inv;
    let g = (sg * sa + dg * da * (1.0 - sa)) * inv;
    let b = (sb * sa + db * da * (1.0 - sa)) * inv;
    buf[off] = r.clamp(0.0, 255.0) as u8;
    buf[off + 1] = g.clamp(0.0, 255.0) as u8;
    buf[off + 2] = b.clamp(0.0, 255.0) as u8;
    buf[off + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
}

#[no_mangle]
pub extern "C" fn ptr_snow_rgba() -> *const u8 {
    snow().sprite_rgba.as_ptr()
}

#[no_mangle]
pub extern "C" fn snow_reset_all() {
    let eng = snow();
    for s in &mut eng.slots {
        s.active = false;
        s.frozen_list.clear();
        s.fresh.clear();
    }
}

#[no_mangle]
pub extern "C" fn snow_init(
    slot: u32,
    max_steps: u32,
    rule_a: u32,
    rule_b: u32,
    switch_step: u32,
    switch_span: u32,
    palette: u32,
    seed_kind: u32,
) -> u32 {
    let eng = snow();
    let idx = slot as usize;
    if idx >= SNOW_SLOTS {
        return 0;
    }
    eng.slots[idx].init(
        max_steps as u8,
        rule_a as u8,
        rule_b as u8,
        switch_step as u8,
        switch_span as u8,
        palette as u8,
        seed_kind as u8,
    )
}

#[no_mangle]
pub extern "C" fn snow_step(slot: u32) -> u32 {
    let eng = snow();
    let idx = slot as usize;
    if idx >= SNOW_SLOTS {
        return 0;
    }
    eng.slots[idx].step_once()
}

#[no_mangle]
pub extern "C" fn snow_frozen_count(slot: u32) -> u32 {
    let eng = snow();
    let idx = slot as usize;
    if idx >= SNOW_SLOTS {
        return 0;
    }
    eng.slots[idx].frozen_list.len() as u32
}

#[no_mangle]
pub extern "C" fn snow_cur_step(slot: u32) -> u32 {
    let eng = snow();
    let idx = slot as usize;
    if idx >= SNOW_SLOTS {
        return 0;
    }
    eng.slots[idx].step as u32
}

/// Rasterize `slot`'s Packard hexagonal crystal into the shared `dim x dim` RGBA buffer.
///
/// - `dim`: sprite size in pixels (clamped to `16..=SPRITE_DIM`).
/// - `dark`: 1 for dark mode, 0 for light mode.
/// - `frac`: fractional progress `0..1` into the current generation (smoothly blooms new frontier cells).
/// - `dissolve`: sublimation fade `0..1` (0 = solid crystal, 1 = fully evaporated).
/// - `shimmer`: continuous phase angle for D6-symmetric kaleidoscopic facet shimmer.
#[no_mangle]
pub extern "C" fn snow_render(
    slot: u32,
    dim: u32,
    dark: u32,
    frac: f32,
    dissolve: f32,
    shimmer: f32,
) -> u32 {
    let eng = snow();
    let idx = slot as usize;
    if idx >= SNOW_SLOTS {
        return 0;
    }
    let dim = (dim as usize).clamp(16, SPRITE_DIM);
    let nbytes = dim * dim * 4;
    eng.sprite_rgba[..nbytes].fill(0);

    let s = &eng.slots[idx];
    if !s.active || s.frozen_list.is_empty() {
        return dim as u32;
    }

    let is_dark = dark != 0;
    let half = dim as f32 * 0.5;
    let r_eff = s.max_steps as f32 + 0.85;
    let pitch = ((half - 2.2) / r_eff).max(1.35);
    let frac = frac.clamp(0.0, 1.0);
    let dissolve = dissolve.clamp(0.0, 1.0);
    let ease_bloom = 1.0 - (1.0 - frac) * (1.0 - frac) * (1.0 - frac);
    let fresh_spark = (1.0 - frac) * (1.0 - frac);
    let max_step_f = s.max_steps.max(1) as f32;
    let gw = GRID_W as i32;
    let sqrt3_half = SQRT3_HALF;
    let buf = &mut eng.sprite_rgba[..nbytes];

    // Subtle 6-point nucleation glint during earliest steps (step 0..2) so young crystals catch light
    if s.step <= 2 && dissolve < 0.5 {
        let glint_a = (1.0 - s.step as f32 * 0.34) * (1.0 - dissolve * 2.0) * if is_dark { 0.34 } else { 0.24 };
        let rad = (pitch * 2.4).clamp(3.0, 9.0);
        let ri = rad.ceil() as i32;
        let ci = half as i32;
        for dy in -ri..=ri {
            let py = ci + dy;
            if py < 0 || py >= dim as i32 {
                continue;
            }
            for dx in -ri..=ri {
                let px = ci + dx;
                if px < 0 || px >= dim as i32 {
                    continue;
                }
                let fx = px as f32 + 0.5 - half;
                let fy = py as f32 + 0.5 - half;
                let dist = (fx * fx + fy * fy).sqrt();
                if dist < rad {
                    let ang = fy.atan2(fx);
                    let rays = (6.0 * ang).cos().max(0.0).powi(3);
                    let fall = (1.0 - dist / rad).powi(2);
                    let a = glint_a * fall * (0.35 + 0.65 * rays);
                    if a > 0.01 {
                        let off = (py as usize * dim + px as usize) * 4;
                        if is_dark {
                            blend_pixel(buf, off, 232.0, 246.0, 255.0, a);
                        } else {
                            blend_pixel(buf, off, 255.0, 255.0, 255.0, a);
                        }
                    }
                }
            }
        }
    }

    // Two-pass feel in a single cell loop: stamp cool rim contour first (light mode), then crisp hex facet
    for &cell_u16 in &s.frozen_list {
        let ci = cell_u16 as usize;
        let born = s.froze[ci];
        if born < 0 {
            continue;
        }
        let born_f = born as f32;
        let is_fresh = born == s.step as i16 && s.step > 0;

        let mut cell_scale = if is_fresh { 0.16 + 0.84 * ease_bloom } else { 1.0 };
        let spark = if is_fresh { fresh_spark } else { 0.0 };

        // Graceful generation-ordered sublimation (alternating inside-out & outside-in across seeds)
        let g_norm = born_f / max_step_f;
        let mut cell_alpha = 1.0f32;
        if dissolve > 0.001 {
            let order = if (s.seed_kind & 1) == 0 { g_norm } else { 1.0 - g_norm };
            let local = (dissolve * 1.48 - order * 0.48).clamp(0.0, 1.0);
            if local >= 0.99 {
                continue;
            }
            let keep = 1.0 - local * local;
            cell_scale *= 0.25 + 0.75 * keep;
            cell_alpha *= keep;
        }

        let r = (ci as i32 / gw) - CENTER_C;
        let q = (ci as i32 % gw) - CENTER_C;
        let u = q as f32 + 0.5 * r as f32;
        let v = r as f32 * sqrt3_half;
        let cx = half + u * pitch;
        let cy = half + v * pitch;

        let hdist = PackardSlot::hex_dist(q, r) as f32;
        let is_edge = s.neighbors[ci] < 6;

        // Strictly D6-symmetric kaleidoscopic wave + 6-axis crystalline spine sheen
        let wave = 0.5 + 0.5 * (born_f * 0.88 - shimmer + hdist * 0.34).sin();
        let spine = if u * u + v * v > 0.04 {
            0.5 + 0.5 * (6.0 * v.atan2(u)).cos()
        } else {
            1.0
        };

        let tone = (g_norm * 0.58 + wave * 0.30 + spine * 0.12).clamp(0.0, 1.0);
        let (mut cr, mut cg, mut cb, rim) = sample_palette(s.palette, is_dark, tone);

        // Freshly frozen frontier tips sparkle crystalline white
        if spark > 0.01 {
            let k = spark * 0.65;
            cr = lerp_u8(cr, 255.0, k);
            cg = lerp_u8(cg, 255.0, k);
            cb = lerp_u8(cb, 255.0, k);
        } else if is_edge && is_dark {
            // Moonlit outer crystal facets catch a delicate bright edge
            cr = lerp_u8(cr, rim[0], 0.28);
            cg = lerp_u8(cg, rim[1], 0.28);
            cb = lerp_u8(cb, rim[2], 0.28);
        }

        // Interior cells slightly more translucent for delicate crystalline depth
        let base_a = cell_alpha * if is_edge { 0.94 } else { 0.78 + 0.14 * wave };
        let r_in = pitch * 0.495 * cell_scale;
        let halo_pad = if !is_dark && is_edge { 1.15 } else if spark > 0.15 { 1.05 } else { 0.65 };
        let bound = r_in * 1.16 + halo_pad;

        let x0 = ((cx - bound).floor() as i32).max(0);
        let x1 = ((cx + bound).ceil() as i32).min(dim as i32 - 1);
        let y0 = ((cy - bound).floor() as i32).max(0);
        let y1 = ((cy + bound).ceil() as i32).min(dim as i32 - 1);

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5) - cy;
            let ay = dy.abs();
            let row_off = py as usize * dim;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5) - cx;
                let ax = dx.abs();
                // Exact pointy-top regular hexagon SDF (tiles seamlessly along axial NEAR)
                let d = ax.max(ax * 0.5 + ay * sqrt3_half) - r_in;

                let off = (row_off + px as usize) * 4;
                if d < 0.55 {
                    let cov = (0.55 - d).clamp(0.0, 1.0);
                    // Subtle micro-bevel along each hex facet edge
                    let mut pr = cr;
                    let mut pg = cg;
                    let mut pb = cb;
                    if d > -0.45 && d < 0.15 {
                        if is_dark {
                            pr = lerp_u8(pr, 255.0, 0.22);
                            pg = lerp_u8(pg, 255.0, 0.22);
                            pb = lerp_u8(pb, 255.0, 0.22);
                        } else if is_edge {
                            pr = lerp_u8(pr, rim[0], 0.30);
                            pg = lerp_u8(pg, rim[1], 0.30);
                            pb = lerp_u8(pb, rim[2], 0.30);
                        }
                    }
                    blend_pixel(buf, off, pr, pg, pb, cov * base_a);
                } else if !is_dark && is_edge && d < 1.25 {
                    // Delicate etched alpine halo in light mode so white crystals read over bright sky
                    let rim_a = ((1.25 - d) / 0.70).clamp(0.0, 1.0) * 0.24 * cell_alpha;
                    blend_pixel(buf, off, rim[0], rim[1], rim[2], rim_a);
                } else if is_dark && spark > 0.12 && d < 1.25 {
                    // Tiny diamond twinkle halo on freshly frozen cells in dark mode
                    let glow_a = ((1.25 - d) / 0.70).clamp(0.0, 1.0) * 0.28 * spark * cell_alpha;
                    blend_pixel(buf, off, 236.0, 248.0, 255.0, glow_a);
                }
            }
        }
    }

    dim as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_rule_1_matches_oeis_a151723() {
        let mut s = PackardSlot::new();
        let mut counts = vec![s.init(11, 1 << 1, 1 << 1, 255, 0, 0, 0)];
        for _ in 0..11 {
            counts.push(s.step_once());
        }
        assert_eq!(counts, [1, 7, 13, 31, 37, 55, 85, 127, 133, 151, 181, 235]);
    }

    #[test]
    fn hex_closure_at_power_of_two_minus_one() {
        for &rule in &[1u8 << 1, (1 << 1) | (1 << 3), (1 << 1) | (1 << 4), (1 << 1) | (1 << 3) | (1 << 4)] {
            for &steps in &[7u8, 15u8] {
                let mut s = PackardSlot::new();
                s.init(steps, rule, rule, 255, 0, 0, 0);
                for _ in 0..steps {
                    s.step_once();
                }
                let n = steps as i32;
                for r in 0..=n {
                    let q = n - r;
                    let idx = PackardSlot::cell_idx(q, r);
                    assert!(s.froze[idx] >= 0, "rule={rule} steps={steps} q={q} r={r}");
                }
            }
        }
    }

    #[test]
    fn render_produces_visible_symmetric_pixels() {
        snow_reset_all();
        snow_init(0, 11, (1 << 1) | (1 << 3), 1 << 1, 6, 4, 0, 0);
        for _ in 0..7 {
            snow_step(0);
        }
        let dim = snow_render(0, 64, 1, 0.5, 0.0, 1.2) as usize;
        assert_eq!(dim, 64);
        let eng = snow();
        let mut opaque = 0usize;
        for i in 0..(dim * dim) {
            if eng.sprite_rgba[i * 4 + 3] > 20 {
                opaque += 1;
            }
        }
        assert!(opaque > 150, "expected rendered crystal pixels, got {opaque}");
    }
}
