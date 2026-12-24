// The faces people see: the photo itself on one smooth surface with the depth of that person's face. Turning the head
// moves the surface in 3D; talking, blinking and glances bend it. A single surface can't look layered or blurred.
import * as THREE from '/vendor/three/three.module.js';

const SIZE = 1024, POINTS = 478, MARK = 0x45434146; // "FACE", at the very end of the file
const GRID = 160, COLS = 64;
const EYES = [ // outer to inner corner: upper lid, lower lid
  [[33, 246, 161, 160, 159, 158, 157, 173, 133], [33, 7, 163, 144, 145, 153, 154, 155, 133]],
  [[362, 398, 384, 385, 386, 387, 388, 466, 263], [362, 382, 381, 380, 374, 373, 390, 249, 263]]];
const SEAM = [78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308];
const step = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };

/** -> a Blob for FaceHead.load(): a JPEG with the person's colours on the left and outline on the right, followed by
 *  the 3D face points. `photo` is the picture that prepare() in facemaker.js saved. */
export async function fit(photo) {
  const { tools, crop } = await import('./facemaker.js'), { fl, seg } = await tools();
  const pic = crop(photo, 0, 0, photo.width, SIZE, '#fff'), g = pic.getContext('2d'), found = fl.detect(pic).faceLandmarks;
  if (!found.length) throw new Error('No face found.');
  const tall = p => Math.max(...p.map(q => q.y)) - Math.min(...p.map(q => q.y)), pts = found.reduce((a, b) => (tall(b) > tall(a) ? b : a));
  await new Promise(r => setTimeout(r, 30));
  const res = seg.segment(pic), [bg, , , , , extra] = res.confidenceMasks, w = bg.width, h = bg.height, b = bg.getAsFloat32Array(), e = extra.getAsFloat32Array();
  // Glasses can't blink. The segmenter knows them as "something worn".
  const worn = Math.min(...EYES.map(([up, low]) => { let s = 0, n = 0; for (const i of [...up, ...low]) { s += e[Math.min(h - 1, pts[i].y * h | 0) * w + Math.min(w - 1, pts[i].x * w | 0)]; n++; } return s / n; }));
  const small = new OffscreenCanvas(w, h), sg = small.getContext('2d'), a = sg.createImageData(w, h);
  for (let i = 0; i < b.length; i++) { a.data[i * 4] = a.data[i * 4 + 1] = a.data[i * 4 + 2] = 255 * (1 - b[i]); a.data[i * 4 + 3] = 255; }
  res.close(); sg.putImageData(a, 0, 0);
  const big = new OffscreenCanvas(SIZE, SIZE), bc = big.getContext('2d'); bc.imageSmoothingQuality = 'high'; bc.drawImage(small, 0, 0, SIZE, SIZE);
  const d = bc.getImageData(0, 0, SIZE, SIZE).data, mask = Float32Array.from({ length: SIZE * SIZE }, (_, i) => d[i * 4] / 255), P = g.getImageData(0, 0, SIZE, SIZE).data;
  // White bands are where the original photo ended.
  const line = (n, across) => { for (let i = 0; i < SIZE; i += 3) { const j = (across ? n * SIZE + i : i * SIZE + n) * 4; if (P[j] < 250 || P[j + 1] < 250 || P[j + 2] < 250) return false; } return true; };
  let [x0, y0, x1, y1] = [0, 0, SIZE - 1, SIZE - 1];
  while (x0 < 400 && line(x0, false)) x0++; while (x1 > 624 && line(x1, false)) x1--;
  while (y0 < 400 && line(y0, true)) y0++; while (y1 > 624 && line(y1, true)) y1--;
  // The highest point of the hair, for framing.
  let top = 0; for (; top < SIZE; top++) { let n = 0; for (let x = 0; x < SIZE; x += 2) n += mask[top * SIZE + x] > 0.5; if (n > 12) break; }
  const worker = new Worker('/js/cutout.js');
  try {
    const jpeg = await new Promise((ok, no) => {
      worker.onmessage = m => (m.data.blob ? ok(m.data.blob) : no(new Error(m.data.error)));
      worker.onerror = m => no(new Error(m.message || 'The person could not be cut out.'));
      worker.postMessage({ P, mask, box: [x0, y0, x1, y1] }, [P.buffer, mask.buffer]);
    });
    const data = new Float32Array(POINTS * 3 + 6);
    pts.slice(0, POINTS).forEach((p, i) => data.set([p.x, p.y, p.z], i * 3));
    data.set([worn, x0 / SIZE, y0 / SIZE, (x1 + 1) / SIZE, (y1 + 1) / SIZE, top / SIZE], POINTS * 3);
    return new Blob([jpeg, data, Uint32Array.of(MARK)], { type: 'image/jpeg' });
  } finally { worker.terminate(); }
}

