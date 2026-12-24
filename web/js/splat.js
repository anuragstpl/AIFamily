// Draws photoreal heads: 20,018 soft 3D points ("Gaussian splats") that ride on an animatable head model.
import * as THREE from '/vendor/three/three.module.js';
const read = async url => {
  const r = await fetch(url);
  if (!r.ok) throw new Error('This 3D head is missing.');
  const b = await r.arrayBuffer(), n = new DataView(b).getUint32(4, true);
  return { b, h: JSON.parse(new TextDecoder().decode(new Uint8Array(b, 8, n))), o: 8 + n };
};
let rig;
const loadRig = () => (rig ??= read('/heads/rig.bin').then(({ b, h, o }) => {
  const W = new Float32Array(b, o, h.n * 5), D = new Int16Array(b, o + h.n * 20, h.shapes * h.n * 3), shapes = {};
  // Keep only the points each expression really moves.
  h.names.forEach((name, s) => {
    const base = s * h.n * 3, ids = [], v = [];
    for (let i = 0; i < h.n; i++) {
      const [x, y, z] = [D[base + i * 3], D[base + i * 3 + 1], D[base + i * 3 + 2]];
      if (Math.abs(x) + Math.abs(y) + Math.abs(z) > 12) { ids.push(i); v.push(x * h.scale, y * h.scale, z * h.scale); }
    }
    shapes[name] = { ids: Uint16Array.from(ids), v: Float32Array.from(v) };
  });
  return { n: h.n, W, shapes };
}).catch(e => { rig = null; throw e; }));
const VERT = `precision highp float; precision highp int;
in vec2 corner; uniform highp sampler2D pts; uniform highp sampler2D cov; uniform highp sampler2D col; in float idx;
uniform vec2 focal, view; out vec4 vCol; out vec2 vP;
void main(){
  int i=int(idx); ivec2 t=ivec2(i%256,i/256), a=ivec2((i%256)*2,i/256);
  vec4 c=modelViewMatrix*vec4(texelFetch(pts,t,0).xyz,1.); vec4 clip=projectionMatrix*c;
  vec4 u=texelFetch(cov,a,0), w=texelFetch(cov,a+ivec2(1,0),0);
  mat3 S=mat3(u.x,u.y,u.z,u.y,u.w,w.x,u.z,w.x,w.y), R=mat3(modelViewMatrix); S=R*S*transpose(R);
  float iz=1./c.z; mat3 J=mat3(focal.x*iz,0.,0., 0.,focal.y*iz,0., -focal.x*c.x*iz*iz,-focal.y*c.y*iz*iz,0.);
  mat3 P=J*S*transpose(J); float x=P[0][0]+.1,y=P[1][1]+.1,z=P[0][1];
  float m=.5*(x+y), r=length(vec2(.5*(x-y),z)), l1=m+r, l2=max(m-r,.05);
  vec2 e=vec2(z,l1-x), d=dot(e,e)<1e-6?(x>=y?vec2(1.,0.):vec2(0.,1.)):normalize(e);
  vec2 p=corner.x*d*min(sqrt(2.*l1),512.)+corner.y*vec2(d.y,-d.x)*min(sqrt(2.*l2),512.);
  vCol=texelFetch(col,t,0); vP=corner; gl_Position=vec4(clip.xy/clip.w+p/view*2.,clip.z/clip.w,1.);
}`;
const FRAG = `precision highp float; in vec4 vCol; in vec2 vP; out vec4 o;
void main(){ float A=dot(vP,vP); if(!(A<=4.)) discard; float a=clamp(exp(-A)*vCol.a,0.,1.); o=vec4(clamp(vCol.rgb,0.,1.)*a,a); }`;
const tex = (d, w, h, f, t) => { const x = new THREE.DataTexture(d, w, h, f, t); x.needsUpdate = true; return x; };

/** Draws heads with fine colour steps. A thousand faint points lie over each eye; rounding to the screen's 256 steps
 *  after every one of them adds up to green and purple stains, so round once, at the end. */
