/** h('button.btn', {onclick}, 'Save') - text is always text, never markup. */
export function h(tag, props = {}, ...kids) {
  const [name, ...cls] = tag.split('.');
  const el = document.createElement(name || 'div');
  if (cls.length) el.className = cls.join(' ');
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) el[k] = v;
    else if (k === 'style') for (const [p, x] of Object.entries(v)) el.style.setProperty(p, x);
    else if (k in el && k !== 'list') el[k] = k.startsWith('aria') ? String(v) : v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...kids.flat(9).filter(k => k != null && k !== false));
  return el;
}
const PATHS = {
  ear: 'M7 9a5 5 0 0 1 10 0c0 4-4 4.500-4 8a3 3 0 0 1-5.500 1.500M10 9.500a2 2 0 0 1 4 0c0 1.500-2 1.500-2 3.500',
  off: 'M7 9a5 5 0 0 1 10 0c0 4-4 4.500-4 8a3 3 0 0 1-5.500 1.500M4 4l16 16',
  edit: 'M5 19l1-4L15.500 5.500a2 2 0 0 1 3 3L9 18z',
};
export function icon(n) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), p = document.createElementNS(s.namespaceURI, 'path');
  s.setAttribute('viewBox', '0 0 24 24'); s.setAttribute('aria-hidden', 'true');
  p.setAttribute('d', PATHS[n]); s.append(p);
  return s;
}
export async function api(method, url, body) {
  const form = body instanceof FormData || body instanceof Blob;
  let r;
  try {
    r = await fetch('/api' + url, { method, body: form ? body : body && JSON.stringify(body), headers: form || !body ? {} : { 'content-type': 'application/json' } });
  } catch { throw new Error('The app is not responding. Restart AI Family.'); }
  if (!r.ok) throw new Error((await r.json().catch(() => null))?.error ?? `Something went wrong (${r.status}).`);
  return r.json();
}
let timer;
export function toast(msg) {
  const t = document.getElementById('toast');
  // An open dialog covers the page, so show the message inside it.
  const d = document.querySelector('dialog[open] .body');
  (d ?? document.body).append(t);
  t.textContent = msg.message ?? msg;
  t.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => { t.hidden = true; document.body.append(t); }, 6000);
}
/** Run an action from a button: disables it meanwhile and reports failures. */
export const act = fn => async e => {
  e?.preventDefault?.();
  const b = e?.submitter ?? e?.currentTarget;
  if (b?.tagName === 'BUTTON') b.disabled = true;
  try { await fn(e); } catch (x) { console.error(x); toast(x); } finally { if (b?.tagName === 'BUTTON') b.disabled = false; }
};
/** Two-step delete: the button asks for confirmation in place. */
/** Replaces what is in `box`, leaving out empty (null, false) parts. */
export const fill = (box, ...parts) => box.replaceChildren(...parts.flat().filter(x => x != null && x !== false));
export function confirmButton(label, sure, fn, cls = 'button.btn.danger') {
  const b = h(cls, { type: 'button' }, label);
  let armed;
  b.onclick = e => {
    if (!armed) { armed = setTimeout(() => { armed = null; b.textContent = label; }, 4000); b.textContent = sure; return; }
    clearTimeout(armed); armed = null; b.textContent = label;
    act(fn)(e);
  };
  return b;
}
export const field = (label, input, note) => h('label.field', {}, h('span', {}, label), input, note && h('small', {}, note));
export const select = (options, value, onchange) => {
  const s = h('select', { onchange }, options.map(([v, t]) => h('option', { value: v }, t)));
  s.value = value;
  return s;
};
