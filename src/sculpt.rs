//! One photo -> a photoreal, animatable 3D head, on the processor alone.
//!
//! This is the reconstruction half of LAM (github.com/aigc3d/LAM, SIGGRAPH 2025): the photo goes through
//! a DINOv2 ViT-L encoder, then 20,018 points on a FLAME head model shaped to the person's face look up
//! their own colour, size and position in it through a 10-layer joint transformer. Weights are read one
//! layer at a time, so a 2.4 GB network needs only a few hundred megabytes of memory.
use anyhow::{Context, Result, ensure};
use gemm::Parallelism;
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

pub const SIDE: usize = 518;
pub const POINTS: usize = 68;
/// 68 (x, y) landmarks in 0..1, then the cropped photo on white as SIDE x SIDE x RGB.
pub const INPUT: usize = POINTS * 8 + SIDE * SIDE * 3;
const D: usize = 1024;
const HEADS: usize = 16;
const HD: usize = D / HEADS;
const N: usize = 20018;
const PATCH: usize = 14;
const GRID: usize = SIDE / PATCH;

/// Tensors of a .safetensors file, read on demand.
struct Weights {
    file: Mutex<std::fs::File>,
    at: HashMap<String, (u64, usize)>,
}
impl Weights {
    fn open(p: &Path) -> Result<Self> {
        let mut file = std::fs::File::open(p)?;
        let mut n = [0; 8];
        file.read_exact(&mut n)?;
        let n = u64::from_le_bytes(n);
        ensure!(n < 10_000_000, "The avatar model file is damaged.");
        let mut head = vec![0; n as usize];
        file.read_exact(&mut head)?;
        let head: HashMap<String, serde_json::Value> = serde_json::from_slice(&head)?;
        let at = head
            .into_iter()
            .filter(|(_, v)| v["dtype"] == "F32")
            .filter_map(|(k, v)| {
                let (a, b) = (v["data_offsets"][0].as_u64()?, v["data_offsets"][1].as_u64()?);
                Some((k, (8 + n + a, b.checked_sub(a)? as usize)))
            })
            .collect();
        Ok(Self { file: Mutex::new(file), at })
    }
    fn get(&self, k: &str, len: usize) -> Result<Vec<f32>> {
        let &(at, bytes) = self.at.get(k).with_context(|| format!("The avatar model has no {k}."))?;
        ensure!(bytes == len * 4, "The avatar model has an unexpected {k}.");
        let mut b = vec![0; bytes];
        let mut f = self.file.lock().unwrap();
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut b)?;
        Ok(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    fn linear(&self, k: &str, i: usize, o: usize) -> Result<Linear> {
        Ok(Linear { w: self.get(&format!("{k}.weight"), i * o)?, b: self.get(&format!("{k}.bias"), o)?, i, o })
    }
    fn norm(&self, k: &str, eps: f32) -> Result<Norm> {
        Ok(Norm { w: self.get(&format!("{k}.weight"), D)?, b: self.get(&format!("{k}.bias"), D)?, eps })
    }
}

/// A view of a matrix inside a slice: element (r, c) is at r * rs + c * cs.
#[derive(Clone, Copy)]
struct View<'a> {
    d: &'a [f32],
    rs: usize,
    cs: usize,
}
/// out[m x n] = a[m x k] * b[k x n]; `out` has row stride `rs`.
fn matmul(out: &mut [f32], rs: usize, a: View, b: View, m: usize, k: usize, n: usize) {
    let last = |r: usize, c: usize, rs: usize, cs: usize| (r - 1) * rs + (c - 1) * cs;
    if m == 0 || n == 0 || k == 0 {
        return;
    }
    assert!(n <= rs && last(m, n, rs, 1) < out.len() && last(m, k, a.rs, a.cs) < a.d.len() && last(k, n, b.rs, b.cs) < b.d.len());
    // SAFETY: every index the product touches was bounds-checked above, and `out` is borrowed exclusively.
    unsafe {
        gemm::gemm(
            m, n, k,
            out.as_mut_ptr(), 1, rs as isize, false,
            a.d.as_ptr(), a.cs as isize, a.rs as isize,
            b.d.as_ptr(), b.cs as isize, b.rs as isize,
            0.0, 1.0, false, false, false, Parallelism::None,
        )
    }
}

