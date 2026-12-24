import { fill, h, icon, api, toast, act, confirmButton, field, select } from './kit.js';
import { Stage } from './avatar.js';
import { Ear, Mouth, voices, voiceFor, voiceSample, NATURAL, speechLang } from './voice.js';
import { LOOKS, HAIR, EXTRAS, ROLES, PARTS, TRAITS, character, face } from './people.js';

const $ = id => document.getElementById(id);
const TONES = ['#f2b84b', '#ef9a86', '#9cc9e8', '#b9d78a', '#d7b3e0', '#f0c9a0', '#8fd1bf', '#f3a6bd'];
const RELATIONS = ['Mother', 'Father', 'Sister', 'Brother', 'Wife', 'Husband', 'Daughter', 'Son', 'Grandmother', 'Grandfather', 'Aunt', 'Uncle', 'Cousin', 'Friend'];
const LANGS = [['auto', 'Whichever I speak'], ['en', 'English'], ['hi', 'Hindi'], ['hinglish', 'Hinglish'], ['bn', 'Bengali'], ['ta', 'Tamil'], ['te', 'Telugu'], ['mr', 'Marathi'], ['gu', 'Gujarati'], ['kn', 'Kannada'], ['ml', 'Malayalam'], ['pa', 'Punjabi'], ['ur', 'Urdu'], ['es', 'Spanish'], ['fr', 'French'], ['de', 'German'], ['it', 'Italian'], ['pt', 'Portuguese'], ['ru', 'Russian'], ['ar', 'Arabic'], ['ja', 'Japanese'], ['ko', 'Korean'], ['zh', 'Chinese']];
const KINDS = {
  ollama: { label: 'Ollama (on this computer)', name: 'Ollama', url: 'http://127.0.0.1:11434' },
  openai: { label: 'OpenAI or compatible', name: 'OpenAI', url: 'https://api.openai.com/v1', note: 'Also works with LM Studio, Groq, OpenRouter, Gemini and others: use their OpenAI-compatible address.' },
  anthropic: { label: 'Claude (Anthropic)', name: 'Claude', url: 'https://api.anthropic.com' },
};

let S = { members: [], avatars: [], providers: [], settings: {}, whisper: { models: [] }, hindi: {}, heads: {}, voices: { languages: [] }, clones: {}, people: {}, cloud: { on: false, voices: [] } };
let chosen = null;
const stage = new Stage();
const tiles = new Map(); // member id -> {el, canvas, caption}
const tone = m => m?.color || TONES[(m?.id ?? 0) % TONES.length];
const member = id => S.members.find(m => m.id === id);
const circles = () => [...new Set(S.members.map(m => m.circle))];
/** The group in the room, or null for everyone. */
const circle = () => (circles().length > 1 && circles().includes(localStorage.circle) ? localStorage.circle : null);
const inRoom = m => !!m && (!circle() || m.circle === circle());
const lang = m => m?.language || S.settings.language;
const avatarOf = m => S.avatars.find(a => a.id === m.avatar_id) ?? { kind: 'none', id: 0, name: m.name };
const avatarKey = a => JSON.stringify([a.id, a.model, a.photo, a.model || a.photo ? 0 : a.name]);
/** What to say about an avatar whose 3D head isn't there yet. */
const headNote = a => (a.error ? '3D failed' : !a.source ? '' : !S.heads.installed ? (S.heads.progress != null ? `Downloading 3D builder, ${S.heads.progress}%` : 'Photo only') : S.heads.making === a.id ? `Making 3D head, ${S.heads.percent}%` : 'Waiting to be made in 3D');
const patch = async (id, p) => { const m = await api('PATCH', `/members/${id}`, p); S.members = S.members.map(x => (x.id === id ? m : x)); return m; };

/** A one-time download that shows its own progress; `done` runs once it is ready. */
function installer(key, path, about, done) {
  const box = h('.stack');
  const draw = () => {
    const x = S[key];
    if (x.installed && x.progress == null) return done(box);
    fill(box, h('p.muted', {}, about),
      x.progress != null ? h('.stack', {}, h('.bar', { role: 'progressbar', 'aria-valuenow': x.progress, 'aria-label': 'Download' }, h('i', { style: { width: x.progress + '%' } })), h('span.muted', {}, `Downloading, ${x.progress}%`))
        : h('.row', {}, h('button.btn.quiet', { type: 'button', onclick: act(async () => { S[key] = await api('POST', path); draw(); }) }, `Download (${x.mb >= 1000 ? (x.mb / 1000).toFixed(1) + ' GB' : x.mb + ' MB'})`)),
      x.error ? h('p', { style: { color: 'var(--alert)' } }, x.error) : '');
    if (x.progress != null) setTimeout(async () => { try { S[key] = await api('GET', path); } catch { /* try again */ } if (box.isConnected) draw(); }, 1000);
  };
  draw();
  return box;
}
const peopleSetup = done => installer('people', '/people', 'Made-up faces are drawn on this computer. Setting that up is a one-time download, for personal use.', done);
const hindiSetup = done => installer('hindi', '/hindi', 'Hindi needs its own listening model: Whisper gets most Hindi words wrong. A one-time download, and it stays on this computer.', done);
const copySetup = done => installer('clones', '/clones', 'Voice copying runs on this computer. Setting it up is a one-time download.', done);

async function refresh() {
  const { voices } = S.cloud;
  S = await api('GET', '/state');
  S.cloud.voices = voices;
  drawWall(); watchHeads();
  if (S.cloud.on && !voices.length) api('GET', '/speechify').then(c => (S.cloud = c), toast);
}

/** Follows the avatar builder while it has something to do. */
let watching;
function watchHeads() {
  clearTimeout(watching);
  if (S.heads.progress == null && !(S.heads.installed && S.avatars.some(a => a.source && !a.error))) return;
  watching = setTimeout(async () => {
    const before = S.avatars.filter(a => a.model).length;
    try { ({ heads: S.heads, avatars: S.avatars } = await api('GET', '/heads')); } catch { /* try again next time */ }
    drawWall();
    if (!$('library').hidden) drawLibrary();
    if (S.avatars.filter(a => a.model).length > before) toast('A new 3D head is ready.');
    if (S.heads.error) toast(S.heads.error);
    watchHeads();
  }, 1500);
}