// Everything below is measured in "faces": the origin between the mouth and the nose, x along the eyes, y down
// towards the chin, z away from the camera, and 1 = from the top of the forehead to the chin.
const COMMON = `precision highp float; precision highp int;
uniform vec4 view; uniform vec2 up; uniform vec3 pivot, turn; uniform vec3 origin; uniform float FAR;
uniform float open, wide, round_, smile, brow; uniform vec4 lips; uniform vec4 marks;
vec2 photo(vec2 q){ return origin.xy+origin.z*vec2(up.x*q.x-up.y*q.y, up.y*q.x+up.x*q.y); }
mat3 rot(vec3 a){ vec3 s=sin(a), c=cos(a); return mat3(c.z,s.z,0.,-s.z,c.z,0.,0.,0.,1.)*mat3(c.y,0.,-s.y,0.,1.,0.,s.y,0.,c.y)*mat3(1.,0.,0.,0.,c.x,s.x,0.,-s.x,c.x); }
vec4 place(vec3 p, vec3 rest, float w){
  vec3 q=vec3(p.xy*(FAR+rest.z)/FAR, p.z); q=mix(q, rot(turn)*(q-pivot)+pivot, w);
  vec2 s=photo(q.xy*FAR/(FAR+q.z)); return vec4((s-view.xy)/view.zw*vec2(2.,-2.)+vec2(-1.,1.),0.,1.);
}`;
const VERT = COMMON + `
in vec4 rest; uniform float lower; out vec2 at;
void main(){
  vec3 p=rest.xyz; at=p.xy; vec2 m=(p.xy-lips.xy)/vec2(lips.z,1.);
  // The jaw: nothing moves above the upper lip, everything between the lower lip and the chin does, the neck gives way.
  float b=smoothstep(marks.x,lips.w,p.y)*(1.-smoothstep(marks.y,marks.y+.32,p.y))*(1.-smoothstep(.25,.52,abs(p.x-lips.x)));
  float gap=pow(max(0.,1.-m.x*m.x),.8); b=lower>.5 ? b+gap*(1.-b)*(1.-smoothstep(marks.y,marks.y+.32,p.y)) : b*(1.-gap);
  float near=exp(-m.x*m.x*.7-m.y*m.y*90.);
  p.x+=(p.x-lips.x)*near*(wide*.10-round_*.22+smile*.10);
  float corner=exp(-pow(abs(m.x)-1.,2.)*5.-m.y*m.y*70.);
  p.y+=open*.105*b - smile*.028*corner - open*.010*gap*near*(1.-lower);
  p.z+=open*.03*b - round_*.03*near;
  p.y-=brow*.016*exp(-pow((p.y-marks.z)/.075,2.))*(1.-smoothstep(.30,.42,abs(p.x-marks.w)));
  gl_Position=place(p,rest.xyz,rest.w);
}`;
const FRAG = `
in vec2 at; out vec4 o; uniform sampler2D skin; uniform highp sampler2D lines; uniform float lower, blink; uniform vec2 gaze; uniform vec4 eye[2];
vec2 column(float t, int row){ t=clamp(t,0.,1.)*float(${COLS - 1}); int i=int(t); return mix(texelFetch(lines,ivec2(i,row),0).xy, texelFetch(lines,ivec2(min(i+1,${COLS - 1}),row),0).xy, fract(t)); }
void main(){
  vec2 q=at; float shade=1.;
  float s=column((q.x-lips.x)/lips.z*.5+.5,2).x, edge=fwidth(q.y)*.75, side=smoothstep(-edge,edge,q.y-s);
  float cut=abs(q.x-lips.x)<lips.z ? mix(1.-side,side,lower)  : 1.; // the lower part runs on beneath the upper one, so no crack can open at the corners
  if(open<.004) cut=1.-lower;
  if(cut<=0.) discard;
  for(int e=0;e<2;e++){
    float t=(q.x-eye[e].x)/(eye[e].y-eye[e].x); if(t<=0.||t>=1.) continue;
    // Undo the closing lid: which part of the photo is seen at this height?
    vec2 l=column(t,e); float U=l.x, L=l.y, g=max(L-U,0.), C=L-.12*g, a=.055, z=.03, U2=mix(U,C,blink), L2=mix(L,C,blink), y=q.y;
    if(y>U-a&&y<=U2) q.y=U-a+(y-U+a)*a/(a+U2-U);
    else if(y>U2&&y<L2){ float k=(y-U2)/max(L2-U2,1e-5); q.y=mix(U,L,k); q-=gaze*16.*t*(1.-t)*k*(1.-k); }
    else if(y>=L2&&y<L+z) q.y=L+z-(L+z-y)*z/(z+L-L2);
    if(g>0.) shade*=1.-.18*blink*smoothstep(U-.02,U2,y)*(1.-smoothstep(U2,L2+.004,y))*smoothstep(0.,.02,g);
  }
  vec2 u=photo(q); if(u.y<0.||u.y>1.) discard;
  cut*=smoothstep(0.,.05,u.x)*smoothstep(0.,.05,1.-u.x);
  u=vec2(clamp(u.x,.001,.999)*.5,u.y); float A=texture(skin,u+vec2(.5,0.)).r*cut; o=vec4(texture(skin,u).rgb*shade*A,A);
}`;
const MOUTH_VERT = COMMON + `
in vec4 rest; out vec2 at; void main(){ at=rest.xy; vec3 p=vec3(lips.xy+rest.xy*vec2(lips.z*1.25,.17)+vec2(0.,.05),rest.z); gl_Position=place(p,p,1.); }`;
const MOUTH_FRAG = `
in vec2 at; out vec4 o; uniform float light;
void main(){
  // Behind the lips: darkness, a tongue and the upper teeth, which stay with the head while the jaw drops.
  vec2 p=vec2(at.x*1.25,at.y*.17+.05); vec3 c=mix(vec3(.16,.05,.05),vec3(.07,.02,.025),smoothstep(0.,.05,p.y));
  float tongue=1.-smoothstep(.6,1.,length(vec2(p.x/.62,(p.y-open*.115)/.045))); c=mix(c,vec3(.50,.23,.22),tongue*.75);
  float row=.024-.013*p.x*p.x, teeth=(1.-smoothstep(row-.004,row+.002,p.y))*(1.-smoothstep(.62,.86,abs(p.x)));
  float gaps=.90+.10*smoothstep(0.,.10,abs(fract(p.x*4.4+.5)-.5)*2.);
  c=mix(c,vec3(.80,.74,.67)*gaps*(1.-.7*p.x*p.x)*(.45+.55*smoothstep(-.012,.018,p.y)),teeth*.92);
  o=vec4(c*light,1.);
}`;