struct Linear {
    w: Vec<f32>,
    b: Vec<f32>,
    i: usize,
    o: usize,
}
impl Linear {
    fn row_block(&self, x: &[f32], out: &mut [f32]) {
        let m = x.len() / self.i;
        matmul(out, self.o, View { d: x, rs: self.i, cs: 1 }, View { d: &self.w, rs: 1, cs: self.i }, m, self.i, self.o);
        for r in out.chunks_exact_mut(self.o) {
            r.iter_mut().zip(&self.b).for_each(|(a, b)| *a += b);
        }
    }
    fn run(&self, x: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; x.len() / self.i * self.o];
        out.par_chunks_mut(256 * self.o).zip(x.par_chunks(256 * self.i)).for_each(|(o, x)| self.row_block(x, o));
        out
    }
}
struct Norm {
    w: Vec<f32>,
    b: Vec<f32>,
    eps: f32,
}
impl Norm {
    fn plain(eps: f32) -> Self {
        Self { w: vec![1.0; D], b: vec![0.0; D], eps }
    }
    fn run(&self, x: &[f32]) -> Vec<f32> {
        let mut out = x.to_vec();
        out.par_chunks_mut(D).for_each(|r| {
            let mean = r.iter().sum::<f32>() / D as f32;
            let var = r.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / D as f32;
            let k = 1.0 / (var + self.eps).sqrt();
            for ((v, w), b) in r.iter_mut().zip(&self.w).zip(&self.b) {
                *v = (*v - mean) * k * w + b;
            }
        });
        out
    }
}

fn gelu(x: f32) -> f32 {
    // Abramowitz & Stegun 7.1.26, accurate to 1.5e-7.
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let p = t * (0.2548296 + t * (-0.28449672 + t * (1.4214138 + t * (-1.4531521 + t * 1.0614054))));
    let erf = 1.0 - p * (-z * z).exp();
    0.5 * x * (1.0 + erf.copysign(x))
}
fn gelu_tanh(x: f32) -> f32 {
    0.5 * x * (1.0 + (0.797_884_6 * (x + 0.044715 * x * x * x)).tanh())
}
fn mlp(a: &Linear, b: &Linear, x: &[f32], f: fn(f32) -> f32) -> Vec<f32> {
    let mut out = vec![0.0; x.len()];
    out.par_chunks_mut(128 * D).zip(x.par_chunks(128 * D)).for_each(|(o, x)| {
        let mut h = vec![0.0; x.len() / a.i * a.o];
        a.row_block(x, &mut h);
        h.iter_mut().for_each(|v| *v = f(*v));
        b.row_block(&h, o);
    });
    out
}
fn add(x: &mut [f32], y: &[f32]) {
    x.par_iter_mut().zip(y).for_each(|(a, b)| *a += b);
}

/// Softmax of one row, written so the compiler can use whole vector registers.
#[inline(always)]
fn softmax_body(s: &mut [f32]) {
    const L: usize = 16;
    let mut top = [f32::NEG_INFINITY; L];
    for c in s.chunks(L) {
        for (t, &v) in top.iter_mut().zip(c) {
            *t = if v > *t { v } else { *t };
        }
    }
    let top = top.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = [0.0f32; L];
    for c in s.chunks_mut(L) {
        for (v, a) in c.iter_mut().zip(&mut sum) {
            let x = *v - top;
            let x = if x < -87.0 { -87.0 } else { x };
            // e^x = 2^n * e^r with |r| <= ln2/2.
            let t = x * std::f32::consts::LOG2_E + 12_582_912.0;
            let r = x - (t - 12_582_912.0) * std::f32::consts::LN_2;
            let p = 1.0 + r * (1.0 + r * (0.5 + r * (0.166_666_67 + r * (0.041_666_67 + r * 0.008_333_334))));
            *v = p * f32::from_bits(t.to_bits().wrapping_add(127) << 23);
            *a += *v;
        }
    }
    let k = 1.0 / sum.iter().sum::<f32>();
    s.iter_mut().for_each(|v| *v *= k);
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn softmax_avx2(s: &mut [f32]) {
    softmax_body(s)
}
fn softmax(s: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: the processor supports both features, as just checked.
        return unsafe { softmax_avx2(s) };
    }
    softmax_body(s)
}