export class Painter {
  constructor(gl) {
    this.gl = gl; this.fine = gl.extensions.has('EXT_color_buffer_float') || gl.extensions.has('EXT_color_buffer_half_float');
    this.target = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, depthBuffer: false, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter });
    this.copy = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), new THREE.RawShaderMaterial({ glslVersion: THREE.GLSL3, depthTest: false, depthWrite: false, blending: THREE.NoBlending, uniforms: { t: { value: this.target.texture } },
      vertexShader: 'in vec3 position; void main(){ gl_Position=vec4(position.xy,0.,1.); }',
      fragmentShader: 'precision highp float; uniform sampler2D t; out vec4 o; void main(){ o=texelFetch(t,ivec2(gl_FragCoord.xy),0); }' }));
    this.copy.frustumCulled = false; this.flat = new THREE.Scene(); this.flat.add(this.copy); this.cam = new THREE.Camera();
  }
  /** Paints `scene` into the lower left w x h pixels. */
  draw(scene, camera, w, h) {
    const { gl, target } = this;
    if (this.fine) {
      if (target.width < w || target.height < h) target.setSize(Math.max(w, target.width), Math.max(h, target.height));
      target.viewport.set(0, 0, w, h);
      gl.setRenderTarget(target); gl.clear(); gl.render(scene, camera); gl.setRenderTarget(null);
    }
    gl.setViewport(0, 0, w, h); gl.clear();
    if (this.fine) gl.render(this.flat, this.cam); else gl.render(scene, camera);
  }
}

