#![allow(clippy::too_many_arguments)]

mod packard;

use std::f32::consts::PI;

const SOLID: u8 = 96;
const ORIGINAL: u8 = 1;
const RUBBLE: u8 = 2;
const TILE: usize = 16;

const P_DEBRIS: u8 = 0;
const P_SPARK: u8 = 1;
const P_SHELL: u8 = 2;
const P_SMOKE: u8 = 3;
const _P_FIRE: u8 = 4;

const SCORCH: [f32; 4] = [0.0, 0.30, 0.55, 0.80];
const CHAR_R: f32 = 26.0;
const CHAR_G: f32 = 12.0;
const CHAR_B: f32 = 8.0;

const MAX_PARTS: usize = 3600;
const MAX_DIRTY_TILES_OUT: usize = 8192;
const MAX_CHUNKS_OUT: usize = 16;
const CHUNK_DIM: usize = 6; // 6x6 pixel rigid body chunks

struct World {
    w: usize,
    h: usize,
    tw: usize,
    th: usize,
    alp: Vec<u8>,
    pal: Vec<u8>,
    shade: Vec<u8>,
    kind: Vec<u8>,
    ember: Vec<u8>,
    px32: Vec<u32>,
    tile_dirty: Vec<u8>,
    // Active ember & rubble tracking (sparse indices for O(active) per frame!)
    active_embers: Vec<u32>,
    active_rubble: Vec<u32>,
    // Palette RGB [16][3] and precomputed [16][4] RGB (0x00BBGGRR)
    palette_rgb: [[u8; 3]; 16],
    color_lut: [[u32; 4]; 16],
    // Dirty rect accumulated by WASM ops
    dirty_x0: i32,
    dirty_y0: i32,
    dirty_x1: i32,
    dirty_y1: i32,
    // Newly marked dirty tile IDs for JS sync
    dirty_tiles_out: Vec<u32>,
    // Extracted rigid-body pixel chunks staging buffer
    chunk_meta: [f32; MAX_CHUNKS_OUT * 6],
    chunk_pixels: [u32; MAX_CHUNKS_OUT * CHUNK_DIM * CHUNK_DIM],
    chunk_count: usize,
    // Scratch output floats / ints
    out_f32: [f32; 16],
    out_i32: [i32; 16],
    // RNG state
    rng: u32,
}

struct Particles {
    len: usize,
    ptype: Vec<u8>,
    x: Vec<f32>,
    y: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    life: Vec<f32>,
    max_life: Vec<f32>,
    size: Vec<f32>,
    pal: Vec<u8>,
    shade: Vec<u8>,
    color: Vec<u32>, // 0x00RRGGBB or 0 for default
    aux: Vec<u8>,    // bounces for SHELL
}

struct EtherField {
    w: usize,
    h: usize,
    field: Vec<f32>, // (w+1)*h*3
    rim: [f32; 96],
    in_xy: Vec<f32>,      // 2 * cap
    in_orb: Vec<u8>,      // cap
    out_xyvd: Vec<f32>,   // 4 * cap: x, y, visibility, depth
}

static mut WORLD: Option<World> = None;
static mut PARTS: Option<Particles> = None;
static mut ETHER: Option<EtherField> = None;

#[inline(always)]
fn world() -> &'static mut World {
    unsafe {
        let slot = std::ptr::addr_of_mut!(WORLD);
        if (*slot).is_none() {
            *slot = Some(World {
                w: 0,
                h: 0,
                tw: 0,
                th: 0,
                alp: Vec::new(),
                pal: Vec::new(),
                shade: Vec::new(),
                kind: Vec::new(),
                ember: Vec::new(),
                px32: Vec::new(),
                tile_dirty: Vec::new(),
                active_embers: Vec::with_capacity(2048),
                active_rubble: Vec::with_capacity(4096),
                palette_rgb: [[0; 3]; 16],
                color_lut: [[0; 4]; 16],
                dirty_x0: i32::MAX,
                dirty_y0: i32::MAX,
                dirty_x1: i32::MIN,
                dirty_y1: i32::MIN,
                dirty_tiles_out: Vec::with_capacity(1024),
                chunk_meta: [0.0; MAX_CHUNKS_OUT * 6],
                chunk_pixels: [0; MAX_CHUNKS_OUT * CHUNK_DIM * CHUNK_DIM],
                chunk_count: 0,
                out_f32: [0.0; 16],
                out_i32: [0; 16],
                rng: 0x9E37_79B9,
            });
        }
        (*slot).as_mut().unwrap()
    }
}

#[inline(always)]
fn parts() -> &'static mut Particles {
    unsafe {
        let slot = std::ptr::addr_of_mut!(PARTS);
        if (*slot).is_none() {
            *slot = Some(Particles {
                len: 0,
                ptype: vec![0; MAX_PARTS],
                x: vec![0.0; MAX_PARTS],
                y: vec![0.0; MAX_PARTS],
                vx: vec![0.0; MAX_PARTS],
                vy: vec![0.0; MAX_PARTS],
                life: vec![0.0; MAX_PARTS],
                max_life: vec![1.0; MAX_PARTS],
                size: vec![2.0; MAX_PARTS],
                pal: vec![0; MAX_PARTS],
                shade: vec![0; MAX_PARTS],
                color: vec![0; MAX_PARTS],
                aux: vec![0; MAX_PARTS],
            });
        }
        (*slot).as_mut().unwrap()
    }
}

#[inline(always)]
fn ether() -> &'static mut EtherField {
    unsafe {
        let slot = std::ptr::addr_of_mut!(ETHER);
        if (*slot).is_none() {
            *slot = Some(EtherField {
                w: 0,
                h: 0,
                field: Vec::new(),
                rim: [0.0; 96],
                in_xy: Vec::new(),
                in_orb: Vec::new(),
                out_xyvd: Vec::new(),
            });
        }
        (*slot).as_mut().unwrap()
    }
}

#[inline(always)]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = *state;
    if x == 0 {
        x = 0x6D2B_79F5;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

#[inline(always)]
fn rand_f32(state: &mut u32) -> f32 {
    (xorshift32(state) >> 8) as f32 * (1.0 / 16777216.0)
}

#[inline(always)]
fn rand_range(state: &mut u32, lo: f32, hi: f32) -> f32 {
    lo + rand_f32(state) * (hi - lo)
}

#[inline(always)]
fn hash2d(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393)
        ^ (y as u32).wrapping_mul(668265263)
        ^ seed.wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) >> 8) as f32 * (1.0 / 16777216.0)
}

impl World {
    #[inline(always)]
    fn mark_dirty(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        if x0 < self.dirty_x0 {
            self.dirty_x0 = x0;
        }
        if y0 < self.dirty_y0 {
            self.dirty_y0 = y0;
        }
        if x1 > self.dirty_x1 {
            self.dirty_x1 = x1;
        }
        if y1 > self.dirty_y1 {
            self.dirty_y1 = y1;
        }
    }

