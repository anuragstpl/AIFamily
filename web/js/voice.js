// Listening (microphone -> local Whisper) and speaking (natural local voices, or the ones built into Windows).
const RATE = 16000, BLOCK = 512 / RATE;

function wav(chunks) {
  const n = chunks.reduce((s, c) => s + c.length, 0), v = new DataView(new ArrayBuffer(44 + n * 2));
  const str = (o, s) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  str(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, RATE, true); v.setUint32(28, RATE * 2, true);
  v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, n * 2, true);
  let o = 44;
  for (const c of chunks) for (const x of c) { v.setInt16(o, Math.max(-1, Math.min(1, x)) * 32767, true); o += 2; }
  return new Blob([v], { type: 'audio/wav' });
}

/**
 * Cuts the microphone into utterances. "once" records a single one, "open" keeps listening.
 * Callbacks: onstate('off'|'ready'|'hearing'), onlevel(0..1), onspeech(Blob).
 */
export class Ear {
  constructor(cb) { Object.assign(this, cb); this.mode = 'off'; this.muted = false; this.noise = 0.004; this.reset(); }
  reset() { this.pre = []; this.take = null; this.loud = 0; this.quiet = 0; this.waited = 0; }
  async start(mode) {
    if (!this.ctx) {
      const media = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
      this.media = media;
      this.ctx = new AudioContext({ sampleRate: RATE });
      await this.ctx.audioWorklet.addModule('/js/worklet.js');
      const tap = new AudioWorkletNode(this.ctx, 'tap', { numberOfOutputs: 0, channelCount: 1, channelCountMode: 'explicit' });
      tap.port.onmessage = e => this.block(e.data);
      this.ctx.createMediaStreamSource(media).connect(tap);
    }
    await this.ctx.resume();
    this.reset();
    this.mode = mode;
    this.onstate('ready');
  }
  /** Stop recording; whatever was being said is still delivered. */
  stop() {
    const take = this.take;
    this.mode = 'off';
    this.media?.getTracks().forEach(t => t.stop()); // turns the microphone light off
    this.ctx?.close();
    this.ctx = this.media = null;
    this.reset();
    this.onlevel(0);
    this.onstate('off');
    if (take && take.voiced * BLOCK > 0.2) this.onspeech(wav(take.chunks));
  }
  mute(on) { if (this.muted !== on) { this.muted = on; this.reset(); } }
  block(x) {
    if (this.mode === 'off') return;
    if (this.muted) return this.onlevel(0);
    let s = 0;
    for (const v of x) s += v * v;
    const rms = Math.sqrt(s / x.length), loud = rms > Math.max(0.01, this.noise * 3);
    this.onlevel(Math.min(1, rms * 9));
    if (!loud) this.noise = this.noise * 0.97 + rms * 0.03;
    if (!this.take) {
      this.pre.push(x);
      if (this.pre.length > 0.45 / BLOCK) this.pre.shift();
      this.loud = loud ? this.loud + 1 : 0;
      this.waited++;
      if (this.loud * BLOCK > 0.1) { this.take = { chunks: this.pre, voiced: this.loud }; this.pre = []; this.quiet = 0; this.onstate('hearing'); }
      else if (this.mode === 'once' && this.waited * BLOCK > 8) this.stop();
      return;
    }
    this.take.chunks.push(x);
    if (loud) { this.take.voiced++; this.quiet = 0; } else this.quiet++;
    // Steady loud noise would otherwise never end a take.
    if (this.quiet * BLOCK > 0.85 || this.take.chunks.length * BLOCK > 28) {
      if (this.mode === 'once') return this.stop();
      const take = this.take;
      this.reset();
      this.onstate('ready');
      if (take.voiced * BLOCK > 0.25) this.onspeech(wav(take.chunks));
      if (take.chunks.length * BLOCK > 28) this.noise *= 2;
    }
  }
}