/// Multi-head attention over all rows, computing only a few rows of the huge score table at a time.
fn attend(q: &[f32], k: &[f32], v: &[f32], tick: &(dyn Fn(f32) + Sync)) -> Vec<f32> {
    const ROWS: usize = 64;
    let n = k.len() / D;
    let mut out = vec![0.0; q.len()];
    let done = std::sync::atomic::AtomicUsize::new(0);
    out.par_chunks_mut(ROWS * D).zip(q.par_chunks(ROWS * D)).for_each_init(
        || vec![0.0f32; ROWS * n],
        |s, (o, q)| {
            let m = q.len() / D;
            for h in 0..HEADS {
                let at = h * HD;
                matmul(s, n, View { d: &q[at..], rs: D, cs: 1 }, View { d: &k[at..], rs: 1, cs: D }, m, HD, n);
                s[..m * n].iter_mut().for_each(|x| *x *= 1.0 / 8.0); // 1 / sqrt(HD)
                s[..m * n].chunks_exact_mut(n).for_each(softmax);
                matmul(&mut o[at..], D, View { d: s, rs: n, cs: 1 }, View { d: &v[at..], rs: D, cs: 1 }, m, n, HD);
            }
            let d = done.fetch_add(m, std::sync::atomic::Ordering::Relaxed) + m;
            tick(d as f32 / (q.len().max(1) as f32 / D as f32).max(n as f32));
        },
    );
    out
}

fn encode(w: &Weights, rgb: &[u8], tick: &(dyn Fn(f32) + Sync)) -> Result<Vec<f32>> {
    let kernel = w.get("encoder.model.patch_embed.proj.weight", D * 3 * PATCH * PATCH)?;
    let bias = w.get("encoder.model.patch_embed.proj.bias", D)?;
    let pos = w.get("encoder.model.pos_embed", (GRID * GRID + 1) * D)?;
    let cls = w.get("encoder.model.cls_token", D)?;
    let mut x: Vec<f32> = cls.iter().zip(&pos).map(|(a, b)| a + b).collect();
    x.extend(w.get("encoder.model.register_tokens", 4 * D)?);
    let patches: Vec<Vec<f32>> = (0..GRID * GRID)
        .into_par_iter()
        .map(|p| {
            let (py, px) = (p / GRID * PATCH, p % GRID * PATCH);
            let mut v = Vec::with_capacity(3 * PATCH * PATCH);
            for c in 0..3 {
                for y in 0..PATCH {
                    for x in 0..PATCH {
                        v.push(rgb[((py + y) * SIDE + px + x) * 3 + c] as f32 / 255.0);
                    }
                }
            }
            (0..D)
                .map(|d| kernel[d * v.len()..][..v.len()].iter().zip(&v).map(|(a, b)| a * b).sum::<f32>() + bias[d] + pos[(p + 1) * D + d])
                .collect()
        })
        .collect();
    x.extend(patches.into_iter().flatten());

    let last = w.norm("encoder.model.norm", 1e-6)?;
    let mut fused = Vec::new();
    for i in 0..24 {
        let b = |s: &str| format!("encoder.model.blocks.{i}.{s}");
        let qkv = w.linear(&b("attn.qkv"), D, 3 * D)?.run(&w.norm(&b("norm1"), 1e-6)?.run(&x));
        let part = |n: usize| qkv.chunks_exact(3 * D).flat_map(|r| r[n * D..(n + 1) * D].iter().copied()).collect::<Vec<_>>();
        let scale = |mut y: Vec<f32>, g: Vec<f32>| {
            y.chunks_exact_mut(D).for_each(|r| r.iter_mut().zip(&g).for_each(|(a, b)| *a *= b));
            y
        };
        let y = w.linear(&b("attn.proj"), D, D)?.run(&attend(&part(0), &part(1), &part(2), &|_| {}));
        add(&mut x, &scale(y, w.get(&b("ls1.gamma"), D)?));
        let y = mlp(&w.linear(&b("mlp.fc1"), D, 4 * D)?, &w.linear(&b("mlp.fc2"), 4 * D, D)?, &w.norm(&b("norm2"), 1e-6)?.run(&x), gelu);
        add(&mut x, &scale(y, w.get(&b("ls2.gamma"), D)?));
        if let Some(j) = [4, 11, 17, 23].iter().position(|&l| l == i) {
            fused.push(w.linear(&format!("encoder.fusion_head.projects.{j}"), D, D)?.run(&last.run(&x)[5 * D..]));
        }
        tick((i + 1) as f32 / 24.0);
    }
    let mut cat = Vec::with_capacity(GRID * GRID * 4 * D);
    for p in 0..GRID * GRID {
        fused.iter().for_each(|f| cat.extend_from_slice(&f[p * D..(p + 1) * D]));
    }
    Ok(w.linear("encoder.fusion_head.output_conv", 4 * D, D)?.run(&cat))
}

