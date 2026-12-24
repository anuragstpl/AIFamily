// Cuts the person out of a photo down to single hairs. Runs in the background so that nobody stops moving.
const SIZE = 1024;
const step = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };

function blur(a, w, r) {
  const t = new Float32Array(a.length), n = 2 * r + 1, h = a.length / w, clamp = (v, m) => Math.min(m - 1, Math.max(0, v));
  for (let y = 0; y < h; y++) { let s = 0; for (let k = -r; k <= r; k++) s += a[y * w + clamp(k, w)]; for (let x = 0; x < w; x++) { t[y * w + x] = s / n; s += a[y * w + clamp(x + r + 1, w)] - a[y * w + clamp(x - r, w)]; } }
  const s = new Float32Array(w);
  for (let k = -r; k <= r; k++) for (let x = 0; x < w; x++) s[x] += t[clamp(k, h) * w + x];
  for (let y = 0; y < h; y++) { const p = clamp(y + r + 1, h) * w, q = clamp(y - r, h) * w; for (let x = 0; x < w; x++) { a[y * w + x] = s[x] / n; s[x] += t[p + x] - t[q + x]; } }
  return a;
}
/** Pulls the soft outline onto the edges that are really in the picture (a guided filter). */
function refine(mask, I) {
  const n = mask.length, r = 8, eps = 4e-4;
  const mul = (a, b) => { const o = new Float32Array(n); for (let i = 0; i < n; i++) o[i] = a[i] * b[i]; return blur(o, SIZE, r); };
  const mi = blur(I.slice(), SIZE, r), mp = blur(mask.slice(), SIZE, r), ip = mul(I, mask), ii = mul(I, I), a = new Float32Array(n), b = new Float32Array(n);
  for (let i = 0; i < n; i++) { a[i] = (ip[i] - mi[i] * mp[i]) / (ii[i] - mi[i] * mi[i] + eps); b[i] = mp[i] - a[i] * mi[i]; }
  blur(a, SIZE, r); blur(b, SIZE, r);
  for (let i = 0; i < n; i++) a[i] = Math.min(1, Math.max(0, a[i] * I[i] + b[i]));
  return a;
}
/** The colours where `on` is 1, spread over everything else: near ones first. Works at a quarter of the size. */
function spread(rgb, on) {
  const Q = SIZE / 4, less = f => { const o = new Float32Array(Q * Q); for (let i = 0; i < SIZE * SIZE; i++) o[((i / SIZE | 0) >> 2) * Q + (i % SIZE >> 2)] += f(i) / 16; return o; };
  const base = [less(i => on[i]), ...rgb.map(c => less(i => c[i] * on[i]))], out = [0, 1, 2].map(() => new Float32Array(Q * Q));
  const rings = [1, 3, 8, 24, 80].map(r => base.map(a => blur(blur(a.slice(), Q, r), Q, r)));
  for (let i = 0; i < Q * Q; i++) { const g = rings.find(g => g[0][i] > 0.05) ?? rings[4]; for (let k = 0; k < 3; k++) out[k][i] = g[0][i] > 1e-5 ? g[k + 1][i] / g[0][i] : 0.5; }
  out.forEach(c => blur(c, Q, 1));
  return (k, i) => {
    const x = Math.min(Q - 1.001, Math.max(0, (i % SIZE + 0.5) / 4 - 0.5)), y = Math.min(Q - 1.001, Math.max(0, ((i / SIZE | 0) + 0.5) / 4 - 0.5)), X = x | 0, Y = y | 0, u = x - X, v = y - Y, j = Y * Q + X, a = out[k];
    return (a[j] * (1 - u) + a[j + 1] * u) * (1 - v) + (a[j + Q] * (1 - u) + a[j + Q + 1] * u) * v;
  };
}