/** Finds about ten seconds of clear speech in a recording: 24 kHz mono samples, ready to be copied. */
export async function voiceSample(blob) {
  const HZ = 24000, F = 480, ctx = new OfflineAudioContext(1, 1, HZ);
  let sound;
  try { sound = await ctx.decodeAudioData(await blob.arrayBuffer()); } catch { throw new Error('That recording could not be opened. Try MP3, WAV, M4A or OGG.'); }
  const x = new Float32Array(sound.length);
  for (let c = 0; c < sound.numberOfChannels; c++) { const d = sound.getChannelData(c); for (let i = 0; i < x.length; i++) x[i] += d[i] / sound.numberOfChannels; }
  const loud = Float32Array.from({ length: Math.floor(x.length / F) }, (_, i) => { let s = 0; for (let j = i * F; j < (i + 1) * F; j++) s += x[j] * x[j]; return Math.sqrt(s / F); });
  const top = [...loud].sort((a, b) => a - b)[Math.floor(loud.length * 0.95)] ?? 0;
  if (top < 0.0005) throw new Error('That recording is silent.');
  // Short gaps between words stay; longer silences go.
  const keep = new Uint8Array(loud.length);
  loud.forEach((v, i) => { if (v > top * 0.12) keep.fill(1, Math.max(0, i - 4), i + 9); });
  const speech = [...keep.keys()].filter(i => keep[i]), want = 10 * HZ / F;
  if (speech.length * F < 5 * HZ) throw new Error('That recording has less than five seconds of speech. Use a longer one.');
  // The stretch with the most steady speech in it.
  let best = 0, most = -1;
  for (let a = 0; a + want <= speech.length; a += 25) { let s = 0; for (let i = a; i < a + want; i++) s += Math.min(1, loud[speech[i]] / top); if (s > most) { most = s; best = a; } }
  const pick = speech.slice(best, best + want), out = new Float32Array(pick.length * F);
  pick.forEach((f, i) => out.set(x.subarray(f * F, (f + 1) * F), i * F));
  let s = 0, peak = 0;
  for (const v of out) { s += v * v; peak = Math.max(peak, Math.abs(v)); }
  const gain = Math.min(0.08 / Math.sqrt(s / out.length), 0.98 / peak);
  return out.map(v => v * gain);
}

const FEMALE = /female|zira|hazel|susan|kalpana|heera|neerja|swara|aria|jenny|libby|sonia|sabina|helena|hortense|hedda|elsa|haruka|heami|huihui|samantha|victoria/i;
const MALE = /\bmale|david|mark|george|hemant|ravi|prabhat|madhur|guy|ryan|james|pablo|paul|stefan|cosimo|ichiro|kangkang|daniel|alex/i;
const WOMAN = /mother|mom|mum|sister|wife|daughter|aunt|grandma|grandmother|girlfriend|niece|dadi|nani/i;
const MAN = /father|dad|brother|husband|\bson\b|uncle|grandpa|grandfather|boyfriend|nephew|dada|nana/i;
export const speechLang = l => (l === 'hinglish' || l === 'auto' ? 'hi' : l || 'en');

export const voices = () => speechSynthesis.getVoices();
/** The natural voices: five women, then five men. */
export const NATURAL = ['Asha', 'Clara', 'Leela', 'Nora', 'Tara', 'Arjun', 'Ben', 'Dev', 'Owen', 'Ravi'].map((label, id) => ({ id, label, name: `natural:${id}`, woman: id < 5 }));

/** The language a line is really in: someone who speaks Hindi may still answer in English, and the other way round. */
const SCRIPTS = [['bn', /[\u0980-\u09ff]/], ['pa', /[\u0a00-\u0a7f]/], ['gu', /[\u0a80-\u0aff]/], ['ta', /[\u0b80-\u0bff]/], ['te', /[\u0c00-\u0c7f]/], ['kn', /[\u0c80-\u0cff]/], ['ml', /[\u0d00-\u0d7f]/], ['ur', /[\u0600-\u06ff]/]];
const LATIN = /^[\u0000-\u024f\u1e00-\u206f\u20a0-\u20bf]*$/;
export function lineLang(language, text = '') {
  const code = speechLang(language);
  if (/[\u0900-\u097f]/.test(text)) return code === 'mr' ? 'mr' : 'hi';
  if (language === 'auto') return SCRIPTS.find(s => s[1].test(text))?.[0] ?? 'en';
  if (language !== 'hinglish' && /[a-z]/i.test(text) && LATIN.test(text) && /^(hi|bn|ta|te|mr|gu|kn|ml|pa|ur|ru|ar|ja|ko|zh)$/.test(code)) return 'en';
  return code;
}