fn joint_layer(w: &Weights, i: usize, x: &mut Vec<f32>, c: &mut Vec<f32>, tick: &(dyn Fn(f32) + Sync)) -> Result<()> {
    let name = |s: &str| format!("transformer.layers.{i}.{s}");
    let nx = w.norm(&name("norm1"), 1e-5)?.run(x);
    let nc = w.norm(&name("norm1_context"), 1e-5)?.run(c);
    let project = |px: &str, pc: &str, norms: Option<(&str, &str)>| -> Result<Vec<f32>> {
        let mut all = w.linear(&name(px), D, D)?.run(&nx);
        let mut ctx = w.linear(&name(pc), D, D)?.run(&nc);
        if let Some((a, b)) = norms {
            for (y, k) in [(&mut all, a), (&mut ctx, b)] {
                let g = w.get(&name(k), HD)?;
                y.par_chunks_mut(HD).for_each(|r| {
                    let k = 1.0 / (r.iter().map(|v| v * v).sum::<f32>() / HD as f32 + 1e-6).sqrt();
                    r.iter_mut().zip(&g).for_each(|(v, g)| *v *= k * g);
                });
            }
        }
        all.extend(ctx);
        Ok(all)
    };
    let q = project("attn.to_q", "attn.add_q_proj", Some(("attn.norm_q.weight", "attn.norm_added_q.weight")))?;
    let k = project("attn.to_k", "attn.add_k_proj", Some(("attn.norm_k.weight", "attn.norm_added_k.weight")))?;
    let v = project("attn.to_v", "attn.add_v_proj", None)?;
    drop((nx, nc));
    let y = attend(&q, &k, &v, tick);
    drop((q, k, v));
    let plain = Norm::plain(1e-6);
    let finish = |x: &mut Vec<f32>, y: &[f32], out: &str, ff: &str| -> Result<()> {
        add(x, &w.linear(&name(out), D, D)?.run(y));
        let y = mlp(&w.linear(&name(&format!("{ff}.net.0.proj")), D, 4 * D)?, &w.linear(&name(&format!("{ff}.net.2")), 4 * D, D)?, &plain.run(x), gelu_tanh);
        add(x, &y);
        Ok(())
    };
    finish(x, &y[..N * D], "attn.to_out.0", "ff")?;
    if i < 9 {
        finish(c, &y[N * D..], "attn.to_add_out", "ff_context")?;
    }
    Ok(())
}

// ---- fitting the head model to the face