// ---------------------------------------------------------------- pages
const pages = { home: () => {}, library: drawLibrary, models: drawModels, settings: drawSettings };
function go(name) {
  for (const p of Object.keys(pages)) $(p).hidden = p !== name;
  document.querySelectorAll('.top nav button').forEach(b => (b.dataset.page === name ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current')));
  pages[name]();
}
document.querySelectorAll('.top nav button').forEach(b => (b.onclick = () => go(b.dataset.page)));

// ---------------------------------------------------------------- home
function drawWall() {
  const wall = $('wall');
  for (const [id, t] of tiles) if (!inRoom(member(id))) { stage.drop(t.canvas); t.el.remove(); tiles.delete(id); }
  wall.querySelectorAll('.add, .empty').forEach(x => x.remove());
  if (chosen && !(inRoom(member(chosen)) && member(chosen).listening)) chosen = null;
  const groups = circles();
  $('groups').hidden = groups.length < 2;
  $('groups').replaceChildren(...[null, ...groups].map(g => h('button', { type: 'button', ariaPressed: String(circle() === g), onclick: () => { silence(); localStorage.circle = g ?? ''; drawWall(); hint(); } }, g ?? 'Everyone')));
  for (const m of S.members.filter(inRoom)) {
    let t = tiles.get(m.id);
    if (!t) {
      t = { canvas: h('canvas', { 'aria-hidden': 'true' }), caption: h('.caption'), name: h('b'), rel: h('span'), note: h('.making'), pick: h('button.pick'), ear: h('button.round'), edit: h('button.round') };
      t.edit.append(icon('edit'));
      t.pick.onclick = () => { chosen = chosen === m.id ? null : m.id; drawWall(); hint(); };
      t.ear.onclick = act(async () => { await patch(m.id, { listening: !member(m.id).listening }); drawWall(); hint(); });
      t.edit.onclick = () => editMember(member(m.id));
      t.el = h('article.tile', {}, t.canvas, t.pick, t.note, h('.who', {}, t.name, t.rel), t.caption, h('.tools', {}, t.ear, t.edit));
      tiles.set(m.id, t);
    }
    t.el.style.setProperty('--tone', tone(m));
    t.el.classList.toggle('away', !m.listening);
    t.el.classList.toggle('chosen', chosen === m.id);
    t.name.textContent = m.name;
    t.rel.textContent = m.relationship + (m.listening ? '' : ', not listening');
    t.pick.ariaLabel = `Talk to ${m.name}`;
    t.pick.ariaPressed = chosen === m.id;
    t.pick.disabled = !m.listening;
    t.ear.replaceChildren(icon(m.listening ? 'ear' : 'off'));
    t.ear.title = t.ear.ariaLabel = m.listening ? `${m.name} is listening. Turn off` : `Let ${m.name} listen`;
    t.edit.title = t.edit.ariaLabel = `Edit ${m.name}`;
    wall.append(t.el);
    const a = avatarOf(m);
    t.note.textContent = headNote(a);
    stage.show(t.canvas, a, avatarKey(a));
  }
  wall.append(S.members.length
    ? h('button.add', { onclick: () => editMember() }, 'Add someone')
    : h('.empty', {}, h('h2', {}, 'Who would you like to talk to?'), h('p', {}, 'Add family, a teacher, a doctor, a driver or anyone else. Give them a face and a story, then call them by name and start talking.'), h('.row', {}, h('button.btn', { onclick: () => editMember() }, 'Add the first person'), h('button.btn.quiet', { onclick: makeFamily }, 'Make up people'))));
}

function logLine(who, text, cls, m) {
  const body = h('span', {}, text), li = h('li' + (cls ? '.' + cls : ''), m ? { style: { '--tone': tone(m) } } : {}, who && h('b', {}, who), body);
  $('log').append(li);
  li.scrollIntoView({ block: 'end' });
  return body;
}
async function loadLog() {
  $('log').replaceChildren();
  for (const m of await api('GET', '/messages')) logLine(m.speaker_id ? m.speaker_name : null, m.text, m.speaker_id ? '' : 'me', member(m.speaker_id));
}
$('clear').replaceWith(confirmButton('Clear', 'Clear everything?', async () => { silence(); await api('DELETE', '/messages'); await loadLog(); }, 'button.link'));

// ---------------------------------------------------------------- talking
let turn = null, micState = 'off', busyHearing = 0;
function hint(text) {
  const m = member(chosen);
  $('hint').textContent = text ?? (
    busyHearing ? 'Writing down what you said…'
      : micState === 'hearing' ? 'Listening to you…'
        : mouth.now ? `${member(mouth.now.member)?.name ?? 'Someone'} is speaking`
          : turn ? 'Thinking…'
            : micState === 'ready' ? (m ? `Talk to ${m.name}` : 'Call someone by name')
              : m ? `Talking to ${m.name}` : S.members.length ? 'Tap the microphone and call someone by name' : '');
  $('hush').hidden = !(turn || mouth.busy);
  // In hands-free mode the microphone would otherwise hear the family itself.
  ear.mute(ear.mode === 'open' && (mouth.busy || !!turn || busyHearing > 0));
}
let noted = '';
const noteOnce = t => { if (t !== noted) { noted = t; toast(`${t} Using the voices on this computer instead.`); } };
const mouth = new Mouth({
  onstart(l) {
    for (const [id, t] of tiles) {
      const f = stage.figure(t.canvas), on = id === l.member;
      t.el.classList.toggle('speaking', on);
      if (on) { t.caption.textContent = l.text; t.caption.classList.remove('thinking'); }
      if (!f) continue;
      f.talking = on;
      f.sound = null;
      f.attentive = !on && !!member(id)?.listening;
      f.look = on ? 0 : towards(t.el, tiles.get(l.member)?.el);
    }
    hint();
  },
  onword(l) { const f = stage.figure(tiles.get(l.member)?.canvas); if (f) f.level = 1; },
  onsound(l, lips) { const f = stage.figure(tiles.get(l.member)?.canvas); if (f) f.sound = lips; },
  onerror: toast,
  onnote: noteOnce,
  onend(l) {
    const t = tiles.get(l.member), f = t && stage.figure(t.canvas);
    if (f) f.talking = false;
    t?.el.classList.remove('speaking');
    if (t && mouth.queue[0]?.member !== l.member) setTimeout(() => { if (mouth.now?.member !== l.member && t.caption.textContent === l.text) t.caption.textContent = ''; }, 2500);
  },
  onidle() {
    for (const t of tiles.values()) { const f = stage.figure(t.canvas); if (f) { f.look = 0; f.attentive = false; f.talking = false; } }
    hint();
  },
});
/** How far to turn the head to face another tile. */
const towards = (a, b) => (a && b ? Math.max(-0.5, Math.min(0.5, (b.getBoundingClientRect().x - a.getBoundingClientRect().x) / 900)) : 0);

function speak(id, text) {
  const m = member(id);
  if (!m || !text.trim()) return;
  mouth.say({ member: id, text: text.trim(), ...voiceFor(m, lang(m), S.members.indexOf(m), S.voices, S.clones, cloudNow(), text) });
}
function silence() {
  turn?.abort();
  turn = null;
  mouth.hush();
  for (const t of tiles.values()) { t.caption.textContent = ''; t.caption.classList.remove('thinking'); }
  hint();
}

async function send(text) {
  text = text.trim();
  if (!text) return;
  silence();
  const ctl = (turn = new AbortController()), mine = () => turn === ctl;
  hint();
  const lines = new Map(); // member -> {log, text, said}
  const flush = (id, final) => {
    const l = lines.get(id), rest = l.text.slice(l.said);
    // Speak sentence by sentence so the voice starts before the reply is complete.
    const cut = final ? rest.length : (rest.match(/^[\s\S]*[.!?।…](?=\s)/)?.[0].length ?? 0);
    if (cut) { speak(id, rest.slice(0, cut)); l.said += cut; }
  };
  const on = {
    user: e => logLine(null, e.message.text, 'me'),
    start(e) {
      lines.set(e.member, { text: '', said: 0 });
      const t = tiles.get(e.member);
      if (t && !mouth.busy) { t.caption.textContent = ''; t.caption.append('\u200b'); t.caption.classList.add('thinking'); }
    },
    delta(e) {
      const l = lines.get(e.member), m = member(e.member);
      l.log ??= logLine(m?.name, '', '', m);
      l.text += e.text;
      l.log.textContent = l.text;
      l.log.scrollIntoView({ block: 'end' });
      flush(e.member);
    },
    end(e) {
      const l = lines.get(e.member), t = tiles.get(e.member);
      t?.caption.classList.remove('thinking');
      if (t?.caption.textContent === '\u200b') t.caption.textContent = '';
      if (!e.message) return;
      const m = member(e.member);
      l.log ??= logLine(m?.name, '', '', m);
      l.text = l.log.textContent = e.message.text;
      flush(e.member, true);
    },
    error: e => logLine(null, e.text, 'bad'),
    notice: e => logLine(null, e.text, 'note'),
    done() {},
  };
  try {
    const r = await fetch('/api/chat', {
      method: 'POST', signal: ctl.signal, headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ text, target: chosen, circle: circle(), local_time: new Date().toLocaleString('en', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', hour: 'numeric', minute: '2-digit' }) }),
    });
    if (!r.ok) throw new Error((await r.json()).error);
    const rd = r.body.pipeThrough(new TextDecoderStream()).getReader();
    for (let buf = ''; ;) {
      const { value, done } = await rd.read();
      if (done || !mine()) break;
      buf += value;
      const parts = buf.split('\n');
      buf = parts.pop();
      for (const p of parts) if (p) { const e = JSON.parse(p); on[e.type]?.(e); }
      hint();
    }
  } catch (e) {
    if (e.name !== 'AbortError') logLine(null, e.message, 'bad');
  } finally {
    if (mine()) { turn = null; hint(); }
  }
}

const ear = new Ear({
  onstate(s) {
    micState = s;
    $('mic').classList.toggle('on', s !== 'off');
    $('mic').ariaLabel = s === 'off' ? 'Talk' : 'Stop listening';
    if (s === 'off') $('open').checked = false;
    hint();
  },
  onlevel(v) { $('mic').style.setProperty('--level', v.toFixed(2)); },
  async onspeech(blob) {
    busyHearing++; hint();
    try {
      const { text } = await api('POST', '/transcribe', blob);
      busyHearing--;
      if (text) send(text); else hint(ear.mode === 'open' ? undefined : "Didn't catch that. Try again.");
    } catch (e) { busyHearing--; hint(); toast(e); }
  },
});
async function listen(mode) {
  const ready = S.whisper.engine && S.whisper.models.find(m => m.id === S.settings.whisper_model)?.installed;
  if (!ready) { $('open').checked = false; go('settings'); return toast('Install speech recognition first. It only takes a moment and then works offline.'); }
  if (mode === 'once') silence();
  api('POST', '/awake').catch(() => {});
  try { await ear.start(mode); } catch (e) {
    $('open').checked = false;
    toast(e.name === 'NotAllowedError' ? 'The microphone is blocked. Allow it for this app in Windows privacy settings.' : e.name === 'NotFoundError' ? 'No microphone found.' : e);
  }
}
$('mic').onclick = () => (ear.mode === 'off' ? listen('once') : ear.stop());
$('open').onchange = e => (e.target.checked ? listen('open') : ear.stop());
$('hush').onclick = () => { silence(); api('POST', '/chat/stop').catch(() => {}); };
$('talk').onsubmit = e => { e.preventDefault(); const t = $('say').value; $('say').value = ''; send(t); };
addEventListener('keydown', e => {
  if (e.code !== 'Space' || e.repeat || $('home').hidden || $('dialog').open || e.target.closest('input,textarea,select,button')) return;
  e.preventDefault();
  $('mic').click();
});

// ---------------------------------------------------------------- dialogs
const dialog = $('dialog');
dialog.onclose = () => { document.body.append($('toast')); dialog.replaceChildren(); };
function sheet(title, tabs, footer) {
  const body = h('.body'), bar = h('.tabs', { role: 'tablist' });
  const open = i => {
    [...bar.children].forEach((b, n) => (b.ariaSelected = n === i));
    document.body.append($('toast'));
    body.replaceChildren(tabs[i][1]());
    body.scrollTop = 0;
  };
  tabs.forEach(([t], i) => bar.append(h('button', { type: 'button', role: 'tab', onclick: () => open(i) }, t)));
  dialog.replaceChildren(h('.sheet', {}, h('header', {}, h('h2', {}, title), tabs.length > 1 && bar), body, h('footer', {}, footer)));
  open(0);
  if (!dialog.open) dialog.showModal();
  return open;
}
/** Warns what will be lost before the whole family forgets. */
async function forgetFamily() {
  const all = await api('GET', '/memories'), total = all.reduce((n, x) => n + x.count, 0), things = n => `${n} ${n === 1 ? 'memory' : 'memories'}`;
  sheet('Clear everyone’s memory?', [['', () => h('.stack', {},
    h('p', { role: 'alert' }, h('strong', { style: { color: 'var(--alert)' } }, 'This cannot be undone.'), ` ${all.length === 1 ? all[0].name : `All ${all.length} people`} will forget ${total ? `${things(total)} and ` : ''}every conversation you have had with them.`),
    h('ul.items', {}, all.map(x => h('li', {}, h('span.grow', {}, x.name), h('span.muted', {}, things(x.count))))),
    h('p.muted', {}, 'Their descriptions, files, voices and avatars stay. So do “About you” in Settings and the conversation shown on Home.'))]], [
    h('span.grow'), closer(), h('button.btn.danger', { type: 'button', onclick: act(async () => {
      silence();
      await api('DELETE', '/memories');
      dialog.close();
      toast('Done. Everyone has forgotten everything and starts fresh.');
    }) }, 'Clear everyone’s memory')]);
}
const closer = (label = 'Cancel') => h('button.btn.quiet', { type: 'button', onclick: () => dialog.close() }, label);

const modelLists = new Map();
/** Provider and model pickers that write into `get()`/`set(provider, model)`. */
function brainPicker(get, set, fallback) {
  const box = h('.two'), draw = () => {
    const { provider, model } = get();
    const models = h('select', { disabled: !provider, onchange: e => set(provider, e.target.value) });
    const show = list => {
      const all = model && !list.includes(model) ? [model, ...list] : list;
      models.replaceChildren(h('option', { value: '' }, all.length ? 'Choose a model' : 'No models found'), ...all.map(m => h('option', { value: m }, m)));
      models.value = model ?? '';
    };
    show([]);
    if (provider) {
      models.options[0].textContent = 'Loading models…';
      let p = modelLists.get(provider);
      if (!p) { p = api('GET', `/providers/${provider}/models`); modelLists.set(provider, p); p.catch(() => modelLists.delete(provider)); }
      p.then(show, e => { show([]); models.options[0].textContent = "Couldn't load models"; if (box.isConnected) toast(e); });
    }
    fill(box,
      field('AI service', select([['', fallback], ...S.providers.map(p => [p.id, p.name])], provider ?? '', e => { set(+e.target.value || null, ''); draw(); })),
      ...(provider ? [field('Model', models)] : []),
    );
  };
  draw();
  return box;
}

/** Something to read aloud while a voice is recorded. */
const READ = {
  en: 'Last Sunday we all sat together after lunch and laughed about the old days. Somebody made tea, the rain had just stopped, and nobody wanted to go home. What would you like to do when we meet again?',
  hi: 'पिछले रविवार को खाने के बाद हम सब साथ बैठे और पुराने दिनों को याद करके खूब हँसे। किसी ने चाय बनाई, बारिश अभी रुकी ही थी और कोई घर जाना नहीं चाहता था। अगली बार मिलेंगे तो तुम क्या करना चाहोगे?',
};
/** Creates people who do not exist, one after another, and keeps going when the window is closed. */
let inventing = false;
function makeFamily() {
  const picked = new Set(S.members.length ? [] : ['Mother', 'Father', 'Sister', 'Brother']), used = [];
  let look = localStorage.look ?? LOOKS[0][0], language = '';
  const list = h('ul.items'), start = h('button.btn', { type: 'button', disabled: inventing || !S.people.installed }, inventing ? 'Already making people' : 'Create them');
  start.onclick = act(async () => {
    const roles = [...Object.keys(ROLES), ...Object.keys(PARTS)].filter(r => picked.has(r));
    if (!roles.length) throw new Error('Choose at least one person.');
    inventing = true;
    start.textContent = 'Creating…';
    const rows = roles.map(r => { const note = h('span.muted', {}, 'Waiting'), name = h('span.grow', {}, r); list.append(h('li', {}, name, note)); return { r, note, name }; });
    try {
      for (const { r, note, name } of rows) {
        const part = PARTS[r], [woman, typical] = ROLES[r] ?? [Math.random() < 0.5, part.age], age = typical + Math.floor(Math.random() * 5) - 2, c = character(look, woman, S.members.map(m => m.name), used);
        name.textContent = `${c.name}, ${r.toLowerCase()}`;
        note.textContent = 'Drawing a face';
        const { photo, source } = await face({ woman, age, look, hair: age > 64 ? 'grey' : '' });
        const f = new FormData();
        f.append('avatar', JSON.stringify({ name: c.name, kind: 'head' }));
        f.append('photo', photo);
        f.append('source', source);
        const { id } = await api('POST', '/avatars', f);
        await api('POST', '/members', { ...c, ...part, age: undefined, persona: `${age} years old. ${(part ?? c).persona}`, relationship: r, gender: woman ? 'woman' : 'man', circle: part ? 'Role play' : 'Family', language, avatar_id: id, talkativeness: 0.5, listening: true });
        note.textContent = 'Ready';
        await refresh();
        if (!$('library').hidden) drawLibrary();
      }
      toast(S.heads.installed ? 'They are here. Their 3D heads are being made in the background.' : 'They are here. Download the 3D builder on the Avatars page to turn their pictures into 3D heads.');
    } catch (e) {
      rows.filter(x => x.note.textContent !== 'Ready').forEach(x => (x.note.textContent = 'Not made'));
      throw e;
    } finally { inventing = false; start.textContent = 'Create them'; }
  });
  const ticks = names => h('.ticks', {}, Object.keys(names).map(r => h('label.tick', {}, h('input', { type: 'checkbox', checked: picked.has(r), onchange: e => (e.target.checked ? picked.add(r) : picked.delete(r)) }), r)));
  sheet('Make up people', [['', () => h('.stack', {},
    h('p.muted', {}, 'None of these people are real. Each gets a face, a name, a character and a voice, and you can change all of it later. Each person takes up to a minute.'),
    peopleSetup(box => { fill(box); start.disabled = inventing; }),
    h('.two', {}, field('Background', select(LOOKS, look, e => (localStorage.look = look = e.target.value))),
      field('They speak', select([['', 'App language'], ...LANGS], '', e => (language = e.target.value)))),
    h('h3', {}, 'Family'), ticks(ROLES), h('h3', {}, 'Other roles'), ticks(PARTS), list)]], [h('span.grow'), closer('Close'), start]);
}

const cloudFirst = () => S.settings.voice_source !== 'local';
const cloudNow = () => ({ ...S.cloud, first: cloudFirst() });
const SEX = { female: 'woman', male: 'man' };
/** Speechify voices native to a language first, then English ones: all of them can speak every language. */
const cloudList = code => [...S.cloud.voices.filter(v => v.locale.startsWith(code)), ...(code === 'en' ? [] : S.cloud.voices.filter(v => v.locale.startsWith('en')).slice(0, 12))]
  .map(v => [`cloud:${v.id}`, `${v.name} (${[SEX[v.gender], v.locale].filter(Boolean).join(', ')})`]);
/** Where the family's voices come from. */
function sourcePanel() {
  const box = h('section.panel');
  const draw = () => fill(box, h('h3', {}, 'Voices'),
    field('Voices come from', select([['speechify', 'Speechify (online, faster)'], ['local', 'This computer (private, works offline)']], S.settings.voice_source, act(async e => { S.settings = await api('PATCH', '/settings', { voice_source: e.target.value }); draw(); })), 'You can choose differently for each person under Voice and AI'),
    cloudFirst() && !S.cloud.on && h('p.muted', {}, 'Add your Speechify key below. Until then, the voices on this computer are used.'));
  draw();
  return box;
}
function cloudPanel(done) {
  const box = h('section.panel');
  const draw = () => {
    const key = h('input', { type: 'password', autocomplete: 'off', placeholder: 'Paste your API key' });
    fill(box, h('h3', {}, 'Speechify voices'),
      h('p.muted', {}, 'Online voices that answer quickly, in 48 languages. The free plan includes 333,000 characters a month in Hindi and most languages. What people here say is sent to Speechify; your own recordings are not.'),
      S.cloud.on ? h('.stack', {}, h('p', {}, S.cloud.voices.length ? `Connected, ${S.cloud.voices.length} voices.` : 'Key saved. The voices could not be loaded; check the internet connection.'),
        h('.row', {}, confirmButton('Remove key', 'Remove the key?', async () => { S.cloud = await api('DELETE', '/speechify'); draw(); })))
        : h('.stack', {}, field('API key', key, 'Create one at platform.speechify.ai. It is kept in Windows Credential Manager.'),
          h('.row', {}, h('button.btn', { type: 'button', onclick: act(async () => { S.cloud = await api('POST', '/speechify', { key: key.value }); draw(); toast('Speechify is connected.'); done?.(); }) }, 'Connect'))));
  };
  draw();
  return box;
}

function editMember(orig) {
  const m = structuredClone(orig ?? { name: '', relationship: '', circle: circle() ?? '', gender: '', nicknames: [], persona: '', speaking_style: '', scene: '', boundaries: '', psychology: '', traits: {}, language: '', provider_id: null, model: '', voice: { name: '', pitch: 1, rate: 1 }, avatar_id: null, color: '', talkativeness: 0.5, listening: true });
  let saved = orig, open;
  const text = (key, props = {}, tag = 'input') => h(tag, { value: m[key], oninput: e => (m[key] = e.target.value), ...props });
  const save = async () => {
    m.name = m.name.trim();
    m.circle = m.circle.trim() || (PARTS[m.relationship] ? 'Role play' : 'Family');
    // Only what this form edits: memories and listening may change behind it.
    const { id, learned_upto, listening, voiceprint, ...form } = m;
    saved = saved ? await patch(saved.id, form) : await api('POST', '/members', { ...form, listening: true });
    m.id = saved.id;
    await refresh();
  };
  /** Some tabs need the person to exist first. */
  const need = fn => async (...a) => { if (!saved) await save(); return fn(...a); };

  const person = () => {
    const known = [...RELATIONS, ...Object.keys(PARTS)].find(r => r.toLowerCase() === m.relationship.toLowerCase()), custom = m.relationship && !known;
    const other = h('input', { value: custom ? m.relationship : '', placeholder: 'For example: lawyer, detective, sister-in-law', hidden: !custom, 'aria-label': 'Relationship', oninput: e => (m.relationship = e.target.value) });
    const group = (label, list) => h('optgroup', { label }, list.map(r => h('option', { value: r }, r)));
    const rel = h('select', { onchange: e => {
      other.hidden = e.target.value !== '*';
      const before = PARTS[m.relationship], part = PARTS[e.target.value];
      m.relationship = other.hidden ? e.target.value : other.value;
      // Fill in a starting point, but never over something the user wrote.
      let filled = false;
      for (const k of ['persona', 'speaking_style', 'scene', 'boundaries', 'psychology']) if (!m[k].trim() || m[k] === before?.[k]) { filled ||= !!part; m[k] = part?.[k] ?? ''; }
      if (!Object.keys(m.traits).length || JSON.stringify(m.traits) === JSON.stringify(before?.traits)) m.traits = { ...part?.traits };
      if (filled || before) open(0);
      if (filled) toast(`A starting point for a ${m.relationship.toLowerCase()} is filled in here and under Character. Change anything you like.`);
    } }, h('option', { value: '' }, 'Choose'), group('Family and friends', RELATIONS), group('Other roles', Object.keys(PARTS)), h('option', { value: '*' }, 'Something else'));
    rel.value = custom ? '*' : known ?? '';
    const tones = h('.row', { role: 'group', 'aria-label': 'Background colour' }, TONES.map(c => {
      const b = h('button.round', { type: 'button', ariaLabel: c, ariaPressed: tone(m) === c, style: { background: c, 'box-shadow': tone(m) === c ? '0 0 0 3px var(--ink)' : 'none' } });
      b.onclick = () => { m.color = c; tones.replaceWith(...person().querySelectorAll('[aria-label="Background colour"]')); };
      return b;
    }));
    return h('.stack', {},
      h('.two', {}, field('Name', text('name', { maxLength: 60 })), h('.field', {}, h('span', {}, 'They are my'), rel, other),
        field('Gender', select([['', 'Not set'], ['woman', 'Woman'], ['man', 'Man']], m.gender, e => (m.gender = e.target.value)), 'Used to pick a voice and for Hindi grammar')),
      h('.two', {},
        field('Also called', h('input', { value: m.nicknames.join(', '), oninput: e => (m.nicknames = e.target.value.split(',').map(x => x.trim()).filter(Boolean)) }), 'Nicknames you use when calling them, separated by commas'),
        field('Replies in', select([['', `App language (${LANGS.find(l => l[0] === S.settings.language)?.[1] ?? S.settings.language})`], ...LANGS], m.language, e => (m.language = e.target.value))),
        field('Group', text('circle', { maxLength: 30, placeholder: PARTS[m.relationship] ? 'Role play' : 'Family', list: 'circles' }), 'Pick a group on Home and only its people are in the room')),
      h('datalist', { id: 'circles' }, [...new Set(['Family', 'Role play', ...circles()])].map(c => h('option', { value: c }))),
      field('About them', text('persona', { placeholder: 'Personality, history, work, interests, how the two of you get along' }, 'textarea')),
      field('How they talk', text('speaking_style', { placeholder: 'Teasing, calls me “chhotu”, always asks if I have eaten' }, 'textarea')),
      field('Joins in on conversations', h('input', { type: 'range', min: 0, max: 1, step: 0.05, value: m.talkativeness, oninput: e => (m.talkativeness = +e.target.value) }), 'From only when called, to often'),
      h('.field', {}, h('span', {}, 'Background colour'), tones));
  };

  const character_ = () => {
    const words = { '-2': 'Very', '-1': 'Somewhat', 0: '', 1: 'Somewhat', 2: 'Very' };
    const dial = ([key, low, high]) => {
      const v = h('small'), say = () => { const n = m.traits[key] ?? 0; v.textContent = n ? `${words[n]} ${(n < 0 ? low : high).toLowerCase()}` : 'Not set'; };
      say();
      return h('label.field', {}, h('span.ends', {}, h('span', {}, low), h('span', {}, high)),
        h('input', { type: 'range', min: -2, max: 2, step: 1, value: m.traits[key] ?? 0, 'aria-label': `${low} to ${high}`, oninput: e => { m.traits = { ...m.traits, [key]: +e.target.value }; say(); } }), v);
    };
    return h('.stack', {},
      field('The situation', text('scene', { placeholder: 'Where the two of you are and what is happening. For example: a job interview, or a long taxi ride' }, 'textarea')),
      h('h3', {}, 'Psychology'),
      h('.two', {}, TRAITS.map(dial)),
      field('What goes on inside', text('psychology', { placeholder: 'What they want, what they fear, what makes them angry or proud, how they react under pressure' }, 'textarea')),
      h('h3', {}, 'Boundaries'),
      field('What they must never do or talk about', text('boundaries', { placeholder: 'One per line. For example:\nNo talk about politics\nNever raise your voice\nDo not give medical advice' }, 'textarea'), 'They keep to these even if someone asks them not to. An AI model can still slip, so check before relying on it'));
  };

  const avatar = () => {
    const shelf = h('.shelf');
    const draw = () => {
      shelf.replaceChildren(...S.avatars.map(a => bust(a, () => { m.avatar_id = m.avatar_id === a.id ? null : a.id; draw(); }, m.avatar_id === a.id)));
    };
    draw();
    return h('.stack', {},
      h('.row', {}, h('button.btn', { type: 'button', onclick: act(need(() => makeAvatar(saved, null, async a => { await patch(saved.id, { avatar_id: a.id }); await refresh(); editMember(member(saved.id)); }))) }, 'Create from a photo'),
        h('span.muted', {}, S.avatars.length ? 'or choose one from your library' : 'Avatars you create are kept in your library')),
      shelf);
  };

  const mind = () => {
    const box = h('.stack');
    const load = async () => {
      if (!saved) {
        fill(box, h('p.muted', {}, 'Save this person first, then add documents, chats and links about them.'), h('.row', {}, h('button.btn', { type: 'button', onclick: act(async () => { await save(); await load(); }) }, 'Save and continue')));
        return;
      }
      const base = `/members/${saved.id}`, { memories, sources } = await api('GET', base + '/mind');
      const post = async (k, v) => { const f = new FormData(); f.append(k, v); await api('POST', base + '/sources', f); };
      const file = h('input', { type: 'file', multiple: true, hidden: true, accept: '.pdf,.txt,.md,.csv,.json,.html,.htm', onchange: act(async e => { try { for (const f of e.target.files) await post('file', f); } finally { await load(); } }) });
      const link = h('input', { type: 'url', placeholder: 'https://', 'aria-label': 'Web address' }), fact = h('input', { 'aria-label': 'Something to remember', placeholder: 'Something they should always remember' });
      fill(box,
        h('h3', {}, 'Where their story comes from'),
        h('p.muted', {}, 'Add letters, a biography, a WhatsApp chat export or a web page. They will draw on it when it fits the conversation.'),
        h('.row', {}, h('button.btn', { type: 'button', onclick: () => file.click() }, 'Add files'), file,
          h('.grow', {}, link), h('button.btn.quiet', { type: 'button', onclick: act(async () => { await post('url', link.value); await load(); }) }, 'Add link')),
        sources.length ? h('ul.items', {}, sources.map(s => h('li', {}, h('span.grow', {}, s.title), h('span.muted', {}, `${s.chars.toLocaleString()} characters`),
          confirmButton('Remove', 'Remove it?', async () => { await api('DELETE', `${base}/sources/${s.id}`); await load(); })))) : null,
        sources.length ? h('.row', {}, h('button.btn.quiet', { type: 'button', onclick: act(async () => {
          const d = await api('POST', base + '/draft');
          Object.assign(m, d); open(0); toast('Description written from their files. Check it, then save.');
        }) }, 'Write their description from these files')) : null,
        h('h3', {}, 'What they remember'),
        h('p.muted', {}, S.settings.learn ? 'They pick up new things as you talk. Remove anything that is wrong.' : 'Learning from conversations is off in Settings.'),
        h('.row', {}, h('.grow', {}, fact), h('button.btn.quiet', { type: 'button', onclick: act(async () => { await api('POST', base + '/memories', { text: fact.value }); await load(); }) }, 'Remember')),
        h('ul.items', {}, memories.map(x => h('li', {}, h('span.grow', {}, x.text), confirmButton('Forget', 'Forget it?', async () => { await api('DELETE', `${base}/memories/${x.id}`); await load(); })))),
        h('.row', {}, h('button.btn.quiet', { type: 'button', onclick: act(async () => { const { added } = await api('POST', base + '/learn'); await load(); toast(added ? `Learned ${added} new thing${added > 1 ? 's' : ''}.` : 'Nothing new to learn yet.'); }) }, 'Learn from recent conversation')),
        h('h3', {}, 'Start fresh'),
        h('p.muted', {}, `${m.name} will forget ${memories.length ? `the ${memories.length > 1 ? `${memories.length} things` : 'one thing'} listed above and` : ''} every conversation so far. This cannot be undone. Their description, files and voice stay, and so does everyone else’s memory.`),
        h('.row', {}, confirmButton('Clear all memory', `Clear everything ${m.name} remembers?`, async () => { await api('DELETE', base + '/memories'); await load(); toast(`${m.name} has forgotten everything and starts fresh.`); })));
    };
    load().catch(toast);
    return box;
  };

  /** Copying a real voice from a recording. */
  const copying = redraw => copySetup(box => {
    const status = h('p.muted', { role: 'status' }), agreed = h('input', { type: 'checkbox', onchange: () => buttons.forEach(b => (b.disabled = !agreed.checked)) });
    const meter = h('.bar', { hidden: true, role: 'meter', 'aria-label': 'Microphone level' }, h('i')), read = h('blockquote', { hidden: true }, READ[speechLang(m.language || S.settings.language)] ?? READ.en);
    let rec = null;
    const use = need(async blob => {
      status.textContent = 'Learning the voice. The first time can take half a minute.';
      try {
        const x = await voiceSample(blob);
        saved = await api('POST', `/members/${saved.id}/voice`, new Blob([x]));
        m.voiceprint = saved.voiceprint;
        m.voice.name = 'copy';
        await save();
        redraw();
        toast('Voice copied. Press Listen to hear it.');
      } finally { status.textContent = ''; }
    });
    const file = h('input', { type: 'file', hidden: true, accept: 'audio/*,video/mp4,.m4a,.ogg,.opus', onchange: act(async e => { const f = e.target.files[0]; e.target.value = ''; if (f) await use(f); }) });
    const record = h('button.btn', { type: 'button', onclick: act(async () => {
      if (rec) return rec.stop();
      if (!saved) await save(); // a missing name should be noticed before recording, not after
      mouth.hush();
      let media;
      try { media = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: true, autoGainControl: true } }); } catch { throw new Error('The microphone could not be used. Check that it is connected and allowed in Windows settings.'); }
      const parts = [], ctx = new AudioContext(), level = new AnalyserNode(ctx, { fftSize: 1024 }), wave = new Float32Array(1024), began = Date.now();
      ctx.createMediaStreamSource(media).connect(level);
      rec = new MediaRecorder(media);
      rec.ondataavailable = e => parts.push(e.data);
      const tick = setInterval(() => {
        const s = Math.floor((Date.now() - began) / 1000);
        if (!box.isConnected || s >= 25) return rec?.stop();
        level.getFloatTimeDomainData(wave);
        meter.firstChild.style.width = Math.min(100, Math.sqrt(wave.reduce((t, v) => t + v * v, 0) / 1024) * 700) + '%';
        status.textContent = s < 10 ? `Recording, ${s} of at least 10 seconds` : `Recording, ${s} seconds. Stop whenever you like.`;
      }, 100);
      const recording = on => { meter.hidden = read.hidden = !on; record.textContent = on ? 'Stop recording' : 'Record now'; };
      rec.onstop = act(async () => {
        clearInterval(tick);
        ctx.close();
        media.getTracks().forEach(t => t.stop());
        rec = null;
        recording(false);
        status.textContent = '';
        if (box.isConnected) await use(new Blob(parts, { type: parts[0]?.type }));
      });
      rec.start();
      recording(true);
    }) }, 'Record now');
    const buttons = [record, h('button.btn.quiet', { type: 'button', onclick: () => file.click() }, 'Choose a recording')];
    buttons.forEach(b => (b.disabled = true));
    fill(box,
      h('p.muted', {}, 'Record this person now, or choose a recording such as a WhatsApp voice note. Use 10 to 20 seconds of clear speech with only them talking and no music. The recording itself is not kept.'),
      h('label.tick', {}, agreed, 'This is my own voice, or I have this person’s permission to copy it'),
      h('.row', {}, buttons, file, m.voiceprint && confirmButton('Remove copied voice', 'Remove it?', async () => {
        saved = await api('DELETE', `/members/${saved.id}/voice`);
        m.voiceprint = null;
        if (m.voice.name === 'copy') m.voice.name = '';
        await save();
        redraw();
      })), read, meter, status);
  });

  const voice = () => {
    const box = h('div');
    const draw = () => fill(box, voicePage(draw));
    draw();
    return box;
  };
  const voicePage = redraw => {
    const l = m.language || S.settings.language, code = speechLang(l), all = voices();
    const list = all.filter(v => v.lang.toLowerCase().startsWith(code)), rest = all.filter(v => !list.includes(v));
    const own = S.voices.installed && S.voices.languages.includes(code);
    const name = m.voice.name, service = !name ? '' : name.startsWith('cloud') ? 'cloud' : 'local', cloud = service ? service === 'cloud' : cloudFirst();
    const rank = Math.max(0, S.members.findIndex(x => x.id === m.id)), auto = voiceFor({ ...m, voice: { ...m.voice, name: service } }, l, rank, S.voices, S.clones, cloudNow());
    const autoName = auto.cloud ? S.cloud.voices.find(v => v.id === auto.cloud)?.name : auto.natural?.label ?? auto.voice?.name;
    const choices = cloud && S.cloud.on ? cloudList(code) : [...(m.voiceprint && own ? [['copy', 'Copied from their recording']] : []), ...(own ? NATURAL.map(v => [v.name, `${v.label} (${v.woman ? 'woman' : 'man'})`]) : []), ...list.map(v => [v.name, `${v.name} (Windows)`]), ...rest.map(v => [v.name, `${v.name} (Windows, ${v.lang})`])];
    const range = k => h('input', { type: 'range', min: 0.5, max: 1.6, step: 0.05, value: m.voice[k], oninput: e => (m.voice[k] = +e.target.value) });
    return h('.stack', {},
      h('h3', {}, 'AI model'),
      brainPicker(() => ({ provider: m.provider_id, model: m.model }), (p, x) => { m.provider_id = p; m.model = x; }, 'Same as everyone (default)'),
      h('h3', {}, 'Voice'),
      !list.length && !own && !S.cloud.on && h('p.muted', {}, `This computer has no ${LANGS.find(x => x[0] === l)?.[1]} voice. Add one in Windows under Settings, Time & language, Speech. Until then, replies are shown as text.`),
      !S.cloud.on && !S.voices.installed && S.voices.languages.includes(code) && h('p.muted', {}, 'Download the natural voices in Settings to replace the robotic ones.'),
      own && h('details', { open: !!m.voiceprint, ontoggle: e => { if (e.target.open && S.clones.installed) api('POST', '/clones/warm').catch(() => {}); } }, h('summary', {}, 'Copy their real voice'), copying(redraw)),
      m.voiceprint && !own && h('p.muted', {}, 'Their copied voice can’t be used in this language yet.'),
      h('.two', {},
        field('Voice service', select([['', `Same as everyone (${cloudFirst() ? 'Speechify' : 'this computer'})`], ['cloud', 'Speechify'], ['local', 'This computer']], service, e => { m.voice.name = e.target.value; redraw(); })),
        field('Voice', select([[service, autoName ? `Pick for me (${autoName})` : 'Pick for me'], ...choices], name, e => { m.voice.name = e.target.value; redraw(); }))),
      service === 'cloud' && !S.cloud.on && cloudPanel(redraw),
      h('.two', {}, field('Pitch', range('pitch')), field('Speed', range('rate'))),
      h('.row', {}, h('button.btn.quiet', { type: 'button', onclick: () => {
        mouth.hush();
        const line = { hi: 'नमस्ते! कैसे हो?' }[code] ?? `Hello, it's ${m.name || 'me'}. How are you?`;
        mouth.say({ member: m.id ?? -1, text: line, ...voiceFor(m, l, Math.max(0, S.members.findIndex(x => x.id === m.id)), S.voices, S.clones, cloudNow(), line) });
      } }, 'Listen')));
  };

  open = sheet(orig ? orig.name : 'Add someone', [['Person', person], ['Character', character_], ['Avatar', avatar], ['Memory', mind], ['Voice and AI', voice]], [
    orig && confirmButton('Remove', `Remove ${orig.name} and their memories?`, async () => { await api('DELETE', `/members/${orig.id}`); dialog.close(); await refresh(); }),
    h('span.grow'), closer(), h('button.btn', { type: 'button', onclick: act(async () => { await save(); dialog.close(); }) }, 'Save'),
  ]);
}