export class SplatHead {
  static async load(url) { const [r, f] = await Promise.all([loadRig(), read(url)]); return new SplatHead(r, f); }
  constructor(rig, { b, h, o }) {
    const n = (this.n = h.n), H = Math.ceil(n / 256);
    this.rig = rig; this.J = h.joints; this.base = new Float32Array(b, o, n * 3);
    const S = new Float32Array(b, o + n * 12, n * 3), Q = new Float32Array(b, o + n * 24, n * 4), C = new Uint8Array(b, o + n * 40, n * 4);
    const cov = new Float32Array(512 * H * 4), col = new Uint8Array(256 * H * 4);
    col.set(C);
    for (let i = 0; i < n; i++) {
      const [w, x, y, z] = Q.subarray(i * 4, i * 4 + 4);
      const R = [1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y), 2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x), 2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)];
      const s = [0, 1, 2].map(k => S[i * 3 + k] ** 2), e = (p, q) => R[p * 3] * R[q * 3] * s[0] + R[p * 3 + 1] * R[q * 3 + 1] * s[1] + R[p * 3 + 2] * R[q * 3 + 2] * s[2];
      cov.set([e(0, 0), e(0, 1), e(0, 2), e(1, 1), e(1, 2), e(2, 2)], i * 8);
    }
    this.now = new Float32Array(n * 3); this.pts = new Float32Array(256 * H * 4);
    this.ptex = tex(this.pts, 256, H, THREE.RGBAFormat, THREE.FloatType);
    const g = new THREE.InstancedBufferGeometry();
    g.setAttribute('corner', new THREE.BufferAttribute(new Float32Array([-2, -2, 2, -2, 2, 2, -2, 2]), 2)); g.setIndex([0, 1, 2, 0, 2, 3]);
    this.order = new THREE.InstancedBufferAttribute(new Float32Array(n), 1); this.order.setUsage(THREE.DynamicDrawUsage);
    g.setAttribute('idx', this.order); g.instanceCount = n;
    this.mat = new THREE.RawShaderMaterial({ glslVersion: THREE.GLSL3, side: THREE.DoubleSide, transparent: true, depthTest: false, depthWrite: false,
      vertexShader: 'uniform mat4 modelViewMatrix, projectionMatrix;\n' + VERT, fragmentShader: FRAG,
      blending: THREE.CustomBlending, blendSrc: THREE.OneFactor, blendDst: THREE.OneMinusSrcAlphaFactor,
      uniforms: { pts: { value: this.ptex }, cov: { value: tex(cov, 512, H, THREE.RGBAFormat, THREE.FloatType) }, col: { value: tex(col, 256, H, THREE.RGBAFormat, THREE.UnsignedByteType) }, focal: { value: new THREE.Vector2() }, view: { value: new THREE.Vector2() } } });
    this.mesh = new THREE.Mesh(g, this.mat); this.mesh.frustumCulled = false;
    this.key = new Float32Array(n); this.count = new Uint32Array(4097); this.mv = new THREE.Matrix4();
  }
  /** weights: ARKit expression values; neck/jaw/eyes: rotations in radians [x,y,z]. */
  pose(weights, neck = [0, 0, 0], eyes = [0, 0, 0]) {
    const { n, base, now, pts, rig: { W, shapes }, J } = this;
    now.set(base);
    for (const k in weights) {
      const a = weights[k], s = shapes[k];
      if (!s || Math.abs(a) < 0.004) continue;
      for (let j = 0, m = s.ids.length; j < m; j++) { const i = s.ids[j] * 3; now[i] += a * s.v[j * 3]; now[i + 1] += a * s.v[j * 3 + 1]; now[i + 2] += a * s.v[j * 3 + 2]; }
    }
    const M = r => new THREE.Matrix4().makeRotationFromEuler(new THREE.Euler(...r));
    const about = (m, j) => new THREE.Matrix4().makeTranslation(...J[j]).multiply(m).multiply(new THREE.Matrix4().makeTranslation(...J[j].map(v => -v)));
    const N = about(M(neck), 1), T = [new THREE.Matrix4(), N, N, N.clone().multiply(about(M(eyes), 3)), N.clone().multiply(about(M(eyes), 4))].map(m => m.elements);
    for (let i = 0; i < n; i++) {
      const x = now[i * 3], y = now[i * 3 + 1], z = now[i * 3 + 2]; let X = 0, Y = 0, Z = 0;
      for (let j = 0; j < 5; j++) { const w = W[i * 5 + j]; if (w < 0.002) continue; const e = T[j]; X += w * (e[0] * x + e[4] * y + e[8] * z + e[12]); Y += w * (e[1] * x + e[5] * y + e[9] * z + e[13]); Z += w * (e[2] * x + e[6] * y + e[10] * z + e[14]); }
      pts[i * 4] = X; pts[i * 4 + 1] = Y; pts[i * 4 + 2] = Z;
    }
    this.ptex.needsUpdate = true;
  }
  /** Back-to-front order for this camera. */
  prepare(camera, w, h) {
    this.mesh.updateMatrixWorld(); camera.updateMatrixWorld();
    const e = this.mv.multiplyMatrices(camera.matrixWorldInverse, this.mesh.matrixWorld).elements, { n, key, pts, count, order } = this;
    let lo = Infinity, hi = -Infinity;
    for (let i = 0; i < n; i++) { const z = e[2] * pts[i * 4] + e[6] * pts[i * 4 + 1] + e[10] * pts[i * 4 + 2]; key[i] = z; if (z < lo) lo = z; if (z > hi) hi = z; }
    count.fill(0); const k = 4095 / (hi - lo || 1);
    for (let i = 0; i < n; i++) count[((key[i] - lo) * k | 0) + 1]++;
    for (let i = 0; i < 4096; i++) count[i + 1] += count[i];
    // Smallest z is farthest from the camera, so this paints back to front.
    for (let i = 0; i < n; i++) order.array[count[(key[i] - lo) * k | 0]++] = i;
    order.needsUpdate = true;
    const p = camera.projectionMatrix.elements; this.mat.uniforms.focal.value.set(p[0] * w / 2, p[5] * h / 2); this.mat.uniforms.view.value.set(w, h);
  }
  dispose() { this.mesh.geometry.dispose(); for (const u of Object.values(this.mat.uniforms)) u.value.isDataTexture && u.value.dispose(); this.mat.dispose(); }
}