const SHAPES: usize = 60;
const EXPRS: usize = 20;
const PARAMS: usize = 7 + SHAPES + EXPRS; // rotation, position, log size, jaw, shape, expression
/// Corners of the head-model triangles that hold the 68 standard face landmarks.
#[rustfmt::skip]
const TRI: [[usize; 3]; POINTS] = [[2210, 2212, 2213],
    [1935, 2705, 1963],
    [868, 3183, 3056],
    [3383, 3382, 3424],
    [3385, 3423, 3422],
    [3389, 3387, 3421],
    [3392, 3418, 3419],
    [3415, 3395, 3393],
    [3630, 3414, 3442],
    [3634, 3595, 3598],
    [3643, 3637, 3594],
    [3646, 3583, 3587],
    [3650, 3581, 3649],
    [3652, 3578, 3579],
    [2004, 2175, 184],
    [568, 1569, 560],
    [728, 731, 730],
    [1983, 1984, 1985],
    [3157, 3708, 3158],
    [338, 3153, 335],
    [3154, 3712, 3705],
    [2179, 2178, 3684],
    [674, 3851, 673],
    [3863, 3868, 2135],
    [2134, 27, 16],
    [2138, 2139, 3865],
    [572, 571, 570],
    [2194, 3553, 3542],
    [3561, 739, 3518],
    [1757, 3521, 3501],
    [3526, 3564, 1819],
    [2748, 2746, 2750],
    [2792, 2794, 2795],
    [1692, 3556, 3507],
    [1678, 1677, 1675],
    [1612, 1618, 1610],
    [2440, 2428, 2437],
    [2383, 2453, 2495],
    [2493, 3689, 2494],
    [2509, 3631, 3632],
    [2293, 2298, 2299],
    [2333, 2296, 2295],
    [3833, 3832, 1358],
    [1342, 1343, 3855],
    [1344, 1218, 1034],
    [1182, 1175, 1154],
    [955, 883, 884],
    [881, 897, 896],
    [2845, 2715, 2714],
    [2849, 2813, 2850],
    [2811, 2866, 2774],
    [1657, 3543, 3546],
    [1694, 1657, 1751],
    [1734, 1735, 1696],
    [1730, 1578, 1579],
    [1774, 1795, 1796],
    [1802, 1865, 1866],
    [1850, 3506, 3503],
    [2905, 2949, 2948],
    [2899, 2898, 2881],
    [2719, 2718, 2845],
    [3533, 2786, 2785],
    [3533, 3531, 2786],
    [1669, 3533, 1668],
    [1730, 1578, 1579],
    [1826, 1848, 1849],
    [3504, 3509, 2937],
    [2938, 2937, 2928]];

type V3 = [f64; 3];
fn turn(r: V3, v: V3) -> V3 {
    let a = r.iter().map(|x| x * x).sum::<f64>().sqrt();
    if a < 1e-9 {
        return v;
    }
    let k = r.map(|x| x / a);
    let (s, c) = a.sin_cos();
    let cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
    let dot = (0..3).map(|i| k[i] * v[i]).sum::<f64>();
    std::array::from_fn(|i| v[i] * c + cross[i] * s + k[i] * dot * (1.0 - c))
}