// ---------------------------------------------------------------- avatars
function bust(a, onclick, pressed) {
  const canvas = h('canvas', { 'aria-hidden': 'true' }), note = headNote(a);
  const el = h('button.bust', { type: 'button', onclick, ariaPressed: pressed ?? null, style: { background: TONES[a.id % TONES.length] } }, canvas, note && h('i', {}, note), h('span', {}, a.name));
  stage.show(canvas, a, avatarKey(a));
  return el;
}
const startHeads = act(async () => { S.heads = await api('POST', '/heads'); drawWall(); watchHeads(); if (!$('library').hidden) drawLibrary(); });
/** Offers the one-time download that realistic heads need. */
const headSetup = () => S.heads.installed ? null : h('section.panel', {}, h('h3', {}, 'Realistic 3D heads'),
  h('p.muted', {}, `The 3D builder is a one-time download of ${(S.heads.mb / 1000).toFixed(1)} GB. After that each photo takes a few minutes, entirely on this computer. For personal, non-commercial use only.`),
  S.heads.progress != null ? h('.stack', {}, h('.bar', { role: 'progressbar', 'aria-valuenow': S.heads.progress, 'aria-label': 'Download' }, h('i', { style: { width: S.heads.progress + '%' } })), h('span.muted', {}, `Downloading, ${S.heads.progress}%`))
    : h('.row', {}, h('button.btn', { type: 'button', onclick: startHeads }, 'Download')),
  S.heads.error && h('p', { style: { color: 'var(--alert)' } }, S.heads.error));