/** `natural` is the engine's status; its voices win whenever they know the language. `copier` gives them a copied voice.
 * A voice name is '' (as the family setting says), 'cloud', 'cloud:<id>', 'local', 'natural:<n>', 'copy' or a Windows voice. */
export function voiceFor(member, language, rank, natural, copier, cloud, text) {
  const { name, pitch, rate } = member.voice, code = lineLang(language, text), woman = member.gender ? member.gender === 'woman' : WOMAN.test(member.relationship), man = member.gender ? member.gender === 'man' : MAN.test(member.relationship);
  const all = voices(), named = all.find(v => v.name === name);
  if (named) return { voice: named, pitch, rate };
  const mine = name === 'copy' && member.voiceprint && copier?.installed;
  if (cloud?.on && cloud.voices.length && (name.startsWith('cloud') || (!name && cloud.first))) {
    const own = v => v.locale.startsWith(speechLang(language)), sex = v => !(woman || man) || v.gender === (woman ? 'female' : 'male');
    const pools = [v => own(v) && sex(v), own, v => v.locale.startsWith('en') && sex(v), () => true].map(f => cloud.voices.filter(f)), pool = pools.find(p => p.length);
    const pick = cloud.voices.find(v => name === `cloud:${v.id}`) ?? pool[rank % pool.length], spare = NATURAL.filter(v => (woman ? v.woman : man ? !v.woman : true));
    return { cloud: pick.id, natural: spare[rank % spare.length], code, pitch, rate };
  }
  if (natural?.installed && natural.languages.includes(code)) {
    if (mine) return { natural: NATURAL[member.voiceprint.base], copied: true, code, pitch, rate };
    const pool = NATURAL.filter(v => (woman ? v.woman : man ? !v.woman : true));
    return { natural: NATURAL.find(v => v.name === name) ?? pool[rank % pool.length], code, pitch, rate };
  }
  const local = all.filter(v => v.lang.toLowerCase().startsWith(code)), want = woman ? FEMALE : man ? MALE : null;
  const fit = want ? local.filter(v => want.test(v.name)) : local, pool = fit.length ? fit : local;
  // Family members sharing one voice still sound different.
  const own = pitch * [1, 1.16, 0.88, 1.3, 0.8][Math.floor(rank / Math.max(1, pool.length)) % 5];
  return { voice: pool[rank % pool.length] ?? null, pitch: own, rate };
}

/** Reads mouth shapes out of speech: loudness opens the jaw, bright sounds widen the lips, dark ones round them. */
class Lips {
  constructor(ctx) { this.node = new AnalyserNode(ctx, { fftSize: 1024, smoothingTimeConstant: 0.35 }); this.wave = new Float32Array(1024); this.bins = new Uint8Array(512); this.hz = ctx.sampleRate / 1024; this.peak = 0.1; }
  read() {
    this.node.getFloatTimeDomainData(this.wave);
    this.node.getByteFrequencyData(this.bins);
    const rms = Math.sqrt(this.wave.reduce((s, v) => s + v * v, 0) / 1024);
    this.peak = Math.max(this.peak * 0.998, rms, 0.03);
    const band = (a, b) => { let s = 0, i = Math.round(a / this.hz), n = Math.round(b / this.hz); for (let j = i; j < n; j++) s += this.bins[j]; return s / (n - i) / 255; };
    const low = band(250, 700), mid = band(900, 2600), high = band(3500, 8000), loud = Math.min(1, rms / this.peak * 1.25);
    // Hisses like "s" are loud but made with the teeth together.
    const hiss = Math.max(0, Math.min(1, (high - mid) * 3));
    return { open: loud < 0.07 ? 0 : loud ** 0.7 * (1 - hiss * 0.7), wide: Math.max(0, Math.min(1, (mid - low * 0.55) * 3 + hiss * 0.5)) * Math.min(1, loud * 2), round: Math.max(0, Math.min(1, (low - mid * 1.3) * 2.2)) * Math.min(1, loud * 2) };
  }
}