struct Face {
    /// Per landmark: rest position, then how each shape and expression parameter moves it.
    at: Vec<(V3, Vec<V3>)>,
    jaw_weight: Vec<f64>,
    jaw: (V3, Vec<V3>),
}
impl Face {
    fn project(&self, p: &[f64]) -> Vec<[f64; 2]> {
        let mix = |(b, d): &(V3, Vec<V3>)| -> V3 { std::array::from_fn(|i| b[i] + d.iter().zip(&p[7..]).map(|(d, w)| d[i] * w).sum::<f64>()) };
        let (j, size) = (mix(&self.jaw), p[5].exp());
        let one = |(at, w): (&(V3, Vec<V3>), &f64)| {
            let v = mix(at);
            let o = turn([p[6], 0.0, 0.0], std::array::from_fn(|i| v[i] - j[i]));
            let v = turn([p[0], p[1], p[2]], std::array::from_fn(|i| v[i] * (1.0 - w) + (o[i] + j[i]) * w));
            [v[0] * size + p[3], v[1] * size + p[4]]
        };
        self.at.iter().zip(&self.jaw_weight).map(one).collect()
    }
    fn error(&self, p: &[f64], want: &[[f64; 2]]) -> Vec<f64> {
        let mut r = Vec::with_capacity(2 * POINTS + PARAMS);
        for (i, (a, b)) in self.project(p).iter().zip(want).enumerate() {
            // The outline of the jaw is a guess on any photo that isn't perfectly frontal.
            let w = if i < 17 { 35.0 } else if i < 27 { 70.0 } else { 100.0 };
            r.extend([(a[0] - b[0]) * w, (a[1] - b[1]) * w]);
        }
        r.extend(p[7..7 + SHAPES].iter().map(|v| v * 0.28));
        r.extend(p[7 + SHAPES..].iter().map(|v| v * 0.3));
        r.push(p[6].min(0.0) * 10.0);
        r
    }
    /// Levenberg-Marquardt.
    fn fit(&self, want: &[[f64; 2]]) -> Vec<f64> {
        let mean = |k: usize| want.iter().map(|p| p[k]).sum::<f64>() / POINTS as f64;
        let span = |v: &mut dyn Iterator<Item = f64>| {
            let (lo, hi) = v.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            hi - lo
        };
        let mut p = vec![0.0; PARAMS];
        (p[3], p[4], p[6]) = (mean(0), mean(1), 0.02);
        p[5] = (span(&mut want.iter().map(|p| p[1])) / span(&mut self.at.iter().map(|a| a.0[1]))).ln();
        let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
        let (mut r, mut damp) = (self.error(&p, want), 1e-2);
        for _ in 0..60 {
            let cols: Vec<Vec<f64>> = (0..PARAMS)
                .map(|i| {
                    let mut q = p.clone();
                    q[i] += 1e-5;
                    self.error(&q, want).iter().zip(&r).map(|(a, b)| (a - b) / 1e-5).collect()
                })
                .collect();
            let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
            let g: Vec<f64> = cols.iter().map(|c| -dot(c, &r)).collect();
            let h: Vec<Vec<f64>> = cols.iter().map(|a| cols.iter().map(|b| dot(a, b)).collect()).collect();
            let before = cost(&r);
            let mut better = false;
            while damp < 1e8 {
                let mut m = h.clone();
                (0..PARAMS).for_each(|i| m[i][i] += damp * (h[i][i] + 1e-6));
                if let Some(d) = solve(m, g.clone()) {
                    let q: Vec<f64> = p.iter().zip(&d).map(|(a, b)| a + b).collect();
                    let e = self.error(&q, want);
                    if cost(&e) < before {
                        (p, r, better) = (q, e, true);
                        damp = (damp * 0.2).max(1e-9);
                        break;
                    }
                }
                damp *= 5.0;
            }
            if !better || before - cost(&r) < before * 1e-6 {
                break;
            }
        }
        p
    }
}
/// Cholesky solve of a symmetric positive-definite system.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        for j in 0..=i {
            let s = a[i][j] - (0..j).map(|k| a[i][k] * a[j][k]).sum::<f64>();
            if i == j {
                if s <= 0.0 || !s.is_finite() {
                    return None;
                }
                a[i][i] = s.sqrt();
            } else {
                a[i][j] = s / a[j][j];
            }
        }
        b[i] = (b[i] - (0..i).map(|k| a[i][k] * b[k]).sum::<f64>()) / a[i][i];
    }
    for i in (0..n).rev() {
        b[i] = (b[i] - (i + 1..n).map(|k| a[k][i] * b[k]).sum::<f64>()) / a[i][i];
    }
    Some(b)
}