export class FaceHead {
  static async load(url) {
    const r = await fetch(url);
    if (!r.ok) throw new Error('This face is missing.');
    const b = await r.arrayBuffer(), n = (POINTS * 3 + 6) * 4;
    if (new DataView(b).getUint32(b.byteLength - 4, true) !== MARK) throw new Error('This face is damaged.');
    const data = new Float32Array(b.slice(b.byteLength - 4 - n, b.byteLength - 4));
    return new FaceHead(await createImageBitmap(new Blob([b], { type: 'image/jpeg' })), data);
  }
  constructor(image, data) {
    const at = i => [data[i * 3], data[i * 3 + 1], data[i * 3 + 2]], [worn, x0, y0, x1, y1, top] = data.subarray(POINTS * 3);
    // The face's own axes, so that a tilted head still blinks and talks along its own lines.
    const [ax, ay] = at(33), [bx, by] = at(263), roll = Math.atan2(by - ay, bx - ax), c = Math.cos(roll), s = Math.sin(roll), O = at(2);
    const raw = i => { const [x, y] = at(i), dx = x - O[0], dy = y - O[1]; return [c * dx + s * dy, -s * dx + c * dy]; }, h = raw(152)[1] - raw(10)[1];
    const P = Array.from({ length: POINTS }, (_, i) => { const [x, y] = raw(i); return [x / h, y / h, (at(i)[2] - O[2]) / h]; });
    const box = { x0, y0, x1, y1, top }; this.box = box; this.h = h; this.glasses = worn > 0.35;
    const chin = P[152][1], pivot = [(P[234][0] + P[454][0]) / 2, chin * 0.75, 0.28];
    // Surface
    const N = GRID + 1, rest = new Float32Array(N * N * 4), idx = [], Z = P.map(p => p[2]);
    const back = Math.max(...Z), cx = pivot[0];
    for (let r = 0; r < N; r++) for (let q = 0; q < N; q++) {
      const u = q / GRID - O[0], v = r / GRID - O[1], x = (c * u + s * v) / h, y = (-s * u + c * v) / h;
      let sum = 0, z = 0, near = 9;
      for (let i = 0; i < POINTS; i++) { const d = (P[i][0] - x) ** 2 + (P[i][1] - y) ** 2; if (d < near) near = d; const w = 1 / (d * d + 2e-7); sum += w; z += w * P[i][2]; }
      near = Math.sqrt(near); z /= sum;
      // Beyond the face the head curves away: hair and ears lie further back, up to the middle of the head.
      z = Math.min(z, 0.2); z += (Math.min(back, 0.2) + 0.1 - z) * step(0.0, 0.4, near);
      const neck = 1 - step(chin - 0.02, chin + 0.42, y + 0.25 * Math.abs(x - cx));
      rest.set([x, y, z, neck], (r * N + q) * 4);
      if (r < GRID && q < GRID) { const i = r * N + q; idx.push(i, i + N, i + 1, i + 1, i + N, i + N + 1); }
    }
    // The measured depth drops like a cliff around the face; skin doesn't.
    for (let pass = 0; pass < 3; pass++) for (const [a, b] of [[1, N], [N, 1]]) for (let i = 0; i < N; i++) {
      const row = Float32Array.from({ length: N }, (_, j) => rest[(i * b + j * a) * 4 + 2]), R = 3; let sum = 0;
      for (let k = -R; k <= R; k++) sum += row[Math.max(0, k)];
      for (let j = 0; j < N; j++) { rest[(i * b + j * a) * 4 + 2] = sum / (2 * R + 1); sum += row[Math.min(N - 1, j + R + 1)] - row[Math.max(0, j - R)]; }
    }
    // Lids and the line between the lips, as heights over evenly spaced columns.
    const lines = new Float32Array(COLS * 3 * 4), height = (ids, x) => { const p = ids.map(i => P[i]); if (x <= p[0][0]) return p[0][1]; for (let i = 1; i < p.length; i++) if (x <= p[i][0]) return p[i - 1][1] + (p[i][1] - p[i - 1][1]) * (x - p[i - 1][0]) / (p[i][0] - p[i - 1][0] || 1); return p.at(-1)[1]; };
    const eyes = EYES.map(([up, low], e) => { const a = P[up[0]][0], b = P[up.at(-1)][0]; for (let i = 0; i < COLS; i++) { const x = a + (b - a) * i / (COLS - 1); lines.set([height(up, x), height(low, x)], (e * COLS + i) * 4); } return new THREE.Vector4(a, b, 0, 0); });
    const [l, m] = [P[78], P[308]], half = Math.max(0.05, (m[0] - l[0]) / 2), mid = (l[0] + m[0]) / 2;
    for (let i = 0; i < COLS; i++) lines.set([height(SEAM, mid + half * (i / (COLS - 1) * 2 - 1))], (2 * COLS + i) * 4);
    const table = new THREE.DataTexture(lines, COLS, 3, THREE.RGBAFormat, THREE.FloatType); table.needsUpdate = true;
    const skin = new THREE.Texture(image); skin.flipY = false; skin.premultiplyAlpha = false; skin.generateMipmaps = true; skin.minFilter = THREE.LinearMipmapLinearFilter; skin.anisotropy = 8; skin.needsUpdate = true;
    // How bright the face is in this photo, for the inside of the mouth.
    const px = new OffscreenCanvas(8, 8).getContext('2d'); const f = [at(205), at(425)]; px.drawImage(image, Math.min(f[0][0], f[1][0]) * SIZE, f[0][1] * SIZE - 20, Math.abs(f[1][0] - f[0][0]) * SIZE, 40, 0, 0, 8, 8);
    const lum = px.getImageData(0, 0, 8, 8).data.reduce((t, v, i) => t + (i % 4 === 3 ? 0 : v), 0) / (192 * 255);
    const V = (...a) => new THREE['Vector' + a.length](...a);
    this.u = { view: { value: V(0, 0, 1, 1) }, up: { value: V(c, s) }, pivot: { value: V(...pivot) }, turn: { value: V(0, 0, 0) }, origin: { value: V(O[0], O[1], h) }, FAR: { value: 4.5 },
      open: { value: 0 }, wide: { value: 0 }, round_: { value: 0 }, smile: { value: 0 }, brow: { value: 0 }, blink: { value: 0 }, gaze: { value: V(0, 0) }, light: { value: Math.min(1, 0.35 + lum * 1.1) },
      lips: { value: V(mid, height(SEAM, mid), half, P[17][1]) }, marks: { value: V(P[164][1], chin, (P[105][1] + P[334][1]) / 2, P[168][0]) }, eye: { value: eyes }, skin: { value: skin }, lines: { value: table } };
    const mat = (v, f, more) => new THREE.RawShaderMaterial({ glslVersion: THREE.GLSL3, vertexShader: v, fragmentShader: COMMON + f, uniforms: { ...this.u, ...more }, side: THREE.DoubleSide, transparent: true, depthTest: false, depthWrite: false, blending: THREE.CustomBlending, blendSrc: THREE.OneFactor, blendDst: THREE.OneMinusSrcAlphaFactor });
    const geo = new THREE.BufferGeometry(); geo.setAttribute('rest', new THREE.BufferAttribute(rest, 4)); geo.setIndex(idx);
    const quad = new THREE.BufferGeometry(), qz = P[13][2] + 0.03; quad.setAttribute('rest', new THREE.BufferAttribute(Float32Array.of(-1, -0.6, qz, 1, 1, -0.6, qz, 1, 1, 1, qz, 1, -1, 1, qz, 1), 4)); quad.setIndex([0, 2, 1, 0, 3, 2]);
    this.scene = new THREE.Scene(); this.camera = new THREE.Camera();
    this.parts = [[quad, mat(MOUTH_VERT, MOUTH_FRAG)], [geo, mat(VERT, FRAG, { lower: { value: 1 } })], [geo, mat(VERT, FRAG, { lower: { value: 0 } })]].map(([g, m], i) => { const o = new THREE.Mesh(g, m); o.frustumCulled = false; o.renderOrder = i; this.scene.add(o); return o; });
  }
  /** mouth {open, wide, round} and the rest from 0 to 1; turn in radians [nod, yaw, tilt]; gaze in radians [down, right]. */
  pose({ open = 0, wide = 0, round = 0, smile = 0, brow = 0, blink = 0 }, turn = [0, 0, 0], gaze = [0, 0]) {
    const u = this.u, live = this.glasses ? 0 : 1;
    u.open.value = open; u.wide.value = wide; u.round_.value = round; u.smile.value = smile; u.brow.value = brow * (live || 0.3); u.blink.value = blink * live;
    u.turn.value.set(turn[0], turn[1], turn[2]); u.gaze.value.set(gaze[1] * 0.075 * live, gaze[0] * 0.05 * live);
    this.parts[0].visible = this.parts[1].visible = open >= 0.004;
  }
  /** Fits the picture into a w x h tile: the hair starts below the name, the shoulders end at the lower edge. */
  frame(w, h) {
    const { y1, top } = this.box, bottom = Math.min(y1 - 0.004, 1), mid = this.u.origin.value.x;
    let tall = Math.max((bottom - top) / 0.8, this.h * 1.7), across = tall * w / h;
    // Stay within the photo if that costs little; otherwise its faded sides show. The hair must stay below the name.
    const room = 0.92;
    if (across > room && across < room * 1.13) { tall = Math.max(tall * room / across, (bottom - top) / 0.86); across = tall * w / h; }
    const lo = 0.04 + across / 2, hi = 0.96 - across / 2, near = lo < hi ? Math.min(hi, Math.max(lo, mid)) : 0.5;
    const cx = mid + Math.max(-0.07, Math.min(0.07, near - mid));
    this.u.view.value.set(cx - across / 2, bottom - tall, across, tall);
  }
  dispose() { for (const m of this.parts) { m.geometry.dispose(); m.material.dispose(); } this.u.skin.value.image.close?.(); this.u.skin.value.dispose(); this.u.lines.value.dispose(); }
}