/** Speaks queued lines one after another. Callbacks: onstart(line), onword(line), onsound(line, lips), onend(line), onidle(), onerror(e). */
export class Mouth {
  constructor(cb) { Object.assign(this, cb); this.queue = []; this.now = null; this.silent = false; }
  get busy() { return !!this.now || this.queue.length > 0; }
  say(line) {
    if (line.natural && !this.silent) {
      // Prepared while earlier lines are still being spoken, so there is no gap between them.
      line.stop = new AbortController();
      line.audio = this.render(line);
      line.audio.catch(() => {});
    }
    this.queue.push(line);
    if (!this.now) this.next();
  }
  async render(line) {
    this.ctx ??= new AudioContext();
    const pitch = Math.max(0.7, Math.min(1.4, line.pitch));
    // Playing faster raises the pitch; speaking slower to begin with keeps the pace.
    const r = await fetch('/api/speak', { method: 'POST', signal: line.stop.signal, headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: line.text, language: line.code, voice: line.natural.id, speed: line.rate / pitch, member: line.copied ? line.member : undefined, cloud: line.cloud }) });
    if (!r.ok) throw new Error((await r.json()).error);
    if (r.headers.get('x-note')) this.onnote?.(r.headers.get('x-note'));
    return { pitch, sound: await this.ctx.decodeAudioData(await r.arrayBuffer()) };
  }
  next() {
    const line = this.queue.shift();
    this.now = line ?? null;
    if (!line) return this.onidle();
    let over = false, beat, timer;
    line.done = () => { if (over) return; over = true; clearTimeout(timer); clearInterval(beat); this.onend(line); if (this.now === line) this.next(); };
    if (line.audio) return this.play(line, () => over);
    const est = 900 + line.text.length * 95 / (line.rate || 1);
    if (this.silent || !line.voice) {
      // No voice for this language: move the lips while the caption is read.
      this.onstart(line);
      beat = setInterval(() => this.onword(line), 260);
      timer = setTimeout(line.done, Math.min(est, 9000) * 0.7);
      return;
    }
    const u = (this.utterance = new SpeechSynthesisUtterance(line.text)); // kept, or Chromium may collect it mid-sentence
    u.voice = line.voice; u.lang = line.voice.lang;
    u.pitch = Math.max(0, Math.min(2, line.pitch)); u.rate = Math.max(0.5, Math.min(2, line.rate));
    u.onstart = () => { clearTimeout(timer); timer = setTimeout(() => { speechSynthesis.cancel(); line.done(); }, est * 2.5 + 4000); this.onstart(line); };
    u.onboundary = () => this.onword(line);
    u.onend = u.onerror = line.done;
    timer = setTimeout(() => { speechSynthesis.cancel(); this.onstart(line); line.done(); }, 6000);
    speechSynthesis.speak(u);
  }
  async play(line, over) {
    try {
      const { sound, pitch } = await line.audio;
      if (over()) return;
      await this.ctx.resume();
      const src = new AudioBufferSourceNode(this.ctx, { buffer: sound, playbackRate: pitch }), lips = new Lips(this.ctx);
      src.connect(lips.node).connect(this.ctx.destination);
      line.source = src;
      src.onended = line.done;
      this.onstart(line);
      src.start();
      const follow = () => { if (over()) return; this.onsound(line, lips.read()); requestAnimationFrame(follow); };
      follow();
    } catch (e) {
      if (over()) return;
      this.onstart(line);
      this.onerror(e);
      line.done();
    }
  }
  hush() {
    const lines = [this.now, ...this.queue].filter(Boolean);
    this.queue = [];
    this.now = null;
    speechSynthesis.cancel();
    for (const l of lines) l.stop?.abort();
    const line = lines[0];
    line?.done?.();
    try { line?.source?.stop(); } catch { /* it had not started */ }
    this.onidle();
  }
}