    #[inline(always)]
    fn mark_tile(&mut self, x: usize, y: usize) {
        let t = (y >> 4) * self.tw + (x >> 4);
        if t < self.tile_dirty.len() && self.tile_dirty[t] == 0 {
            self.tile_dirty[t] = 1;
            if self.dirty_tiles_out.len() < MAX_DIRTY_TILES_OUT {
                self.dirty_tiles_out.push(t as u32);
            }
        }
    }

    #[inline(always)]
    fn paint_idx(&mut self, i: usize) {
        let a = self.alp[i] as u32;
        if a == 0 {
            self.px32[i] = 0;
            return;
        }
        let p = (self.pal[i] as usize) & 15;
        let s = (self.shade[i] as usize) & 3;
        let e = self.ember[i];
        if e == 0 {
            self.px32[i] = (a << 24) | self.color_lut[p][s];
        } else {
            let base = self.color_lut[p][s];
            let br = (base & 0xFF) as f32;
            let bg = ((base >> 8) & 0xFF) as f32;
            let bb = ((base >> 16) & 0xFF) as f32;
            let t = e as f32 * (1.0 / 255.0);
            // Molten glow: white-yellow (t>0.7) -> fiery orange (t~0.4) -> deep red (t<0.4)
            let (er, eg, eb) = if t > 0.65 {
                let u = (t - 0.65) * (1.0 / 0.35);
                (255.0, 170.0 + u * 80.0, 40.0 + u * 160.0)
            } else {
                let u = t * (1.0 / 0.65);
                (170.0 + u * 85.0, 25.0 + u * 145.0, 8.0 + u * 32.0)
            };
            let blend = (t * 1.15).min(1.0);
            let r = (br + (er - br) * blend) as u32;
            let g = (bg + (eg - bg) * blend) as u32;
            let b = (bb + (eb - bb) * blend) as u32;
            self.px32[i] = (a << 24) | ((b & 0xFF) << 16) | ((g & 0xFF) << 8) | (r & 0xFF);
        }
    }

    #[inline(always)]
    fn solid_at(&self, x: i32, y: i32, site_floor: bool) -> bool {
        if y >= self.h as i32 {
            return site_floor;
        }
        if x < 0 || x >= self.w as i32 || y < 0 {
            return false;
        }
        self.alp[y as usize * self.w + x as usize] >= SOLID
    }

    #[inline(always)]
    fn is_surface(&self, x: i32, r: i32, site_floor: bool) -> bool {
        if r >= self.h as i32 {
            return site_floor;
        }
        if r < 0 || x < 0 || x >= self.w as i32 {
            return false;
        }
        let i = r as usize * self.w + x as usize;
        self.alp[i] >= SOLID && (r == 0 || self.alp[i - self.w] < SOLID)
    }

    fn settle_pixel(&mut self, x: f32, y: f32, p: u8, s: u8, spawn_fall: bool) -> bool {
        if self.w == 0 || self.h == 0 {
            return false;
        }
        let w = self.w as i32;
        let h = self.h as i32;
        let mut cx = (x.floor() as i32).clamp(0, w - 1);
        let mut cy = (y.floor() as i32).clamp(0, h - 1);

        for _ in 0..8 {
            if cy <= 0 || self.alp[cy as usize * self.w + cx as usize] == 0 {
                break;
            }
            cy -= 1;
        }
        if self.alp[cy as usize * self.w + cx as usize] != 0 {
            return false;
        }
        for _ in 0..40 {
            if cy + 1 >= h {
                break;
            }
            let below = (cy + 1) as usize * self.w;
            if self.alp[below + cx as usize] == 0 {
                break;
            }
            let d: i32 = if (xorshift32(&mut self.rng) & 1) == 0 { -1 } else { 1 };
            let nx1 = cx + d;
            let nx2 = cx - d;
            let row = cy as usize * self.w;
            if nx1 >= 0 && nx1 < w && self.alp[below + nx1 as usize] == 0 && self.alp[row + nx1 as usize] == 0 {
                cx = nx1;
            } else if nx2 >= 0 && nx2 < w && self.alp[below + nx2 as usize] == 0 && self.alp[row + nx2 as usize] == 0 {
                cx = nx2;
            } else {
                break;
            }
            cy += 1;
        }
        if cy + 1 < h && self.alp[(cy + 1) as usize * self.w + cx as usize] == 0 {
            if spawn_fall {
                push_particle(P_DEBRIS, cx as f32 + 0.5, cy as f32 + 0.5, 0.0, 0.0, 8.0, 8.0, 2.0, p, s, 0, 0);
            }
            return false;
        }
        let i = cy as usize * self.w + cx as usize;
        self.alp[i] = 255;
        self.pal[i] = p;
        self.shade[i] = s;
        self.kind[i] = RUBBLE;
        self.ember[i] = 0;
        self.paint_idx(i);
        self.mark_dirty(cx, cy, cx, cy);
        self.mark_tile(cx as usize, cy as usize);
        if self.active_rubble.len() < 24000 {
            self.active_rubble.push(i as u32);
        }
        true
    }
}

#[inline(always)]
fn push_particle(
    ptype: u8,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    max_life: f32,
    size: f32,
    pal: u8,
    shade: u8,
    color: u32,
    aux: u8,
) {
    let ps = parts();
    if ps.len >= MAX_PARTS {
        return;
    }
    let i = ps.len;
    ps.ptype[i] = ptype;
    ps.x[i] = x;
    ps.y[i] = y;
    ps.vx[i] = vx;
    ps.vy[i] = vy;
    ps.life[i] = life;
    ps.max_life[i] = max_life;
    ps.size[i] = size;
    ps.pal[i] = pal;
    ps.shade[i] = shade;
    ps.color[i] = color;
    ps.aux[i] = aux;
    ps.len = i + 1;
}

// ============================================================================
// Exported FFI — World Setup & Memory Pointers
// ============================================================================

#[no_mangle]
pub extern "C" fn init_world(w: usize, h: usize) {
    let wld = world();
    let n = w * h;
    wld.w = w;
    wld.h = h;
    wld.tw = (w + TILE - 1) / TILE;
    wld.th = (h + TILE - 1) / TILE;
    wld.alp.clear();
    wld.alp.resize(n, 0);
    wld.pal.clear();
    wld.pal.resize(n, 0);
    wld.shade.clear();
    wld.shade.resize(n, 0);
    wld.kind.clear();
    wld.kind.resize(n, 0);
    wld.ember.clear();
    wld.ember.resize(n, 0);
    wld.px32.clear();
    wld.px32.resize(n, 0);
    wld.tile_dirty.clear();
    wld.tile_dirty.resize(wld.tw * wld.th, 0);
    wld.active_embers.clear();
    wld.active_rubble.clear();
    wld.dirty_tiles_out.clear();
    wld.dirty_x0 = i32::MAX;
    wld.dirty_y0 = i32::MAX;
    wld.dirty_x1 = i32::MIN;
    wld.dirty_y1 = i32::MIN;
}