/// The person's bare head: 20,018 points, and where the five joints sit.
fn head_shape(w: &Weights, points: &[[f64; 2]]) -> Result<(Vec<f32>, Vec<V3>)> {
    const V: usize = 5023;
    let k = |s: &str| format!("renderer.flame_model.{s}");
    let rest = w.get(&k("v_template"), V * 3)?;
    let dirs = w.get(&k("shapedirs"), V * 3 * 400)?;
    let bary = w.get(&k("full_lmk_bary_coords"), 70 * 3)?;
    let skin = w.get(&k("lbs_weights"), V * 5)?;
    let reg = w.get(&k("J_regressor"), 5 * V)?;
    let columns: Vec<usize> = (0..SHAPES).chain(300..300 + EXPRS).collect();
    let blend = |of: &[(usize, f64)]| -> (V3, Vec<V3>) {
        let sum = |f: &dyn Fn(usize, usize) -> f32| -> V3 { std::array::from_fn(|c| of.iter().map(|&(v, w)| f(v, c) as f64 * w).sum()) };
        (sum(&|v, c| rest[v * 3 + c]), columns.iter().map(|&s| sum(&|v, c| dirs[(v * 3 + c) * 400 + s])).collect())
    };
    let joint = |j: usize| blend(&(0..V).filter(|&v| reg[j * V + v] != 0.0).map(|v| (v, reg[j * V + v] as f64)).collect::<Vec<_>>());
    let corners: Vec<[(usize, f64); 3]> = TRI.iter().enumerate().map(|(i, t)| std::array::from_fn(|c| (t[c], bary[i * 3 + c] as f64))).collect();
    let mut jaw = joint(2);
    jaw.1[SHAPES..].fill([0.0; 3]); // expressions don't move the joint
    let face = Face {
        at: corners.iter().map(|c| blend(c)).collect(),
        jaw_weight: corners.iter().map(|c| c.iter().map(|&(v, w)| skin[v * 5 + 2] as f64 * w).sum()).collect(),
        jaw,
    };
    let p = face.fit(points);
    let betas = &p[7..7 + SHAPES];
    let joints = (0..5)
        .map(|j| {
            let (b, d) = joint(j);
            std::array::from_fn(|c| b[c] + d.iter().zip(betas).map(|(d, w)| d[c] * w).sum::<f64>())
        })
        .collect();
    drop(dirs);
    let mut head = w.get(&k("v_template_up"), N * 3)?;
    let up = w.get(&k("shapedirs_up"), N * 3 * 400)?;
    head.iter_mut().enumerate().for_each(|(i, v)| *v += betas.iter().zip(&up[i * 400..]).map(|(b, d)| *b as f32 * d).sum::<f32>());
    Ok((head, joints))
}