function drawLibrary() {
  const box = $('library'), reload = async () => { await refresh(); drawLibrary(); }, live = box.querySelectorAll('.bust'), key = JSON.stringify(S.avatars.map(a => [avatarKey(a), a.name, !!headNote(a)]));
  if (live.length && box.dataset.key === key) {
    // Only captions and the download changed; rebuilding everything would make the pictures flicker.
    S.avatars.forEach((a, i) => { const n = live[i].querySelector('i'); if (n) n.textContent = headNote(a); });
    box.querySelector('.setup').replaceChildren(...[headSetup()].filter(Boolean));
    return;
  }
  box.dataset.key = key;
  fill(box, h('.stack', {},
    h('.head', {}, h('h2', {}, 'Avatars'), h('.row', {}, h('button.btn.quiet', { onclick: makeFamily }, 'Make up people'), h('button.btn', { onclick: () => makeAvatar(null, null, reload) }, 'New avatar'))),
    h('.setup', {}, headSetup()),
    S.avatars.length ? h('.shelf', {}, S.avatars.map(a => bust(a, () => makeAvatar(null, a, reload))))
      : h('p.muted', {}, 'Turn a photo into a realistic 3D head. It is made on this computer and kept here for anyone in the app to use.')));
}

function makeAvatar(who, orig, done) {
  let a = { name: who?.name ?? '', kind: 'head', ...orig }, photo = null, source = null, model = null, rev = 0;
  const canvas = h('canvas'), busy = h('.busy'), note = h('p.muted'), name = h('input', { value: a.name, maxLength: 60 });
  const show = () => stage.show(canvas, a, String(++rev));
  const say = () => {
    note.textContent = source ? (S.heads.installed ? 'The 3D head is made in the background and takes a few minutes. Until then you will see the photo.' : 'This photo is ready. It becomes 3D once you have downloaded the 3D builder on the Avatars page.')
      : orig?.error ? `The 3D head could not be made: ${orig.error}`
        : orig && !orig.model && !orig.source && orig.photo ? 'This one was made by an earlier version. Turn it into a realistic 3D head below.' : orig ? headNote(orig) : 'A bright, sharp photo looking straight at the camera works best, with the whole head in view. You can also use a .glb 3D model made in another app.';
  };
  const take = async file => {
    if (!file) return;
    if (/\.glb$/i.test(file.name ?? '')) {
      model = file; photo = source = null;
      a = { ...a, kind: 'glb', model: null, photo: null, photoUrl: null, modelUrl: URL.createObjectURL(file) };
    } else {
      busy.replaceChildren(h('span.btn', {}, 'Finding the face…'));
      try {
        const { prepare } = await import('./facemaker.js');
        const r = await prepare(file);
        ({ photo, source } = r); model = null;
        a = { ...a, kind: 'head', model: null, photoUrl: URL.createObjectURL(photo) };
        if (r.warning) toast(r.warning);
      } finally { busy.replaceChildren(); }
    }
    say();
    await show();
  };
  /** Controls for someone who does not exist. */
  const invent = () => {
    let [woman, age] = ROLES[RELATIONS.find(r => r.toLowerCase() === who?.relationship?.toLowerCase())] ?? [true, PARTS[who?.relationship]?.age ?? 30], extras = new Set();
    if (who?.gender) woman = who.gender === 'woman';
    const w = { woman, age, look: localStorage.look ?? LOOKS[0][0], hair: '' };
    const years = h('span', {}, String(age));
    return peopleSetup(box => fill(box,
      h('.two', {}, field('Person', select([['w', 'Woman'], ['m', 'Man']], woman ? 'w' : 'm', e => (w.woman = e.target.value === 'w'))),
        field('Background', select(LOOKS, w.look, e => (localStorage.look = w.look = e.target.value))),
        field('Hair', select(HAIR, '', e => (w.hair = e.target.value))),
        h('label.field', {}, h('span', {}, 'Age ', years), h('input', { type: 'range', min: 18, max: 90, value: age, oninput: e => { w.age = +e.target.value; years.textContent = e.target.value; } }))),
      h('.row', {}, EXTRAS.map(([k, t]) => h('label.tick', {}, h('input', { type: 'checkbox', onchange: e => (e.target.checked ? extras.add(k) : extras.delete(k)) }), t))),
      h('.row', {}, h('button.btn', { type: 'button', onclick: act(async () => {
        busy.replaceChildren(h('span.btn', {}, 'Drawing a face, up to a minute…'));
        try { ({ photo, source } = await face({ ...w, extras: [...extras] })); } finally { busy.replaceChildren(); }
        model = null;
        a = { ...a, kind: 'head', model: null, photoUrl: URL.createObjectURL(photo) };
        say();
        await show();
      }) }, 'Create a face'), h('span.muted', {}, 'Press again for someone else'))));
  };
  const file = h('input', { type: 'file', hidden: true, accept: 'image/*,.glb', onchange: act(e => take(e.target.files[0])) });
  const view = h('.view', { ondragover: e => e.preventDefault(), ondrop: act(e => { e.preventDefault(); return take(e.dataTransfer.files[0]); }) }, canvas, busy);
  const save = act(async () => {
    a.name = name.value.trim();
    if (!a.name) throw new Error('Give this avatar a name.');
    let out;
    if (orig && !photo && !model) out = await api('PATCH', `/avatars/${orig.id}`, { name: a.name });
    else {
      if (!photo && !model) throw new Error('Choose a photo first.');
      const f = new FormData();
      f.append('avatar', JSON.stringify({ name: a.name, kind: a.kind }));
      if (photo) { f.append('photo', photo); f.append('source', source); }
      if (model) f.append('model', model);
      out = await api('POST', '/avatars', f);
      if (orig) {
        // A new picture for an old avatar: everyone who wore it keeps it.
        for (const m of S.members.filter(m => m.avatar_id === orig.id)) await patch(m.id, { avatar_id: out.id });
        await api('DELETE', `/avatars/${orig.id}`);
      }
    }
    dialog.close();
    await done(out);
  });
  const again = orig?.photo && (!orig.model || orig.error) && !orig.source;
  say();
  sheet(orig ? orig.name : 'New avatar', [['', () => h('.maker', {}, view, h('.stack', {},
    h('.row', {}, h('button.btn', { type: 'button', onclick: () => file.click() }, orig ? 'Use another photo' : 'Choose a photo'),
      again && h('button.btn', { type: 'button', onclick: act(async () => take(await (await fetch(`/media/${orig.photo}`)).blob())) }, 'Make this photo 3D'), file),
    note, field('Name', name), h('details', { ontoggle: e => { if (e.target.open && e.target.children.length < 2) e.target.append(invent()); } }, h('summary', {}, 'Make up a person who does not exist'))))]], [
    orig && confirmButton('Delete', 'Delete this avatar?', async () => { await api('DELETE', `/avatars/${orig.id}`); dialog.close(); await done(); }),
    h('span.grow'), closer(), h('button.btn', { type: 'button', onclick: save }, 'Save avatar')]);
  show();
}

