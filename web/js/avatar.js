// Animates and draws every family member. One WebGL context serves every tile on the page.
import * as THREE from '/vendor/three/three.module.js';
import { GLTFLoader } from '/vendor/three/addons/loaders/GLTFLoader.js';
import { FaceHead } from './face.js';
import { SplatHead, Painter } from './splat.js';

const dispose = o => o.traverse(x => {
  x.geometry?.dispose();
  for (const m of [x.material].flat()) if (m) { for (const v of Object.values(m)) v?.isTexture && v.dispose(); m.dispose(); }
});
const wave = (t, ...f) => f.reduce((s, x, i) => s + Math.sin(t * x + i * 2.1), 0) / f.length;

/** One animated person. Set `talking`, `sound`, `look` and `attentive`; call `update` every frame. */
class Figure {
  constructor() {
    this.phase = Math.random() * 100;
    this.nextBlink = 1 + Math.random() * 3;
    this.glance = [0, 0]; this.nextGlance = 1;
    this.talking = false; this.look = 0; this.attentive = false;
    /** What the mouth is doing right now, {open, wide, round} from 0 to 1; null while there is no audio to follow. */
    this.sound = null;
    this.level = 0; this.mouth = { open: 0, wide: 0, round: 0 }; this.yaw = 0; this.warm = 0;
  }
  async load(avatar) {
    if (avatar.kind === 'glb') return this.loadModel(avatar.modelUrl ?? `/media/${avatar.model}`);
    if (avatar.face && !avatar.photoUrl) {
      try { this.face = await FaceHead.load(`/media/${avatar.face}`); ({ scene: this.scene, camera: this.camera } = this.face); return this; }
      catch (e) { console.error('face', e); }
    }
    if (avatar.model) return this.loadHead(`/media/${avatar.model}`);
    const photo = avatar.photoUrl ?? (avatar.photo && `/media/${avatar.photo}`);
    if (photo) this.photo = await createImageBitmap(await (await fetch(photo)).blob());
    else this.initial = [...(avatar.name || '?').trim()][0]?.toUpperCase() ?? '?';
    return this;
  }
  async loadHead(url) {
    this.head = await SplatHead.load(url);
    this.scene = new THREE.Scene();
    this.scene.add(this.head.mesh);
    this.camera = new THREE.PerspectiveCamera(15, 1, 0.1, 10);
    // The model ends in a ragged edge below the shoulders; frame it so that part falls outside the picture.
    const y = Float32Array.from({ length: this.head.n }, (_, i) => this.head.base[i * 3 + 1]).sort(), at = q => y[Math.floor(q * (y.length - 1))];
    this.span = { top: at(0.999), bottom: at(0.002) + 0.034 };
    return this;
  }
  async loadModel(url) {
    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(24, 1, 1, 400);
    this.camera.position.set(0, 0.5, 74);
    this.camera.lookAt(0, -1.6, 0);
    const key = new THREE.DirectionalLight('#fff1de', 2.1), rim = new THREE.DirectionalLight('#cfe4ff', 1.1);
    key.position.set(-20, 26, 50);
    rim.position.set(30, 20, -30);
    this.pivot = new THREE.Group();
    this.scene.add(new THREE.HemisphereLight('#ffffff', '#b99a85', 1.75), key, rim, this.pivot);
    const { scene } = await new GLTFLoader().loadAsync(url);
    const box = new THREE.Box3().setFromObject(scene), size = box.getSize(new THREE.Vector3()), mid = box.getCenter(new THREE.Vector3());
    // For a full body, frame the head and shoulders.
    const full = size.y > size.x * 1.5 && size.y > size.z * 2, view = full ? size.y * 0.24 : Math.max(size.x, size.y);
    const k = 25 / (view || 1);
    scene.scale.setScalar(k);
    scene.position.set(-mid.x * k, -(full ? box.max.y - view * 0.52 : mid.y) * k - 1, -mid.z * k);
    this.morphs = { open: [], blink: [] };
    scene.traverse(o => {
      if (o.isBone && /head$/i.test(o.name)) this.bone ??= { o, q: o.quaternion.clone() };
      for (const [name, i] of Object.entries(o.morphTargetDictionary ?? {})) {
        if (/^(jawOpen|mouthOpen|viseme_aa|aa|A)$/i.test(name)) this.morphs.open.push([o, i]);
        if (/blink/i.test(name)) this.morphs.blink.push([o, i]);
      }
      if (o.isMesh) o.frustumCulled = false;
    });
    this.pivot.add(scene);
    return this;
  }
  update(t, dt) {
    const p = t + this.phase, ease = 1 - Math.exp(-dt * 5), snap = 1 - Math.exp(-dt * 26);
    // Without audio to follow, two unrelated rhythms read as syllables; `level` spikes on every spoken word.
    this.level *= Math.exp(-dt * 7);
    const syll = (Math.abs(Math.sin(p * 11.3)) * 0.6 + Math.abs(Math.sin(p * 7.1 + 1)) * 0.4) * (0.4 + this.level * 0.5);
    const want = !this.talking ? { open: 0, wide: 0, round: 0 } : this.sound ?? { open: syll, wide: 0.3 + 0.3 * Math.sin(p * 5), round: 0.3 - 0.3 * Math.sin(p * 5) };
    for (const k in this.mouth) this.mouth[k] += (want[k] - this.mouth[k]) * snap;
    this.nextBlink -= dt;
    if (this.nextBlink < -0.2) this.nextBlink = 1.6 + Math.random() * 4;
    const blink = this.nextBlink < 0 ? Math.sin((-this.nextBlink / 0.2) * Math.PI) : 0;
    // Eyes jump between points instead of drifting.
    if ((this.nextGlance -= dt) < 0) {
      this.nextGlance = 0.8 + Math.random() * 2.6;
      const wide = this.talking || this.attentive ? 0.05 : 0.12;
      this.glance = Math.random() < 0.45 ? [0, 0] : [(Math.random() - 0.5) * wide, (Math.random() - 0.5) * wide * 2];
    }
    this.yaw += (this.look - this.yaw) * ease;
    this.warm += ((this.talking ? 1 : this.attentive ? 0.7 : 0.35) - this.warm) * ease;
    const lively = this.talking ? 1 : 0.45, nod = this.talking ? this.mouth.open * 0.035 : 0;
    const rot = [wave(p, 0.9, 1.7) * 0.03 * lively + nod, this.yaw + wave(p, 0.53, 1.3, 0.21) * 0.085 * lively, wave(p, 0.41, 0.77) * 0.035 + (this.attentive ? 0.05 : 0)];
    if (this.face) {
      const { open, wide, round } = this.mouth, brow = Math.max(0, wave(p, 0.6, 1.9)) * lively;
      this.face.pose({ open: open * 0.75, wide, round, smile: Math.max(0, this.warm - 0.35) * 0.7, brow: brow * 0.7, blink }, [rot[0], rot[1], rot[2] * 0.8], [this.glance[0], this.glance[1]]);
    } else if (this.head) {
      const { open, wide, round } = this.mouth, smile = this.warm * (0.32 - 0.12 * open), brow = Math.max(0, wave(p, 0.6, 1.9)) * 0.45 * lively;
      this.head.pose({
        jawOpen: open * 0.42, mouthFunnel: round * open * 0.6, mouthPucker: round * 0.45, mouthStretchLeft: wide * 0.25, mouthStretchRight: wide * 0.25,
        mouthLowerDownLeft: open * 0.25, mouthLowerDownRight: open * 0.25, mouthUpperUpLeft: open * wide * 0.25, mouthUpperUpRight: open * wide * 0.25,
        mouthSmileLeft: smile, mouthSmileRight: smile, cheekSquintLeft: smile * 0.4, cheekSquintRight: smile * 0.4,
        eyeBlinkLeft: blink, eyeBlinkRight: blink, browInnerUp: brow, browOuterUpLeft: brow * 0.5, browOuterUpRight: brow * 0.5,
      }, rot, [this.glance[0] - rot[0] * 0.5, this.glance[1] - rot[1] * 0.35, 0]);
    } else if (this.pivot) {
      for (const [o, i] of this.morphs.open) o.morphTargetInfluences[i] = this.mouth.open * 0.7;
      for (const [o, i] of this.morphs.blink) o.morphTargetInfluences[i] = blink;
      if (this.bone) this.bone.o.quaternion.copy(this.bone.q).multiply(new THREE.Quaternion().setFromEuler(new THREE.Euler(...rot)));
      else this.pivot.rotation.set(...rot);
      this.pivot.position.y = this.morphs.open.length ? 0 : this.mouth.open * 0.25;
    }
  }
  /** Until there is a 3D head: the photo itself, or an initial. */
  paint(g, w, h) {
    if (this.photo) {
      const k = Math.max(w / this.photo.width, h / this.photo.height) * (1 + this.mouth.open * 0.012), W = this.photo.width * k, H = this.photo.height * k;
      g.drawImage(this.photo, (w - W) / 2, (h - H) * 0.4, W, H);
      return;
    }
    const r = Math.min(w, h) * (0.29 + this.mouth.open * 0.02);
    g.fillStyle = 'rgba(255,250,240,.55)';
    g.beginPath(); g.arc(w / 2, h * 0.45, r, 0, 7); g.fill();
    g.fillStyle = '#1d1712'; g.textAlign = 'center'; g.textBaseline = 'middle';
    g.font = `600 ${r}px ${getComputedStyle(document.body).fontFamily}`;
    g.fillText(this.initial, w / 2, h * 0.46);
  }
  dispose() { this.face?.dispose(); this.head?.dispose(); this.photo?.close(); if (this.pivot) dispose(this.pivot); }
}