/// `input` is described at [`INPUT`]; `tick` hears progress from 0 to 1. Returns the bytes of a .head file.
pub fn sculpt(weights: &Path, input: &[u8], tick: &(dyn Fn(f32) + Sync)) -> Result<Vec<u8>> {
    ensure!(input.len() == INPUT, "The prepared photo is incomplete.");
    let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64;
    // Pictures count downwards, the head model upwards.
    let points: Vec<[f64; 2]> = input[..POINTS * 8].chunks_exact(8).map(|b| [f(b), -f(&b[4..])]).collect();
    ensure!(points.iter().flatten().all(|v| v.is_finite() && v.abs() < 4.0), "The face could not be measured.");
    let w = Weights::open(weights)?;
    // Leave some of the processor for the conversation and the window.
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(cpus.saturating_sub(2).max(1)).build()?;
    pool.install(|| {
        let (head, joints) = head_shape(&w, &points)?;
        let mut c = encode(&w, &input[POINTS * 8..], &|t| tick(t * 0.07))?;
        c = w.linear("transformer.linear_cond_proj", D, D)?.run(&c);

        let basis = w.get("pcl_embed.basis", 3 * 24)?;
        let embed: Vec<f32> = head
            .chunks_exact(3)
            .flat_map(|p| {
                let a: Vec<f32> = (0..24).map(|e| p[0] * basis[e] + p[1] * basis[24 + e] + p[2] * basis[48 + e]).collect();
                a.iter().map(|v| v.sin()).chain(a.iter().map(|v| v.cos())).chain(p.iter().copied()).collect::<Vec<_>>()
            })
            .collect();
        let mut x = w.norm("pcl_embed.norm", 1e-5)?.run(&w.linear("pcl_embed.mlp", 51, D)?.run(&embed));
        for i in 0..10 {
            joint_layer(&w, i, &mut x, &mut c, &|t| tick(0.07 + 0.092 * (i as f32 + t.min(1.0))))?;
        }
        x = w.norm("transformer.norm", 1e-6)?.run(&x);
        for (l, (i, o)) in [(0, (D, 512)), (2, (512, 512)), (4, (512, D))] {
            x = w.linear(&format!("renderer.mlp_net.layers.{l}"), i, o)?.run(&x);
            if l < 4 {
                x.iter_mut().for_each(|v| *v /= 1.0 + (-*v).exp());
            }
        }
        let read = |k: &str, o: usize| anyhow::Ok(w.linear(&format!("renderer.gs_net.out_layers.{k}"), D, o)?.run(&x));
        let sig = |v: f32| 1.0 / (1.0 + (-v).exp());
        let (offset, scale, spin, alpha, colour) = (read("xyz", 3)?, read("scaling", 3)?, read("rotation", 4)?, read("opacity", 1)?, read("shs", 3)?);

        let mut info = serde_json::to_vec(&serde_json::json!({ "n": N, "joints": joints }))?;
        info.resize(info.len().next_multiple_of(4), b' ');
        let mut out = b"HEAD".to_vec();
        out.extend((info.len() as u32).to_le_bytes());
        out.extend(info);
        let mut put = |v: f32| out.extend(v.to_le_bytes());
        head.iter().zip(&offset).for_each(|(p, o)| put(p + (sig(*o) - 0.5) * 0.2));
        scale.iter().for_each(|s| put(s.exp().min(0.01)));
        spin.chunks_exact(4).for_each(|q| {
            let n = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
            q.iter().for_each(|v| put(v / n));
        });
        for (c, a) in colour.chunks_exact(3).zip(&alpha) {
            out.extend([c[0], c[1], c[2], *a].map(|v| (sig(v) * 255.0).round() as u8));
        }
        tick(1.0);
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn softmax_matches_the_textbook() {
        let x: Vec<f32> = (0..53).map(|i| ((i * 37) % 29) as f32 * 0.7 - 9.0).collect();
        let sum: f64 = x.iter().map(|v| (*v as f64).exp()).sum();
        let mut y = x.clone();
        softmax(&mut y);
        for (a, b) in x.iter().zip(&y) {
            assert!(((*a as f64).exp() / sum - *b as f64).abs() < 1e-5);
        }
    }
    #[test]
    fn attention_matches_the_textbook() {
        let r = |n: usize, s: usize| -> Vec<f32> { (0..n * D).map(|i| ((i * 7919 + s * 104729) % 1009) as f32 / 1009.0 - 0.5).collect() };
        let (q, k, v) = (r(70, 1), r(9, 2), r(9, 3));
        let got = attend(&q, &k, &v, &|_| {});
        for (row, h) in [(0, 0), (65, 15), (69, 7)] {
            let s: Vec<f32> = (0..9).map(|j| (0..HD).map(|i| q[row * D + h * HD + i] * k[j * D + h * HD + i]).sum::<f32>() / 8.0).collect();
            let sum: f32 = s.iter().map(|v| v.exp()).sum();
            let want: f32 = (0..9).map(|j| s[j].exp() / sum * v[j * D + h * HD + 5]).sum();
            assert!((got[row * D + h * HD + 5] - want).abs() < 1e-4);
        }
    }
    #[test]
    fn solves() {
        let x = solve(vec![vec![4.0, 2.0], vec![2.0, 3.0]], vec![10.0, 9.0]).unwrap();
        assert!((x[0] - 1.5).abs() < 1e-9 && (x[1] - 2.0).abs() < 1e-9);
    }
    /// Compares with the original PyTorch code: SCULPT=<folder holding model.safetensors, in.face and want.head>.
    #[test]
    #[ignore = "needs the 2.4 GB model and some minutes"]
    fn same_as_the_original() {
        let dir = std::path::PathBuf::from(std::env::var("SCULPT").unwrap());
        let t = std::time::Instant::now();
        let last = Mutex::new(0);
        let got = sculpt(&dir.join("model.safetensors"), &std::fs::read(dir.join("in.face")).unwrap(), &|p| {
            let (p, mut l) = ((p * 20.0) as u32, last.lock().unwrap());
            if p > *l {
                *l = p;
                eprintln!("{}% after {:?}", p * 5, t.elapsed());
            }
        })
        .unwrap();
        std::fs::write(dir.join("got.head"), &got).unwrap();
        let want = std::fs::read(dir.join("want.head")).unwrap();
        let body = |b: &[u8]| b[8 + u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize..].to_vec();
        let (g, w) = (body(&got), body(&want));
        assert_eq!(g.len(), w.len());
        let f = |b: &[u8], i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        let far = (0..N * 3).map(|i| (f(&g, i) - f(&w, i)).abs()).sum::<f32>() / (N * 3) as f32;
        let hue = g[N * 40..].iter().zip(&w[N * 40..]).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / (N * 4) as f32;
        eprintln!("mean difference: position {far} m, colour {hue} / 255, {:?}", t.elapsed());
        assert!(far < 0.001 && hue < 4.0);
    }
}