#[no_mangle]
pub extern "C" fn clear_active_effects() {
    let wld = world();
    for &idx in &wld.active_embers {
        let i = idx as usize;
        if i < wld.ember.len() {
            wld.ember[i] = 0;
        }
    }
    wld.active_embers.clear();
    wld.active_rubble.clear();
}

#[no_mangle]
pub extern "C" fn scan_active_rubble() {
    let wld = world();
    wld.active_rubble.clear();
    for (i, &k) in wld.kind.iter().enumerate() {
        if k == RUBBLE && wld.alp[i] != 0 {
            if wld.active_rubble.len() < 24000 {
                wld.active_rubble.push(i as u32);
            } else {
                break;
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn settle_one(x: f32, y: f32, p: u8, s: u8) -> i32 {
    if world().settle_pixel(x, y, p, s, true) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn set_palette_entry(idx: usize, r: u8, g: u8, b: u8) {
    if idx >= 16 {
        return;
    }
    let wld = world();
    wld.palette_rgb[idx] = [r, g, b];
    for s in 0..4 {
        let k = SCORCH[s];
        let mr = (r as f32 + (CHAR_R - r as f32) * k) as u32;
        let mg = (g as f32 + (CHAR_G - g as f32) * k) as u32;
        let mb = (b as f32 + (CHAR_B - b as f32) * k) as u32;
        wld.color_lut[idx][s] = ((mb & 0xFF) << 16) | ((mg & 0xFF) << 8) | (mr & 0xFF);
    }
}

#[no_mangle] pub extern "C" fn ptr_alp() -> *mut u8 { world().alp.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_pal() -> *mut u8 { world().pal.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_shade() -> *mut u8 { world().shade.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_kind() -> *mut u8 { world().kind.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_ember() -> *mut u8 { world().ember.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_px32() -> *mut u32 { world().px32.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_tile_dirty() -> *mut u8 { world().tile_dirty.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_dirty_tiles_out() -> *const u32 { world().dirty_tiles_out.as_ptr() }
#[no_mangle] pub extern "C" fn len_dirty_tiles_out() -> usize { world().dirty_tiles_out.len() }
#[no_mangle] pub extern "C" fn clear_dirty_tiles_out() { world().dirty_tiles_out.clear(); }
#[no_mangle] pub extern "C" fn ptr_out_f32() -> *const f32 { world().out_f32.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_out_i32() -> *const i32 { world().out_i32.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_chunk_meta() -> *const f32 { world().chunk_meta.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_chunk_pixels() -> *const u32 { world().chunk_pixels.as_ptr() }

#[no_mangle]
pub extern "C" fn consume_dirty_rect() -> i32 {
    let wld = world();
    if wld.dirty_x1 < wld.dirty_x0 {
        return 0;
    }
    wld.out_i32[0] = wld.dirty_x0;
    wld.out_i32[1] = wld.dirty_y0;
    wld.out_i32[2] = wld.dirty_x1;
    wld.out_i32[3] = wld.dirty_y1;
    wld.dirty_x0 = i32::MAX;
    wld.dirty_y0 = i32::MAX;
    wld.dirty_x1 = i32::MIN;
    wld.dirty_y1 = i32::MIN;
    1
}

#[no_mangle]
pub extern "C" fn repaint_all() {
    let wld = world();
    let n = wld.px32.len();
    for i in 0..n {
        wld.paint_idx(i);
    }
}

#[no_mangle]
pub extern "C" fn paint_cell_idx(i: usize) {
    let wld = world();
    if i < wld.px32.len() {
        wld.paint_idx(i);
    }
}

// ============================================================================
// Exported FFI — Collision & Raycasting
// ============================================================================

#[no_mangle]
pub extern "C" fn trace_ray(x0: f32, y0: f32, x1: f32, y1: f32, site_floor: u32) -> i32 {
    let wld = world();
    let sf = site_floor != 0;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    let inv = 1.0 / steps as f32;
    for i in 0..=steps {
        let t = i as f32 * inv;
        let x = x0 + dx * t;
        let y = y0 + dy * t;
        if wld.solid_at(x.floor() as i32, y.floor() as i32, sf) {
            wld.out_f32[0] = x;
            wld.out_f32[1] = y;
            return 1;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn surface_between(px: f32, from_r: i32, to_r: i32, half_w: f32, site_floor: u32) -> i32 {
    let wld = world();
    let sf = site_floor != 0;
    let f = from_r.max(0);
    let t = to_r.min(wld.h as i32);
    let c0 = ((px - half_w).floor() as i32).max(0);
    let c1 = ((px + half_w).floor() as i32).min(wld.w as i32 - 1);
    for r in f..=t {
        for c in c0..=c1 {
            if wld.is_surface(c, r, sf) {
                return r;
            }
        }
    }
    -1
}

#[no_mangle]
pub extern "C" fn ground_under(px: f32, py: f32, half_w: f32, step_up: i32, step_down: i32, site_floor: u32) -> i32 {
    let wld = world();
    let sf = site_floor != 0;
    let y = py.round() as i32;
    let c0 = ((px - half_w).floor() as i32).max(0);
    let c1 = ((px + half_w).floor() as i32).min(wld.w as i32 - 1);
    let mut best = i32::MAX;
    for c in c0..=c1 {
        let mut r = i32::MAX;
        if wld.solid_at(c, y, sf) {
            let mut top = y;
            while top > y - step_up && wld.solid_at(c, top - 1, sf) {
                top -= 1;
            }
            if !wld.solid_at(c, top - 1, sf) {
                r = top;
            }
        } else {
            for k in (y + 1)..=(y + step_down) {
                if wld.solid_at(c, k, sf) {
                    r = k;
                    break;
                }
            }
        }
        if r < best {
            best = r;
        }
    }
    if best == i32::MAX { -1 } else { best }
}

#[no_mangle]
pub extern "C" fn feet_in_solid(px: f32, py: f32, half_w: f32) -> i32 {
    let wld = world();
    let r = py.floor() as i32;
    if r >= wld.h as i32 {
        return 0;
    }
    let c0 = ((px - half_w).floor() as i32).max(0);
    let c1 = ((px + half_w).floor() as i32).min(wld.w as i32 - 1);
    let y0 = (r - 1).max(0);
    let y1 = (r + 1).min(wld.h as i32 - 1);
    for y in y0..=y1 {
        let row = y as usize * wld.w;
        for c in c0..=c1 {
            if wld.alp[row + c as usize] >= SOLID {
                return 1;
            }
        }
    }
    0
}

// ============================================================================
// Exported FFI — Destruction, Rigid Chunks, Cracks, Embers & Live Rubble
// ============================================================================

#[no_mangle]
pub extern "C" fn extract_chunks(cx: f32, cy: f32, r: f32, speed: f32, max_chunks: usize, seed: u32) -> usize {
    let wld = world();
    wld.chunk_count = 0;
    if wld.w == 0 || wld.h == 0 || r < 8.0 {
        return 0;
    }
    let cap = max_chunks.min(MAX_CHUNKS_OUT);
    let mut rng = seed ^ 0x51F1_5E1D;
    let w = wld.w as i32;
    let h = wld.h as i32;

    // Sample candidate 6x6 blocks in the blast zone (outer band preserves recognizable letter shapes!)
    let mut attempts = 0;
    while wld.chunk_count < cap && attempts < cap * 6 {
        attempts += 1;
        let ang = rand_range(&mut rng, 0.0, PI * 2.0);
        let rad = rand_range(&mut rng, r * 0.15, r * 0.92);
        let bx = (cx + ang.cos() * rad) as i32 - (CHUNK_DIM as i32 / 2);
        let by = (cy + ang.sin() * rad) as i32 - (CHUNK_DIM as i32 / 2);
        if bx < 0 || by < 0 || bx + CHUNK_DIM as i32 > w || by + CHUNK_DIM as i32 > h {
            continue;
        }
        let mut solid_cnt = 0usize;
        for py in 0..CHUNK_DIM {
            let row = (by as usize + py) * wld.w + bx as usize;
            for px in 0..CHUNK_DIM {
                if wld.alp[row + px] >= SOLID {
                    solid_cnt += 1;
                }
            }
        }
        if solid_cnt < 7 {
            continue;
        }

        // Extract pixels into chunk staging buffer and clear them from world
        let ci = wld.chunk_count;
        let base_pix = ci * CHUNK_DIM * CHUNK_DIM;
        let mut orig_removed = 0i32;
        for py in 0..CHUNK_DIM {
            let gy = by as usize + py;
            let row = gy * wld.w + bx as usize;
            for px in 0..CHUNK_DIM {
                let gx = bx as usize + px;
                let idx = row + px;
                let a = wld.alp[idx];
                if a >= 32 {
                    let p = (wld.pal[idx] as usize) & 15;
                    let s = ((wld.shade[idx] as usize) + 1).min(3);
                    wld.chunk_pixels[base_pix + py * CHUNK_DIM + px] = (a as u32) << 24 | wld.color_lut[p][s];
                    if a >= SOLID && wld.kind[idx] == ORIGINAL {
                        orig_removed += 1;
                    }
                    wld.alp[idx] = 0;
                    wld.pal[idx] = 0;
                    wld.shade[idx] = 0;
                    wld.kind[idx] = 0;
                    wld.ember[idx] = 0;
                    wld.px32[idx] = 0;
                    wld.mark_tile(gx, gy);
                } else {
                    wld.chunk_pixels[base_pix + py * CHUNK_DIM + px] = 0;
                }
            }
        }
        wld.mark_dirty(bx, by, bx + CHUNK_DIM as i32 - 1, by + CHUNK_DIM as i32 - 1);

        let mx = bx as f32 + CHUNK_DIM as f32 * 0.5;
        let my = by as f32 + CHUNK_DIM as f32 * 0.5;
        let dx = mx - cx;
        let dy = my - cy;
        let d = (dx * dx + dy * dy).sqrt().max(1.0);
        let spd = speed * rand_range(&mut rng, 0.45, 1.05);
        let vx = (dx / d) * spd + rand_range(&mut rng, -55.0, 55.0);
        let vy = (dy / d) * spd - rand_range(&mut rng, 80.0, 220.0);
        let spin = rand_range(&mut rng, -14.0, 14.0);

        let meta = ci * 6;
        wld.chunk_meta[meta] = mx;
        wld.chunk_meta[meta + 1] = my;
        wld.chunk_meta[meta + 2] = vx;
        wld.chunk_meta[meta + 3] = vy;
        wld.chunk_meta[meta + 4] = spin;
        wld.chunk_meta[meta + 5] = orig_removed as f32;
        wld.chunk_count += 1;
    }
    wld.chunk_count
}

#[no_mangle]
pub extern "C" fn carve_disc(
    cx: f32,
    cy: f32,
    r: f32,
    scorch: f32,
    debris_prob: f32,
    speed: f32,
    has_dir: u32,
    fx: f32,
    fy: f32,
    jagged: f32,
    seed: u32,
    max_particles: usize,
) -> i32 {
    let wld = world();
    if wld.w == 0 || wld.h == 0 {
        wld.out_i32[0] = 0;
        wld.out_i32[1] = 0;
        return 0;
    }
    wld.rng ^= seed.wrapping_mul(0x9E37_79B9);
    let pad = if jagged > 0.0 { r * 0.22 } else { 0.0 };
    let rr = r + scorch + pad;
    let x0 = ((cx - rr).floor() as i32).max(0);
    let x1 = ((cx + rr).ceil() as i32).min(wld.w as i32 - 1);
    let y0 = ((cy - rr).floor() as i32).max(0);
    let y1 = ((cy + rr).ceil() as i32).min(wld.h as i32 - 1);
    if x0 > x1 || y0 > y1 {
        wld.out_i32[0] = 0;
        wld.out_i32[1] = 0;
        return 0;
    }

    let mut hits = 0i32;
    let mut orig_removed = 0i32;
    let has_scorch = scorch > 0.0;
    let ps_cap = max_particles.min(MAX_PARTS);

    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cy;
        let row = y as usize * wld.w;
        for x in x0..=x1 {
            let i = row + x as usize;
            let a = wld.alp[i];
            if a == 0 {
                continue;
            }
            let dx = x as f32 + 0.5 - cx;
            let d2 = dx * dx + dy * dy;
            // Subtle organic jaggedness on blast craters
            let local_r = if jagged > 0.0 {
                let n = hash2d(x >> 1, y >> 1, seed) - 0.5;
                r * (1.0 + n * jagged)
            } else {
                r
            };
            let lr2 = local_r * local_r;
            if d2 <= lr2 {
                if a >= SOLID {
                    hits += 1;
                    if wld.kind[i] == ORIGINAL {
                        orig_removed += 1;
                    }
                    if parts().len < ps_cap && rand_f32(&mut wld.rng) < debris_prob {
                        let v = speed * rand_range(&mut wld.rng, 0.3, 1.0);
                        let (vx, vy) = if has_dir == 0 {
                            let d = d2.sqrt().max(1.0);
                            (
                                dx / d * v + rand_range(&mut wld.rng, -35.0, 35.0),
                                dy / d * v - rand_range(&mut wld.rng, 60.0, 190.0),
                            )
                        } else {
                            (
                                fx * v + rand_range(&mut wld.rng, -0.5, 0.5) * speed,
                                fy * v - rand_range(&mut wld.rng, 40.0, 140.0),
                            )
                        };
                        push_particle(
                            P_DEBRIS,
                            x as f32 + 0.5,
                            y as f32 + 0.5,
                            vx,
                            vy,
                            8.0,
                            8.0,
                            2.0,
                            wld.pal[i],
                            wld.shade[i],
                            0,
                            0,
                        );
                    }
                }
                wld.alp[i] = 0;
                wld.pal[i] = 0;
                wld.shade[i] = 0;
                wld.kind[i] = 0;
                wld.ember[i] = 0;
                wld.px32[i] = 0;
                wld.mark_tile(x as usize, y as usize);
            } else if has_scorch {
                let outer = local_r + scorch;
                if d2 <= outer * outer {
                    let inner = local_r + scorch * 0.5;
                    let add = if d2 <= inner * inner { 2 } else { 1 };
                    let ns = (wld.shade[i] + add).min(3);
                    if ns != wld.shade[i] {
                        wld.shade[i] = ns;
                    }
                    // Ignite glowing molten embers along inner crater rim
                    if d2 <= inner * inner && a >= SOLID {
                        let heat = (160.0 + rand_f32(&mut wld.rng) * 95.0) as u8;
                        if wld.ember[i] == 0 && wld.active_embers.len() < 8000 {
                            wld.active_embers.push(i as u32);
                        }
                        if heat > wld.ember[i] {
                            wld.ember[i] = heat;
                        }
                    }
                    wld.paint_idx(i);
                    wld.mark_tile(x as usize, y as usize);
                }
            }
        }
    }

    // Radial fracture stress cracks for large blasts (r >= 16)
    if r >= 16.0 && hits > 12 {
        let crack_count = ((r * 0.25) as i32).clamp(4, 10);
        for k in 0..crack_count {
            let base_ang = (k as f32 / crack_count as f32) * PI * 2.0 + rand_range(&mut wld.rng, -0.25, 0.25);
            let mut px = cx + base_ang.cos() * (r * 0.92);
            let mut py = cy + base_ang.sin() * (r * 0.92);
            let mut ang = base_ang;
            let crack_len = (r * rand_range(&mut wld.rng, 0.35, 0.72)) as i32;
            for step in 0..crack_len {
                px += ang.cos();
                py += ang.sin();
                if step % 3 == 0 {
                    ang += rand_range(&mut wld.rng, -0.35, 0.35);
                }
                let gx = px as i32;
                let gy = py as i32;
                if gx < 0 || gy < 0 || gx >= wld.w as i32 || gy >= wld.h as i32 {
                    break;
                }
                let idx = gy as usize * wld.w + gx as usize;
                if wld.alp[idx] >= SOLID {
                    if step < crack_len / 2 {
                        if wld.kind[idx] == ORIGINAL {
                            orig_removed += 1;
                        }
                        wld.alp[idx] = 0;
                        wld.pal[idx] = 0;
                        wld.shade[idx] = 0;
                        wld.kind[idx] = 0;
                        wld.ember[idx] = 0;
                        wld.px32[idx] = 0;
                    } else {
                        wld.shade[idx] = 3;
                        if wld.ember[idx] == 0 && wld.active_embers.len() < 8000 {
                            wld.active_embers.push(idx as u32);
                        }
                        wld.ember[idx] = wld.ember[idx].max(140);
                        wld.paint_idx(idx);
                    }
                    wld.mark_tile(gx as usize, gy as usize);
                    wld.mark_dirty(gx, gy, gx, gy);
                }
            }
        }
    }

    wld.mark_dirty(x0, y0, x1, y1);
    wld.out_i32[0] = hits;
    wld.out_i32[1] = orig_removed;
    hits
}

/// Single-pass analytic railgun beam carve (replaces ~2000 JS carve() calls per shot!)
#[no_mangle]
pub extern "C" fn carve_beam(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    hole: f32,
    debris_prob: f32,
    speed: f32,
    seed: u32,
    max_particles: usize,
) -> i32 {
    let wld = world();
    if wld.w == 0 || wld.h == 0 {
        wld.out_i32[0] = 0;
        wld.out_i32[1] = 0;
        return 0;
    }
    wld.rng ^= seed.wrapping_mul(0x85EB_CA6B);
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let scorch_r = hole + 2.5;
    let h2 = hole * hole;
    let s2 = scorch_r * scorch_r;
    let ps_cap = max_particles.min(MAX_PARTS);

    let mut hits = 0i32;
    let mut orig_removed = 0i32;

    // Walk along beam in 24px coarse segments so we only scan a tight bounding box around the line
    let seg_len = 24.0;
    let segs = ((len / seg_len).ceil() as i32).max(1);
    let pad = scorch_r.ceil() as i32 + 1;
    let w = wld.w as i32;
    let h = wld.h as i32;

    for s in 0..segs {
        let t0 = (s as f32 * seg_len).min(len);
        let t1 = ((s + 1) as f32 * seg_len).min(len);
        let ax = x0 + ux * t0;
        let ay = y0 + uy * t0;
        let bx = x0 + ux * t1;
        let by = y0 + uy * t1;
        let bx0 = (ax.min(bx).floor() as i32 - pad).max(0);
        let bx1 = (ax.max(bx).ceil() as i32 + pad).min(w - 1);
        let by0 = (ay.min(by).floor() as i32 - pad).max(0);
        let by1 = (ay.max(by).ceil() as i32 + pad).min(h - 1);
        if bx0 > bx1 || by0 > by1 {
            continue;
        }
        let mut any_dirty = false;
        for py in by0..=by1 {
            let ry = py as f32 + 0.5 - y0;
            let row = py as usize * wld.w;
            for px in bx0..=bx1 {
                let idx = row + px as usize;
                let a = wld.alp[idx];
                if a == 0 {
                    continue;
                }
                let rx = px as f32 + 0.5 - x0;
                let proj = (rx * ux + ry * uy).clamp(0.0, len);
                let cx = rx - ux * proj;
                let cy = ry - uy * proj;
                let d2 = cx * cx + cy * cy;
                if d2 <= h2 {
                    any_dirty = true;
                    if a >= SOLID {
                        hits += 1;
                        if wld.kind[idx] == ORIGINAL {
                            orig_removed += 1;
                        }
                        if parts().len < ps_cap && rand_f32(&mut wld.rng) < debris_prob {
                            let side = if (xorshift32(&mut wld.rng) & 1) == 0 { 1.0 } else { -1.0 };
                            let v = speed * rand_range(&mut wld.rng, 0.35, 1.0);
                            push_particle(
                                P_DEBRIS,
                                px as f32 + 0.5,
                                py as f32 + 0.5,
                                nx * side * v + rand_range(&mut wld.rng, -45.0, 45.0),
                                ny * side * v - rand_range(&mut wld.rng, 40.0, 140.0),
                                7.0,
                                7.0,
                                2.0,
                                wld.pal[idx],
                                wld.shade[idx],
                                0,
                                0,
                            );
                        }
                    }
                    wld.alp[idx] = 0;
                    wld.pal[idx] = 0;
                    wld.shade[idx] = 0;
                    wld.kind[idx] = 0;
                    wld.ember[idx] = 0;
                    wld.px32[idx] = 0;
                    wld.mark_tile(px as usize, py as usize);
                } else if d2 <= s2 && a >= SOLID {
                    any_dirty = true;
                    wld.shade[idx] = (wld.shade[idx] + 2).min(3);
                    if wld.ember[idx] == 0 && wld.active_embers.len() < 8000 {
                        wld.active_embers.push(idx as u32);
                    }
                    wld.ember[idx] = 230;
                    wld.paint_idx(idx);
                    wld.mark_tile(px as usize, py as usize);
                }
            }
        }
        if any_dirty {
            wld.mark_dirty(bx0, by0, bx1, by1);
        }
    }

    wld.out_i32[0] = hits;
    wld.out_i32[1] = orig_removed;
    hits
}

/// Cool active molten embers & cascade unsupported rubble downward in real time!
#[no_mangle]
pub extern "C" fn step_world_effects(cool_step: u8, rubble_budget: usize, site_floor: u32) -> i32 {
    let wld = world();
    if wld.w == 0 || wld.h == 0 {
        return 0;
    }
    let sf = site_floor != 0;
    let w = wld.w;
    let h = wld.h;
    let mut updated = 0i32;

    // 1. Cool active embers
    let mut i = 0;
    while i < wld.active_embers.len() {
        let idx = wld.active_embers[i] as usize;
        if idx >= wld.ember.len() || wld.alp[idx] == 0 || wld.ember[idx] == 0 {
            wld.active_embers.swap_remove(i);
            continue;
        }
        let e = wld.ember[idx].saturating_sub(cool_step);
        wld.ember[idx] = e;
        wld.paint_idx(idx);
        let x = (idx % w) as i32;
        let y = (idx / w) as i32;
        wld.mark_dirty(x, y, x, y);
        updated += 1;
        if e == 0 {
            wld.active_embers.swap_remove(i);
        } else {
            i += 1;
        }
    }

    // 2. Cascade unsupported rubble (cellular sand avalanche when floor is blown away!)
    let mut moved = 0usize;
    let mut r = 0;
    while r < wld.active_rubble.len() && moved < rubble_budget {
        let idx = wld.active_rubble[r] as usize;
        if idx >= wld.kind.len() || wld.kind[idx] != RUBBLE || wld.alp[idx] == 0 {
            wld.active_rubble.swap_remove(r);
            continue;
        }
        let x = idx % w;
        let y = idx / w;
        if y + 1 >= h {
            if !sf {
                // In sky/shell, rubble falls off the bottom into the void
                wld.alp[idx] = 0;
                wld.pal[idx] = 0;
                wld.shade[idx] = 0;
                wld.kind[idx] = 0;
                wld.px32[idx] = 0;
                wld.mark_dirty(x as i32, y as i32, x as i32, y as i32);
                wld.active_rubble.swap_remove(r);
                updated += 1;
                moved += 1;
            } else {
                r += 1;
            }
            continue;
        }
        let below = idx + w;
        if wld.alp[below] == 0 {
            // Unsupported! If 3+ empty pixels below, launch as dynamic falling DEBRIS particle for fluid avalanche!
            let deep_air = y + 3 < h && wld.alp[idx + w * 2] == 0 && wld.alp[idx + w * 3] == 0;
            let p = wld.pal[idx];
            let s = wld.shade[idx];
            wld.alp[idx] = 0;
            wld.pal[idx] = 0;
            wld.shade[idx] = 0;
            wld.kind[idx] = 0;
            wld.px32[idx] = 0;
            wld.mark_dirty(x as i32, y as i32, x as i32, y as i32);
            wld.mark_tile(x, y);
            if deep_air && parts().len < MAX_PARTS - 64 {
                push_particle(
                    P_DEBRIS,
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    rand_range(&mut wld.rng, -18.0, 18.0),
                    rand_range(&mut wld.rng, 10.0, 45.0),
                    6.0,
                    6.0,
                    2.0,
                    p,
                    s,
                    0,
                    0,
                );
                wld.active_rubble.swap_remove(r);
            } else {
                // Drop 1px down
                wld.alp[below] = 255;
                wld.pal[below] = p;
                wld.shade[below] = s;
                wld.kind[below] = RUBBLE;
                wld.paint_idx(below);
                wld.mark_dirty(x as i32, (y + 1) as i32, x as i32, (y + 1) as i32);
                wld.mark_tile(x, y + 1);
                wld.active_rubble[r] = below as u32;
                r += 1;
            }
            moved += 1;
            updated += 1;
        } else {
            // Try diagonal slide if steep unstable pile
            let dir: i32 = if (xorshift32(&mut wld.rng) & 1) == 0 { -1 } else { 1 };
            let nx = x as i32 + dir;
            if nx >= 0 && nx < w as i32 {
                let diag = (y + 1) * w + nx as usize;
                let side = y * w + nx as usize;
                if wld.alp[diag] == 0 && wld.alp[side] == 0 {
                    let p = wld.pal[idx];
                    let s = wld.shade[idx];
                    wld.alp[idx] = 0;
                    wld.pal[idx] = 0;
                    wld.shade[idx] = 0;
                    wld.kind[idx] = 0;
                    wld.px32[idx] = 0;
                    wld.alp[diag] = 255;
                    wld.pal[diag] = p;
                    wld.shade[diag] = s;
                    wld.kind[diag] = RUBBLE;
                    wld.paint_idx(diag);
                    wld.mark_dirty(x.min(nx as usize) as i32, y as i32, x.max(nx as usize) as i32, (y + 1) as i32);
                    wld.mark_tile(x, y);
                    wld.mark_tile(nx as usize, y + 1);
                    wld.active_rubble[r] = diag as u32;
                    moved += 1;
                    updated += 1;
                }
            }
            r += 1;
        }
    }
    updated
}

// ============================================================================
// Exported FFI — Particle System (Zero-GC Flat SoA in Linear Memory)
// ============================================================================

#[no_mangle] pub extern "C" fn parts_len() -> usize { parts().len }
#[no_mangle] pub extern "C" fn parts_clear() { parts().len = 0; }
#[no_mangle] pub extern "C" fn ptr_p_type() -> *const u8 { parts().ptype.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_x() -> *const f32 { parts().x.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_y() -> *const f32 { parts().y.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_vx() -> *mut f32 { parts().vx.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_vy() -> *mut f32 { parts().vy.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_life() -> *const f32 { parts().life.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_max() -> *const f32 { parts().max_life.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_size() -> *const f32 { parts().size.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_pal() -> *const u8 { parts().pal.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_shade() -> *const u8 { parts().shade.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_p_color() -> *const u32 { parts().color.as_ptr() }

#[no_mangle]
pub extern "C" fn spawn_particle(
    ptype: u8,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    max_life: f32,
    size: f32,
    pal: u8,
    shade: u8,
    color: u32,
) {
    push_particle(ptype, x, y, vx, vy, life, max_life, size, pal, shade, color, 0);
}

#[no_mangle]
pub extern "C" fn blast_particles(x: f32, y: f32, reach: f32) {
    let ps = parts();
    let r2 = reach * reach;
    for i in 0..ps.len {
        if ps.ptype[i] != P_DEBRIS {
            continue;
        }
        let dx = ps.x[i] - x;
        let dy = ps.y[i] - y;
        let d2 = dx * dx + dy * dy;
        if d2 < r2 {
            let d = d2.sqrt().max(1.0);
            let f = (1.0 - d / reach) * 520.0;
            ps.vx[i] += dx / d * f;
            ps.vy[i] += dy / d * f;
        }
    }
}

#[no_mangle]
pub extern "C" fn step_particles(dt: f32, grav: f32, wind: f32, max_fall: f32, site_floor: u32) -> i32 {
    let wld = world();
    let ps = parts();
    let sf = site_floor != 0;
    let w = wld.w as f32;
    let h = wld.h as f32;
    let drag = (-dt * 3.0).exp();
    let mut clinks = 0i32;

    let mut i = ps.len;
    while i > 0 {
        i -= 1;
        ps.life[i] -= dt;
        let mut dead = ps.life[i] <= 0.0;
        let pt = ps.ptype[i];
        if !dead {
            if pt == P_DEBRIS {
                let vy = (ps.vy[i] + grav * dt).min(max_fall);
                ps.vy[i] = vy;
                let nx = ps.x[i] + ps.vx[i] * dt;
                let ny = ps.y[i] + vy * dt;
                if nx < 0.0 || nx >= w || ny > h + 20.0 {
                    dead = true;
                } else {
                    // Inline DDA trace
                    let dx = nx - ps.x[i];
                    let dy = ny - ps.y[i];
                    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
                    let inv = 1.0 / steps as f32;
                    let mut hit = false;
                    let mut hx = nx;
                    let mut hy = ny;
                    for s in 0..=steps {
                        let t = s as f32 * inv;
                        let tx = ps.x[i] + dx * t;
                        let ty = ps.y[i] + dy * t;
                        if wld.solid_at(tx.floor() as i32, ty.floor() as i32, sf) {
                            hit = true;
                            hx = tx;
                            hy = ty;
                            break;
                        }
                    }
                    if hit && vy < 0.0 {
                        ps.vy[i] = 0.0;
                        ps.vx[i] *= 0.5;
                    } else if hit {
                        let d = (ps.vx[i] * ps.vx[i] + vy * vy).sqrt().max(1.0);
                        wld.settle_pixel(hx - ps.vx[i] / d, hy - vy / d, ps.pal[i], ps.shade[i], true);
                        dead = true;
                    } else {
                        ps.x[i] = nx;
                        ps.y[i] = ny;
                    }
                }
            } else if pt == P_SHELL {
                ps.vy[i] += grav * dt;
                let nx = ps.x[i] + ps.vx[i] * dt;
                let ny = ps.y[i] + ps.vy[i] * dt;
                if wld.solid_at(nx.floor() as i32, ny.floor() as i32, sf) && ps.vy[i] > 0.0 {
                    if ps.aux[i] < 2 {
                        ps.aux[i] += 1;
                        clinks += 1;
                    }
                    ps.vy[i] = -ps.vy[i] * 0.35;
                    ps.vx[i] *= 0.5;
                } else {
                    ps.x[i] = nx;
                    ps.y[i] = ny;
                }
            } else if pt == P_SPARK {
                ps.vy[i] += grav * 0.4 * dt;
                ps.x[i] += ps.vx[i] * dt;
                ps.y[i] += ps.vy[i] * dt;
            } else {
                // SMOKE or FIRE
                if pt == P_SMOKE {
                    ps.vx[i] += (wind * 0.5 - ps.vx[i]) * dt;
                    ps.size[i] += dt * 6.0;
                }
                ps.vx[i] *= drag;
                ps.vy[i] = ps.vy[i] * drag - (if pt == P_SMOKE { 30.0 } else { 10.0 }) * dt;
                ps.x[i] += ps.vx[i] * dt;
                ps.y[i] += ps.vy[i] * dt;
            }
        }
        if dead {
            let last = ps.len - 1;
            if i != last {
                ps.ptype[i] = ps.ptype[last];
                ps.x[i] = ps.x[last];
                ps.y[i] = ps.y[last];
                ps.vx[i] = ps.vx[last];
                ps.vy[i] = ps.vy[last];
                ps.life[i] = ps.life[last];
                ps.max_life[i] = ps.max_life[last];
                ps.size[i] = ps.size[last];
                ps.pal[i] = ps.pal[last];
                ps.shade[i] = ps.shade[last];
                ps.color[i] = ps.color[last];
                ps.aux[i] = ps.aux[last];
            }
            ps.len = last;
        }
    }
    clinks
}

// ============================================================================
// Exported FFI — Ether Globe & Semantic Batch Projection
// ============================================================================

#[inline(always)]
fn ether_wrap(v: f32, period: f32) -> f32 {
    ((v + period * 0.5).rem_euclid(period)) - period * 0.5
}

#[no_mangle]
pub extern "C" fn ether_alloc_density(w: usize, h: usize) -> *mut f32 {
    let ef = ether();
    ef.w = w;
    ef.h = h;
    ef.field.clear();
    ef.field.resize((w + 1) * h * 3, 0.0);
    ef.field.as_mut_ptr()
}

#[no_mangle]
pub extern "C" fn ether_alloc_batch(cap: usize) {
    let ef = ether();
    ef.in_xy.resize(cap * 2, 0.0);
    ef.in_orb.resize(cap, 0);
    ef.out_xyvd.resize(cap * 4, 0.0);
}

#[no_mangle] pub extern "C" fn ptr_ether_in_xy() -> *mut f32 { ether().in_xy.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_ether_in_orb() -> *mut u8 { ether().in_orb.as_mut_ptr() }
#[no_mangle] pub extern "C" fn ptr_ether_out_xyvd() -> *const f32 { ether().out_xyvd.as_ptr() }
#[no_mangle] pub extern "C" fn ptr_ether_rim() -> *const f32 { ether().rim.as_ptr() }

#[inline(always)]
fn earth_warp(ef: &EtherField, x: f32, y: f32, s: f32) -> (f32, f32, f32) {
    let raw_lat = -y / s * PI;
    let flip = if raw_lat.cos() < 0.0 { PI } else { 0.0 };
    let lon = ether_wrap(x / s * PI + flip, PI * 2.0);
    let lat = raw_lat.sin().asin();
    let u = (lon / (PI * 2.0) + 0.5) * ef.w as f32;
    let v = (lat / PI + 0.5) * (ef.h - 1) as f32;
    let c = (u.floor() as usize).min(ef.w - 1);
    let r = (v.floor() as usize).min(ef.h - 2);
    let fx = u - c as f32;
    let fy = v - r as f32;
    let stride = (ef.w + 1) * 3;
    let base = (r * (ef.w + 1) + c) * 3;
    let a = &ef.field;
    let s0 = (a[base] * (1.0 - fx) + a[base + 3] * fx) * (1.0 - fy)
        + (a[base + stride] * (1.0 - fx) + a[base + stride + 3] * fx) * fy;
    let s1 = (a[base + 1] * (1.0 - fx) + a[base + 4] * fx) * (1.0 - fy)
        + (a[base + stride + 1] * (1.0 - fx) + a[base + stride + 4] * fx) * fy;
    let s2 = (a[base + 2] * (1.0 - fx) + a[base + 5] * fx) * (1.0 - fy)
        + (a[base + stride + 2] * (1.0 - fx) + a[base + stride + 5] * fx) * fy;
    (lon + s0, (lat + s1).clamp(-PI * 0.5, PI * 0.5), s2)
}

#[inline(always)]
fn earth_screen_pt(
    ef: &EtherField,
    x: f32,
    y: f32,
    orbital: bool,
    s: f32,
    cx: f32,
    p_lon: f32,
    p_sin: f32,
    p_cos: f32,
    radius: f32,
    vw: f32,
    vh: f32,
) -> (f32, f32, f32, f32) {
    if orbital {
        let a = x / s * PI * 2.0 - cx / s * PI;
        return (
            vw * 0.5 + a.sin() * radius * 1.28,
            vh * 0.5 + radius * (0.97 + a.cos() * 0.12),
            0.8,
            0.0,
        );
    }
    let (flon, flat, mass) = earth_warp(ef, x, y, s);
    let lon = flon - p_lon;
    let cl = flat.cos();
    let sl = flat.sin();
    let slon = lon.sin();
    let clon = lon.cos();
    let mut gx = cl * slon;
    let mut gy = sl * p_cos - cl * clon * p_sin;
    let depth = sl * p_sin + cl * clon * p_cos;
    let twist = 0.24 * (1.0 - depth) * (lon * 2.0 + flat * 3.0 + p_lon).sin();
    let ct = twist.cos();
    let st = twist.sin();
    let xx = gx * ct - gy * st;
    gy = gx * st + gy * ct;
    gx = xx;
    let lens = (1.0 + mass * 0.13) * 1.65 / (1.0 + 0.65 * (gx * gx + gy * gy).sqrt());
    (
        vw * 0.5 + gx * radius * lens,
        vh * 0.5 - gy * radius * lens,
        ((depth + 0.035) / 0.16).clamp(0.0, 1.0),
        depth,
    )
}

#[no_mangle]
pub extern "C" fn ether_compute_globe_rim(
    s: f32,
    cx: f32,
    p_lon: f32,
    p_sin: f32,
    p_cos: f32,
    radius: f32,
    vw: f32,
    vh: f32,
) {
    let ef = ether();
    if ef.w == 0 || ef.h == 0 {
        return;
    }
    let half_w = vw * 0.5;
    let half_h = vh * 0.5;
    ef.rim.fill(radius * 0.97);
    let mut lat = -87i32;
    while lat <= 87 {
        let wy = -(lat as f32) / 180.0 * s;
        let mut lon = -180i32;
        while lon < 180 {
            let wx = (lon as f32) / 180.0 * s;
            let (qx, qy, _, depth) = earth_screen_pt(ef, wx, wy, false, s, cx, p_lon, p_sin, p_cos, radius, vw, vh);
            if depth >= -0.025 {
                let dx = qx - half_w;
                let dy = qy - half_h;
                let a = (dy.atan2(dx) + PI * 2.0) % (PI * 2.0);
                let k = ((a / (PI * 2.0)) * 96.0) as usize;
                let k = k.min(95);
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > ef.rim[k] {
                    ef.rim[k] = dist;
                }
            }
            lon += 6;
        }
        lat += 6;
    }
}

#[no_mangle]
pub extern "C" fn ether_project_batch(
    n: usize,
    blend: f32,
    s: f32,
    cx: f32,
    cy: f32,
    p_lon: f32,
    p_sin: f32,
    p_cos: f32,
    radius: f32,
    zoom: f32,
    period_x: f32,
    period_y: f32,
    vw: f32,
    vh: f32,
    p0x: f32,
    p0y: f32,
    p0v: f32,
    p1x: f32,
    p1y: f32,
    p1v: f32,
) {
    let ef = ether();
    if ef.w == 0 || ef.h == 0 || n == 0 {
        return;
    }
    let count = n.min(ef.in_orb.len());
    let strength = 1.7 + zoom.ln() * 0.8;
    let denom = strength.tanh();
    let cy_phase = cy / period_y * PI * 2.0;
    let cx_phase = cx / period_x * PI * 2.0;
    let half_w = vw * 0.5;
    let half_h = vh * 0.5;
    let portals = [(p0x, p0y, p0v), (p1x, p1y, p1v)];

    for i in 0..count {
        let wx = ef.in_xy[i * 2];
        let wy = ef.in_xy[i * 2 + 1];
        let orb = ef.in_orb[i] != 0;

        let (mut qx, mut qy, vis, depth) = if blend <= 0.0001 {
            earth_screen_pt(ef, wx, wy, orb, s, cx, p_lon, p_sin, p_cos, radius, vw, vh)
        } else if blend >= 0.9999 {
            let dx = ether_wrap(wx - cx, period_x) / (period_x * 0.5);
            let dy = ether_wrap(wy - cy, period_y) / (period_y * 0.5);
            let mut u = (dx * strength).tanh() / denom;
            let mut v = (dy * strength).tanh() / denom;
            let ripple = (PI * u).sin() * (PI * v).sin();
            u += 0.13 * ripple * (cy_phase + v * 3.0).sin();
            v += 0.13 * ripple * (cx_phase + u * 3.0).cos();
            (vw * (0.5 + u * 0.5), vh * (0.5 + v * 0.5), 1.0, 1.0)
        } else {
            let (ax, ay, av, ad) = earth_screen_pt(ef, wx, wy, orb, s, cx, p_lon, p_sin, p_cos, radius, vw, vh);
            let dx = ether_wrap(wx - cx, period_x) / (period_x * 0.5);
            let dy = ether_wrap(wy - cy, period_y) / (period_y * 0.5);
            let mut u = (dx * strength).tanh() / denom;
            let mut v = (dy * strength).tanh() / denom;
            let ripple = (PI * u).sin() * (PI * v).sin();
            u += 0.13 * ripple * (cy_phase + v * 3.0).sin();
            v += 0.13 * ripple * (cx_phase + u * 3.0).cos();
            let bx = vw * (0.5 + u * 0.5);
            let by = vh * (0.5 + v * 0.5);
            (
                ax * (1.0 - blend) + bx * blend,
                ay * (1.0 - blend) + by * blend,
                av * (1.0 - blend) + blend,
                ad * (1.0 - blend) + blend,
            )
        };

        // Wormhole gravitational lens
        let pin = (((qx - half_w).hypot(qy - half_h)) / 65.0).min(1.0);
        let seam = if blend > 0.99 {
            ((PI * qx / vw).sin() * (PI * qy / vh).sin()).max(0.0)
        } else {
            1.0
        };
        let mut ldx = 0.0f32;
        let mut ldy = 0.0f32;
        for &(px, py, pv) in &portals {
            if pv < 0.3 {
                continue;
            }
            let x = qx - px;
            let y = qy - py;
            let lens = 0.32 * (-(x * x + y * y) / 3600.0).exp() * pin * seam;
            ldx += x * lens;
            ldy += y * lens;
        }
        qx += ldx;
        qy += ldy;

        let out = i * 4;
        ef.out_xyvd[out] = qx;
        ef.out_xyvd[out + 1] = qy;
        ef.out_xyvd[out + 2] = vis;
        ef.out_xyvd[out + 3] = depth;
    }
}