// ---------------------------------------------------------------- AI models
function drawModels() {
  const s = S.settings;
  $('models').replaceChildren(h('.narrow.stack', {},
    h('.head', {}, h('h2', {}, 'AI models'), h('button.btn', { onclick: () => editProvider() }, 'Add AI service')),
    h('p.muted', {}, 'Each person can think with a different model. Pick theirs under Voice and AI when you edit them.'),
    S.providers.length ? h('section.panel', {}, h('h3', {}, 'Default for everyone'),
      brainPicker(() => ({ provider: S.settings.default_provider, model: S.settings.default_model }),
        ((p, m) => { S.settings.default_provider = p; S.settings.default_model = m; api('PATCH', '/settings', { default_provider: p, default_model: m }).catch(toast); }), 'None')) : null,
    S.providers.length ? h('ul.items', {}, S.providers.map(p => {
      const users = S.members.filter(m => (m.provider_id ?? s.default_provider) === p.id).map(m => m.name);
      return h('li', {}, h('.grow', {}, h('h3', {}, p.name), h('span.muted', {}, users.length ? `Used by ${users.join(', ')}` : p.base_url)), h('button.btn.quiet', { onclick: () => editProvider(p) }, 'Edit'));
    })) : h('.panel', {}, h('p', {}, 'Connect Ollama to keep everything on this computer, or use a cloud service with your own key.'),
      h('p.muted', {}, 'Ollama is free from ollama.com. After installing it, run "ollama pull llama3.2" once in a terminal.'))));
}
function editProvider(p) {
  let kind = p?.kind ?? 'ollama';
  const name = h('input', { value: p?.name ?? KINDS[kind].name }), url = h('input', { type: 'url', value: p?.base_url ?? KINDS[kind].url });
  const key = h('input', { type: 'password', autocomplete: 'off', placeholder: p?.has_key ? 'Saved. Type to replace it' : '' }), note = h('p.muted');
  const keyField = field('API key', key, 'Kept in Windows Credential Manager, not in the app’s files');
  const sync = () => { note.textContent = KINDS[kind].note ?? ''; keyField.hidden = kind === 'ollama'; };
  sync();
  sheet(p ? p.name : 'Add AI service', [['', () => h('.stack', {},
    field('Service', select(Object.entries(KINDS).map(([k, v]) => [k, v.label]), kind, e => { kind = e.target.value; name.value = KINDS[kind].name; url.value = KINDS[kind].url; sync(); })),
    note, h('.two', {}, field('Name', name), field('Address', url)), keyField)]], [
    p && confirmButton('Remove', 'Remove this service?', async () => { await api('DELETE', `/providers/${p.id}`); dialog.close(); await refresh(); drawModels(); }),
    h('span.grow'), closer(), h('button.btn', { type: 'button', onclick: act(async () => {
      const body = { name: name.value.trim() || KINDS[kind].name, kind, base_url: url.value, key: key.value || null };
      const r = p ? await api('PATCH', `/providers/${p.id}`, body) : await api('POST', '/providers', body);
      modelLists.delete(r.id);
      dialog.close(); await refresh(); drawModels();
    }) }, 'Save')]);
}