function make({ P, mask, box: [x0, y0, x1, y1] }) {
  const n = SIZE * SIZE, rgb = [0, 1, 2].map(k => Float32Array.from({ length: n }, (_, i) => P[i * 4 + k] / 255)), grey = new Float32Array(n);
  for (let i = 0; i < n; i++) grey[i] = rgb[0][i] * 0.3 + rgb[1][i] * 0.59 + rgb[2][i] * 0.11;
  const soft = refine(mask, grey);
  // Certainly the person, certainly not, and a band between where hairs are.
  const sure = blur(Float32Array.from(mask, v => (v > 0.9 ? 1 : 0)), SIZE, 7), not = blur(Float32Array.from(mask, v => (v < 0.1 ? 1 : 0)), SIZE, 9);
  const inside = (x, y) => x > x0 + 3 && x < x1 - 3 && y > y0 + 3 && y < y1 - 3;
  for (let i = 0; i < n; i++) { const ok = inside(i % SIZE, i / SIZE | 0); sure[i] = sure[i] > 0.995 && ok ? 1 : 0; not[i] = not[i] > 0.995 && ok ? 1 : 0; }
  const F = spread(rgb, sure), B = spread(rgb, not), alpha = new Float32Array(n), rough = new Float32Array(n);
  // A busy background says little about what is behind a hair.
  for (let i = 0; i < n; i++) if (not[i]) rough[i] = [0, 1, 2].reduce((s, k) => s + Math.abs(rgb[k][i] - B(k, i)), 0);
  // Well inside the outline it is the person, even where grey cloth looks like a grey wall.
  const deep = blur(blur(Float32Array.from(mask, v => (v > 0.45 ? 1 : 0)), SIZE, 7), SIZE, 7);
  let mess = 0, count = 0; for (let i = 0; i < n; i++) if (not[i]) { mess += rough[i]; count++; }
  const trust0 = 1 - step(0.02, 0.045, mess / (count || 1));
  for (let i = 0; i < n; i++) {
    if (sure[i]) { alpha[i] = 1; continue; }
    if (not[i]) continue;
    const f = [0, 1, 2].map(k => F(k, i)), b = [0, 1, 2].map(k => B(k, i)), d = f.map((v, k) => v - b[k]), len = d.reduce((s, v) => s + v * v, 0);
    const mix = Math.min(1, Math.max(0, d.reduce((s, v, k) => s + v * (rgb[k][i] - b[k]), 0) / (len + 1e-4)));
    const trust = step(0.12, 0.45, Math.sqrt(len)) * trust0;
    const plain = step(0.25, 0.8, soft[i]) * trust0 + step(0.55, 0.85, soft[i] * 0.35 + mask[i] * 0.65) * (1 - trust0);
    // Colour alone would punch holes into the person or pick up spots far outside.
    alpha[i] = plain + (Math.max(mix * step(0, 0.25, soft[i] + mask[i]), step(0.75, 0.97, mask[i])) - plain) * trust;
    alpha[i] = Math.max(alpha[i], step(0.86, 0.99, deep[i]));
  }
  // Grey cloth before a grey wall: the finder may drop the end of a shoulder. If it was in doubt there, not sure, put it back.
  const own = new Uint8Array(n), foot = Math.min(y1, SIZE - 1) - 4, tall = x => { let y = foot; while (y > 0 && alpha[y * SIZE + x] > 0.5) y--; return foot - y; };
  if (trust0 > 0.5) for (const [edge, dir] of [[x0, -1], [x1, 1]]) {
    let x = SIZE / 2; while (x !== edge && tall(x) > 30) x += dir;
    const from = x - dir * 70; if (Math.abs(x - edge) < 4 || tall(from) < 40) continue;
    const y = foot - tall(from); let doubt = 0, m = 0;
    for (let k = 10; k < 50; k++) { const c = x + dir * k; if (c < 0 || c >= SIZE) break; for (let v = Math.min(foot, y + 30); v <= foot; v += 3) { doubt += mask[v * SIZE + c]; m++; } }
    if (!m || doubt / m < 0.06) continue;
    for (let c = from; c >= 0 && c < SIZE; c += dir) { const line = y + Math.abs(c - from) * 0.32; for (let v = 0; v < SIZE; v++) { alpha[v * SIZE + c] = step(line - 2, line + 2, v); own[v * SIZE + c] = 1; } }
  }
  // Where the photo stops at a shoulder, the shoulder goes on: the same cloth mirrored, sloping down.
  for (const [edge, dir] of [[x0, -1], [x1, 1]]) {
    if (dir < 0 ? edge < 3 : edge > SIZE - 4) continue;
    const from = edge - dir * 6; let y = Math.min(y1, SIZE - 1) - 4, low = y;
    while (y > 0 && alpha[y * SIZE + from] > 0.5) y--;
    for (let x = from + dir; x >= 0 && x < SIZE; x += dir) {
      const d = Math.abs(x - from), src = Math.min(SIZE - 1, Math.max(0, from - dir * d)), line = y + d * 0.32;
      for (let v = 0; v < SIZE; v++) {
        const i = v * SIZE + x, j = Math.max(v, Math.min(low, Math.ceil(y + 14 + d * 0.32))) * SIZE + src;
        alpha[i] = low - y < 8 ? 0 : step(line - 2, line + 2, v); sure[i] = 0;
        const ok = alpha[j] > 0.95 && !(dir < 0 ? src < from : src > from);
        for (let k = 0; k < 3; k++) rgb[k][i] = ok ? rgb[k][j] : F(k, Math.min(low, v) * SIZE + from);
      }
    }
  }
  const out = new OffscreenCanvas(SIZE * 2, SIZE), g = out.getContext('2d'), im = g.createImageData(SIZE * 2, SIZE), fine = blur(grey.slice(), SIZE, 1), D = im.data;
  for (let i = 0; i < n; i++) {
    const x = i % SIZE, y = i / SIZE | 0, j = (y * SIZE * 2 + x) * 4, m = j + SIZE * 4;
    // The hair may touch the upper end of the photo; it fades instead of stopping at a line.
    const fade = Math.min(y0 > 0 ? step(y0 + 1, y0 + 12, y) : 1, y1 < SIZE - 1 ? (y > y1 - 2 ? 0 : 1) : 1);
    const crisp = (grey[i] - fine[i]) * 0.5, keep = own[i] ? 1 : step(0.8, 1, alpha[i]);
    for (let k = 0; k < 3; k++) D[j + k] = 255 * ((rgb[k][i] + crisp) * keep + (keep < 1 ? F(k, i) * (1 - keep) : 0));
    D[m] = D[m + 1] = D[m + 2] = 255 * alpha[i] * fade; D[j + 3] = D[m + 3] = 255;
  }
  g.putImageData(im, 0, 0);
  return out.convertToBlob({ type: 'image/jpeg', quality: 0.94 });
}
onmessage = async e => { try { postMessage({ blob: await make(e.data) }); } catch (x) { postMessage({ error: String(x?.message ?? x) }); } };
