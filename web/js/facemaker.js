// Finds the face in a photo and prepares what the avatar builder needs: the head cut out on white, and 68
// measured points. Everything runs on this computer; the photo is never uploaded anywhere else.
import { FaceLandmarker, ImageSegmenter } from '/vendor/mediapipe/vision_bundle.mjs';

const WASM = { wasmLoaderPath: '/vendor/mediapipe/vision_wasm_internal.js', wasmBinaryPath: '/vendor/mediapipe/vision_wasm_internal.wasm' };
/** MediaPipe's face mesh points that correspond to the standard 68 landmarks. */
const MP68 = [162, 234, 93, 58, 172, 136, 149, 148, 152, 377, 378, 365, 397, 288, 323, 454, 389, 71, 63, 105, 66, 107, 336, 296, 334, 293, 301, 168, 197, 5, 4, 75, 97, 2, 326, 305, 33, 160, 158, 133, 153, 144, 362, 385, 387, 263, 373, 380, 61, 39, 37, 0, 267, 269, 291, 405, 314, 17, 84, 181, 78, 82, 13, 312, 308, 317, 14, 87];
const SIDE = 518; // must match SIDE in sculpt.rs

let ready;
/** The face finder and the person cutter. */
export const tools = () => (ready ??= Promise.all([
  FaceLandmarker.createFromOptions(WASM, { baseOptions: { modelAssetPath: '/vendor/mediapipe/face_landmarker.task', delegate: 'CPU' }, runningMode: 'IMAGE', numFaces: 4, outputFacialTransformationMatrixes: true }),
  ImageSegmenter.createFromOptions(WASM, { baseOptions: { modelAssetPath: '/vendor/mediapipe/selfie_multiclass.tflite', delegate: 'CPU' }, runningMode: 'IMAGE', outputConfidenceMasks: true, outputCategoryMask: false }),
]).then(([fl, seg]) => ({ fl, seg })).catch(e => { ready = null; throw e; }));

export function crop(src, x, y, size, out, fill) {
  const c = new OffscreenCanvas(out, out), g = c.getContext('2d', { willReadFrequently: true });
  g.fillStyle = fill;
  g.fillRect(0, 0, out, out);
  g.imageSmoothingQuality = 'high';
  g.drawImage(src, -x * out / size, -y * out / size, src.width * out / size, src.height * out / size);
  return c;
}
const bounds = pts => {
  const xs = pts.map(p => p.x), ys = pts.map(p => p.y);
  const x0 = Math.min(...xs), x1 = Math.max(...xs), y0 = Math.min(...ys), y1 = Math.max(...ys);
  return { cx: (x0 + x1) / 2, cy: (y0 + y1) / 2, w: x1 - x0, h: y1 - y0 };
};

/** The largest face anywhere in the picture, in pixels. The detector misses small faces, so zoom in step by step. */
function findFace(fl, img) {
  const { width: W, height: H } = img, side = Math.max(W, H), short = Math.min(W, H);
  let best = null;
  const look = (x, y, size) => {
    for (const pts of fl.detect(crop(img, x, y, size, 640, '#888')).faceLandmarks) {
      const b = bounds(pts), f = { cx: x + b.cx * size, cy: y + b.cy * size, h: b.h * size };
      if (!best || f.h > best.h) best = f;
    }
  };
  look((W - side) / 2, (H - side) / 2, side);
  for (const zoom of [1, 0.6, 0.38]) {
    if (best) break;
    const s = short * zoom, step = s / 2;
    for (let y = 0; y <= H - s + 1; y += step) for (let x = 0; x <= W - s + 1; x += step) look(x, y, s);
  }
  return best;
}

/** -> {photo: JPEG for showing, source: Blob for the builder, warning, whole: false if the photo cuts the head off} */
export async function prepare(file) {
  let img;
  try { img = await createImageBitmap(file); } catch { throw new Error('That picture could not be opened. Try a JPEG or PNG.'); }
  const { fl, seg } = await tools(), found = findFace(fl, img);
  if (!found) throw new Error('No face found. Use a clear, front-facing photo with the whole face visible.');
  if (found.h < 60) throw new Error('The face in this photo is too small. Use a closer picture.');

  const size = found.h * 2.25, x = found.cx - size / 2, y = found.cy - size / 2 - found.h * 0.12, S = 1024;
  const big = crop(img, x, y, size, S, '#fff'), r = fl.detect(big);
  if (!r.faceLandmarks.length) throw new Error('The face is not clear enough. Try a sharper, front-facing photo.');
  let k = 0;
  r.faceLandmarks.forEach((p, i) => { if (bounds(p).h > bounds(r.faceLandmarks[k]).h) k = i; });
  const pts = r.faceLandmarks[k], m = r.facialTransformationMatrixes[k].data;
  const turn = Math.abs(Math.atan2(m[8], m[10])) * 180 / Math.PI;

  // Fade everything that isn't the person to white.
  const res = seg.segment(big), mask = res.confidenceMasks[0], bg = mask.getAsFloat32Array(), mw = mask.width, mh = mask.height;
  const small = new OffscreenCanvas(mw, mh), sg = small.getContext('2d'), a = sg.createImageData(mw, mh);
  for (let i = 0; i < bg.length; i++) a.data[i * 4 + 3] = 255 * Math.min(1, Math.max(0, (1 - bg[i] - 0.35) / 0.45));
  res.close();
  sg.putImageData(a, 0, 0);
  const cut = new OffscreenCanvas(S, S), g = cut.getContext('2d');
  g.imageSmoothingQuality = 'high';
  g.drawImage(small, 0, 0, S, S);
  g.globalCompositeOperation = 'source-in';
  g.drawImage(big, 0, 0);
  // Nothing exists beyond the edges of the photo, whatever the mask thinks.
  g.globalCompositeOperation = 'destination-in';
  g.fillRect(-x * S / size, -y * S / size, img.width * S / size, img.height * S / size);
  g.globalCompositeOperation = 'destination-over';
  g.fillStyle = '#fff';
  g.fillRect(0, 0, S, S);
  const o = crop(cut, 0, 0, S, SIDE, '#fff').getContext('2d').getImageData(0, 0, SIDE, SIDE).data;
  const rgb = new Uint8Array(SIDE * SIDE * 3);
  for (let i = 0; i < SIDE * SIDE; i++) rgb.set(o.subarray(i * 4, i * 4 + 3), i * 3);
  const { cx, cy, h } = found, whole = cy - h * 0.92 >= 0 && cy + h * 0.6 <= img.height && cx - h * 0.62 >= 0 && cx + h * 0.62 <= img.width;
  return {
    whole,
    photo: await big.convertToBlob({ type: 'image/jpeg', quality: 0.92 }),
    source: new Blob([Float32Array.from(MP68.flatMap(i => [pts[i].x, pts[i].y])), rgb]),
    warning: turn > 25 ? 'This photo is taken from the side. A front-facing one will look better.' : null,
  };
}