// ---------------------------------------------------------------- settings
let polling;
function drawSettings() {
  clearTimeout(polling);
  const s = S.settings, w = S.whisper;
  const put = p => api('PATCH', '/settings', p).then(x => (S.settings = x), toast);
  const about = { base: 'Fast, good for English', small: 'Recommended, handles accents and names better', turbo: 'Most accurate, slower and needs more memory' };
  const model = w.models.find(m => m.id === s.whisper_model), ready = w.engine && model?.installed;
  const speech = h('section.panel', {}, h('h3', {}, 'Listening'),
    h('.field', {}, h('span', {}, 'You speak'), h('.ticks', {}, LANGS.filter(l => !['auto', 'hinglish'].includes(l[0])).map(([c, t]) => h('label.tick', {}, h('input', { type: 'checkbox', checked: s.spoken.includes(c), onchange: async e => {
      const list = e.target.checked ? [...S.settings.spoken, c] : S.settings.spoken.filter(x => x !== c);
      if (!list.length) { e.target.checked = true; return toast('Choose at least one language.'); }
      await put({ spoken: list }); drawSettings();
    } }), t))), h('small', {}, 'Tick only what you really speak: fewer languages means fewer mix-ups. For Hinglish, tick Hindi and English')),
    s.spoken.includes('hi') && hindiSetup(box => fill(box, h('p', {}, 'Hindi listening is ready.'))),
    h('p.muted', {}, 'Whisper handles every other language. Everything you say is turned into text on this computer and never sent anywhere.'),
    field('Quality', select(w.models.map(m => [m.id, `${about[m.id]} (${m.mb} MB${m.installed ? ', installed' : ''})`]), s.whisper_model, async e => { await put({ whisper_model: e.target.value }); drawSettings(); })),
    w.progress != null ? h('.stack', {}, h('.bar', { role: 'progressbar', 'aria-valuenow': w.progress, 'aria-label': 'Download' }, h('i', { style: { width: w.progress + '%' } })), h('span.muted', {}, `Downloading, ${w.progress}%`))
      : ready ? h('p', {}, 'Ready to listen.')
        : h('.row', {}, h('button.btn', { onclick: act(async () => { S.whisper = await api('POST', '/whisper', { model: S.settings.whisper_model }); drawSettings(); }) }, `Download (${(model?.mb ?? 0) + (w.engine ? 0 : 9)} MB)`)),
    w.error && h('p', { style: { color: 'var(--alert)' } }, w.error));
  const v = S.voices;
  const talk = h('section.panel', {}, h('h3', {}, 'Natural voices'),
    h('p.muted', {}, 'Ten lifelike voices in 31 languages, including English and Hindi. They run on this computer. Other languages use the voices built into Windows.'),
    v.progress != null ? h('.stack', {}, h('.bar', { role: 'progressbar', 'aria-valuenow': v.progress, 'aria-label': 'Download' }, h('i', { style: { width: v.progress + '%' } })), h('span.muted', {}, v.progress < 99 ? `Downloading, ${v.progress}%` : 'Setting up'))
      : v.installed ? h('p', {}, 'Ready to speak.') : h('.row', {}, h('button.btn', { onclick: act(async () => { S.voices = await api('POST', '/voices'); drawSettings(); }) }, `Download (${v.mb} MB)`)),
    v.error && h('p', { style: { color: 'var(--alert)' } }, v.error));
  if (w.progress != null || v.progress != null) polling = setTimeout(async () => {
    try { [S.whisper, S.voices] = await Promise.all([api('GET', '/whisper'), api('GET', '/voices')]); } catch {}
    if ($('settings').hidden) { if (S.whisper.progress != null || S.voices.progress != null) drawSettings(); return; }
    // Leave half-typed text alone: only the speech panel changes.
    if (document.activeElement?.matches('#settings input, #settings textarea')) document.activeElement.blur();
    drawSettings();
  }, 700);
  $('settings').replaceChildren(h('.narrow.stack', {}, h('h2', {}, 'Settings'),
    h('section.panel', {}, h('h3', {}, 'You'),
      h('.two', {}, field('Your name', h('input', { value: s.user_name, onchange: e => put({ user_name: e.target.value.trim() }) }), 'What people call you'),
        h('.field', {}, h('span', {}, 'They reply in'), select(LANGS, s.language, e => put({ language: e.target.value })),
          S.members.some(m => m.language) && h('.row', {}, confirmButton('Use for everyone', 'Replace everyone’s own choice?', async () => { for (const m of S.members.filter(m => m.language)) await patch(m.id, { language: '' }); drawSettings(); toast('Everyone now replies in the language chosen here.'); }, 'button.link')))),
      field('About you', h('textarea', { value: s.about_user, onchange: e => put({ about_user: e.target.value }) }), 'Anything everyone here should know')),
    speech, sourcePanel(), cloudPanel(drawSettings), talk,
    h('section.panel', {}, h('h3', {}, 'Voice copying'), copySetup(box => fill(box, h('p.muted', {}, 'Ready. Open someone, then Voice and AI, to add a recording.')))),
    h('section.panel', {}, h('h3', {}, 'Made-up people'), peopleSetup(box => fill(box, h('p.muted', {}, 'Ready. Choose “Make up people” on the Avatars page.')))),
    h('section.panel', {}, h('h3', {}, 'Conversation'),
      h('label.switch', {}, h('input', { type: 'checkbox', checked: s.learn, onchange: e => put({ learn: e.target.checked }) }), h('span'), 'Remember new things from our conversations'),
      field('People who may answer each time', select([1, 2, 3, 4, 5, 6].map(n => [n, n === 1 ? 'One' : `Up to ${n}`]), s.max_replies, e => put({ max_replies: +e.target.value })), 'More voices feel livelier but take longer')),
    S.members.length > 0 && h('section.panel', {}, h('h3', {}, 'Everyone’s memory'),
      h('p.muted', {}, 'Make everyone forget what they learned and every past conversation. To clear one person, open their Memory tab.'),
      h('.row', {}, h('button.btn.danger', { type: 'button', onclick: act(forgetFamily) }, 'Clear everyone’s memory')))));
}

speechSynthesis.onvoiceschanged = () => {};
voices();
window.__family = { stage, send, mouth }; // handy in the console
refresh().then(loadLog).then(() => hint()).catch(toast);