/** Draws any number of figures, each into its own 2D canvas. */
export class Stage {
  constructor() {
    this.views = new Map(); // canvas -> {figure, key, last}
    try {
      this.gl = new THREE.WebGLRenderer({ alpha: true, antialias: true });
      this.gl.toneMapping = THREE.NoToneMapping;
      this.gl.setClearColor(0, 0);
      this.gl.setPixelRatio(1);
      this.painter = new Painter(this.gl);
    } catch { this.gl = null; }
    this.last = 0;
    const loop = now => { requestAnimationFrame(loop); if (now - this.last > 30) { this.last = now; this.draw(now); } };
    requestAnimationFrame(loop);
  }
  /** Show `avatar` on `canvas`; `key` changes whenever the avatar needs rebuilding. */
  async show(canvas, avatar, key) {
    const old = this.views.get(canvas);
    if (old?.key === key) return old.figure;
    const view = { key, figure: old?.figure, last: 0 };
    this.views.set(canvas, view);
    let fig = null;
    try { fig = await new Figure().load(avatar); }
    catch (e) { console.error('avatar', e); fig = await new Figure().load({ name: avatar.name }); }
    if (this.views.get(canvas) !== view) { fig.dispose(); return null; }
    if (old?.figure) { const { talking, look, attentive } = old.figure; Object.assign(fig, { talking, look, attentive }); old.figure.dispose(); }
    view.figure = fig;
    return fig;
  }
  drop(canvas) { this.views.get(canvas)?.figure?.dispose(); this.views.delete(canvas); }
  figure(canvas) { return this.views.get(canvas)?.figure; }
  draw(now) {
    if (document.hidden) return;
    const dpr = Math.min(2, devicePixelRatio), jobs = [];
    let W = 1, H = 1;
    for (const [canvas, view] of this.views) {
      if (!canvas.isConnected) { this.drop(canvas); continue; }
      const { figure } = view, r = canvas.getBoundingClientRect();
      if (!figure || !r.width || r.bottom < 0 || r.top > innerHeight) continue;
      // Quiet people need fewer frames; that keeps a big family smooth.
      if (!figure.talking && now - view.last < (this.views.size > 4 ? 62 : 45)) continue;
      const w = Math.round(r.width * dpr), h = Math.round(r.height * dpr);
      jobs.push([canvas, view, w, h]);
      if (figure.scene) { W = Math.max(W, w); H = Math.max(H, h); }
    }
    const s = this.gl?.domElement;
    if (s && (s.width < W || s.height < H)) this.gl.setSize(Math.max(W, s.width), Math.max(H, s.height), false);
    for (const [canvas, view, w, h] of jobs) {
      const fig = view.figure, dt = Math.min(0.1, (now - view.last) / 1000);
      view.last = now;
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      fig.update(now / 1000, dt);
      const g = canvas.getContext('2d');
      g.clearRect(0, 0, w, h);
      if (!fig.scene) { fig.paint(g, w, h); continue; }
      if (!this.gl) continue;
      if (fig.face) fig.face.frame(w, h);
      else if (fig.head) {
        fig.camera.aspect = w / h;
        const { top, bottom } = fig.span, tall = Math.max((top - bottom) * 1.2, 0.27 / fig.camera.aspect);
        fig.camera.position.set(0, bottom + tall / 2, 1.32);
        fig.camera.fov = 2 * Math.atan(tall / 2 / 1.32) * 180 / Math.PI;
      } else { fig.camera.aspect = w / h; fig.camera.zoom = Math.min(1, (w / h) / 0.82); // keep the whole head in view on tall, narrow tiles
      }
      if (!fig.face) fig.camera.updateProjectionMatrix();
      fig.head?.prepare(fig.camera, w, h);
      if (fig.head) this.painter.draw(fig.scene, fig.camera, w, h);
      else { this.gl.setViewport(0, 0, w, h); this.gl.clear(); this.gl.render(fig.scene, fig.camera); }
      g.drawImage(s, 0, s.height - h, w, h, 0, 0, w, h);
    }
  }
}
