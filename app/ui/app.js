'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const root = document.getElementById('root');

// Alle Texte vom Server landen nur als Textknoten im Fenster (nie als HTML).
function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (k in el && k !== 'list') el[k] = v;
    else el.setAttribute(k, v);
  }
  el.append(...kids.flat().filter(x => x != null && x !== false));
  return el;
}
const api = (cmd, args = {}) => invoke('api', { cmd, args });

let toastTimer;
function toast(text, bad) {
  const t = document.getElementById('toast');
  t.textContent = text;
  t.className = 'show' + (bad ? ' bad' : '');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.className = ''), bad ? 8000 : 3500);
}

// Deutliche Rückmeldung nach jedem Speichern
let savedTimer;
function saved(text = 'Gespeichert') {
  document.getElementById('saved')?.remove();
  const check = h('span', { class: 'check-ring' });
  check.innerHTML = '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M7.5 12.5l3 3 6-6.5"/></svg>';
  const box = h('div', { id: 'saved', role: 'status' }, check, h('span', {}, text));
  document.body.append(box);
  clearTimeout(savedTimer);
  savedTimer = setTimeout(() => box.remove(), 2600);
}

// Eigene Zeitauswahl: große Felder statt des kleinen Browser-Feldes
function pickTime(title, value) {
  return new Promise(resolve => {
    let [hour, minute] = value ? value.split(':') : ['18', '00'];
    const two = n => String(n).padStart(2, '0');
    const done = v => { modal.remove(); resolve(v); };
    const shown = h('div', { class: 'time-shown' });
    const grid = (values, current, set) => h('div', { class: 'time-grid' }, values.map(v => h('button', { class: v === current() ? 'on' : '', 'data-v': v, onclick: e => {
      set(v);
      [...e.target.parentElement.children].forEach(c => c.classList.toggle('on', c === e.target));
      shown.textContent = `${hour}:${minute}`;
    } }, v)));
    const hours = Array.from({ length: 24 }, (_, i) => two(i));
    const minutes = Array.from({ length: 12 }, (_, i) => two(i * 5));
    if (!minutes.includes(minute)) minutes.push(minute);
    shown.textContent = `${hour}:${minute}`;
    const panel = h('div', { class: 'panel time-panel' }, h('h2', {}, title), shown,
      h('div', { class: 'time-label' }, 'Stunde'), grid(hours, () => hour, v => { hour = v; }),
      h('div', { class: 'time-label' }, 'Minute'), grid(minutes.sort(), () => minute, v => { minute = v; }),
      h('div', { class: 'tools' }, h('button', { class: 'ghost', onclick: () => done('') }, 'Keine Zeit'), h('span', { class: 'grow' }),
        h('button', { onclick: () => done(null) }, 'Abbrechen'), h('button', { class: 'primary', onclick: () => done(`${hour}:${minute}`) }, 'Übernehmen')));
    const modal = h('div', { class: 'modal', onkeydown: e => e.key === 'Escape' && done(null), onclick: e => e.target === modal && done(null) }, panel);
    document.body.append(modal);
    panel.querySelector('.time-grid button.on')?.focus();
  });
}

// Große Bedienung für Handy/Tablet: automatisch (spacedesk u. ä. oder Finger) oder fest
let bigMode = 'auto', touched = false, screenName = null, shown = null, touchAt = 0, moved = 0;
try { bigMode = localStorage.getItem('big') || 'auto'; } catch { /* ohne Speicher */ }
const BIG_NAMES = { auto: 'Automatisch', on: 'Handy (groß)', off: 'Monitor (normal)' };
async function checkScreen(force) {
  try { screenName = await invoke('screen'); } catch { screenName = null; }
  const big = bigMode === 'on' || (bigMode === 'auto' && (touched || !!screenName));
  // Auch bei anderem Bildschirm neu berechnen, sonst bleibt der alte Zoom stehen
  const state = [big, screenName, screen.availWidth, screen.availHeight].join();
  if (state === shown && !force) return;
  shown = state;
  document.documentElement.classList.toggle('big', big);
  try { await invoke('set_big', { big }); } catch { /* nur CSS */ }
}
function setBig(mode) {
  bigMode = mode; touched = false;
  try { localStorage.setItem('big', mode); } catch { /* egal */ }
  const label = document.getElementById('bigname');
  if (label) label.textContent = BIG_NAMES[mode];
  checkScreen(true);
}
addEventListener('pointerdown', e => {
  if (e.pointerType === 'mouse') return;
  touchAt = Date.now(); moved = 0;
  if (!touched) { touched = true; checkScreen(); }
}, true);
// Wieder an der Maus: zurück zur normalen Ansicht
addEventListener('pointermove', e => {
  if (!touched || e.pointerType !== 'mouse' || Date.now() - touchAt < 2000) return;
  moved += Math.abs(e.movementX) + Math.abs(e.movementY);
  if (moved > 200) { touched = false; checkScreen(); }
}, true);
addEventListener('resize', () => checkScreen());
setInterval(checkScreen, 1500);
checkScreen();

function dialog(text, { password, input, ok = 'OK', danger, check } = {}) {
  return new Promise(resolve => {
    const field = password || input ? h('input', { type: password ? 'password' : 'text', 'aria-label': text, autocomplete: 'off' }) : null;
    const box = check ? h('input', { type: 'checkbox' }) : null;
    const done = v => { modal.remove(); resolve(v); };
    const form = h('form', { class: 'panel', onsubmit: e => { e.preventDefault(); done(field ? field.value : check ? { check: box.checked } : true); } },
      h('h2', {}, text), field, check ? h('label', { class: 'check' }, box, check) : null,
      h('div', { class: 'tools' },
        h('button', { type: 'button', onclick: () => done(null) }, 'Abbrechen'),
        h('button', { class: danger ? 'danger' : 'primary' }, ok)));
    const modal = h('div', { class: 'modal', onkeydown: e => e.key === 'Escape' && done(null) }, form);
    document.body.append(modal);
    (field || form.querySelector('button')).focus();
  });
}

// Führt einen Befehl aus und fragt bei Bedarf einmal nach dem Adminpasswort.
async function sudoApi(cmd, args) {
  try { return await api(cmd, args); }
  catch (e) {
    if (e !== 'NEED_SUDO') throw e;
    const pw = await dialog('Passwort deines Benutzers auf dem Server (für Adminrechte)', { password: true, ok: 'Weiter' });
    if (pw == null) throw 'Abgebrochen';
    await api('sudo', { password: pw });
    return api(cmd, args);
  }
}
const fail = e => { if (e !== 'Abgebrochen' && e !== 'LOCKED') toast(e === 'OFFLINE' ? 'Der Server ist nicht erreichbar.' : String(e), true); };

const gb = n => (n / 1073741824).toLocaleString('de-DE', { maximumFractionDigits: 1 }) + ' GB';
const size = n => n >= 1073741824 ? gb(n) : n >= 1048576 ? (n / 1048576).toFixed(0) + ' MB' : n >= 1024 ? (n / 1024).toFixed(0) + ' KB' : n + ' B';
const dur = s => s >= 86400 ? Math.floor(s / 86400) + ' Tagen' : s >= 3600 ? Math.floor(s / 3600) + ' Std.' : Math.max(1, Math.floor(s / 60)) + ' Min.';

const GROUPS = [['Steuern', ['apps', 'mc', 'plan', 'web']], ['Warten', ['back', 'shop', 'upd', 'clean']], ['Werkzeuge', ['term', 'files', 'logs', 'hist']]];
const TABS = { home: 'Übersicht', mc: 'Minecraft', apps: 'Programme', plan: 'Zeitplan', logs: 'Logs', web: 'Weboberflächen', hist: 'Verlauf', back: 'Backup', clean: 'Aufräumen', shop: 'Apps', term: 'Terminal', files: 'Dateien', upd: 'Updates', set: 'Einstellungen' };
let S;
const ICONS = {
  home: 'M3 11l9-8 9 8M5 10v10h5v-6h4v6h5V10', mc: 'M4 4h16v16H4zM8 9h2v2H8zM14 9h2v2h-2zM10 13h4v4h-4z', apps: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  plan: 'M5 5h14v15H5zM5 10h14M8 3v4M16 3v4', logs: 'M6 3h9l4 4v14H6zM9 11h7M9 15h7', web: 'M12 3a9 9 0 100 18 9 9 0 000-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18',
  term: 'M4 5h16v14H4zM7 9l3 3-3 3M13 15h4', files: 'M3 6h6l2 2h10v11H3z', upd: 'M20 12a8 8 0 11-3-6.2M20 4v5h-5',
  hist: 'M4 4v16h16M7 15l4-5 3 3 5-7', back: 'M12 3v11M7 10l5 5 5-5M4 20h16',
  clean: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5',
  shop: 'M5 8h14l-1 12H6zM9 8V6a3 3 0 016 0v2',
  screen: 'M4 5h16v11H4zM9 20h6M12 16v4',
  set: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4', lock: 'M6 11h12v9H6zM8 11V8a4 4 0 018 0v3',
};
function icon(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24'); svg.setAttribute('class', 'ico'); svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(ns, 'path');
  path.setAttribute('d', ICONS[name]);
  svg.append(path);
  return svg;
}
const fresh = () => ({ tab: 'home', online: null, stats: null, prev: null, programs: null, dockerLocked: false, filter: 'Alle', search: '', cfg: null, dir: '', logSource: { kind: 'System', id: '' }, waking: 0, busy: {}, lastPrograms: 0, gen: 0, expected: {}, warned: {}, running: null, lastWatch: 0, backupTry: 0, graceful: false });
let pollTimer, term, fit, termId = 0, resizeObs;

// ---------- Sperrbildschirm und Einrichtung ----------
async function boot() {
  stopAll();
  const st = await api('state');
  if (!st.configured) return setupScreen();
  if (!st.unlocked) return lockScreen();
  return start();
}

function formScreen(title, intro, fields, button, submit, extra) {
  const error = h('div', { class: 'error', role: 'alert' });
  const btn = h('button', { class: 'primary' }, button);
  const form = h('form', { class: 'panel', onsubmit: async e => {
    e.preventDefault(); error.textContent = ''; btn.disabled = true; btn.textContent = 'Bitte warten …';
    try { await submit(); }
    catch (err) { error.textContent = String(err); btn.disabled = false; btn.textContent = button; }
  } }, h('h1', {}, title), h('p', {}, intro), ...fields, error, btn, extra);
  root.replaceChildren(h('div', { class: 'center' }, form));
  form.querySelector('input').focus();
}

function lockScreen() {
  const pw = h('input', { type: 'password', required: true, autocomplete: 'off' });
  formScreen('Server Dashboard', 'Gib dein App-Passwort ein.', [h('label', {}, 'App-Passwort', pw)], 'Entsperren',
    async () => { await api('unlock', { password: pw.value }); start(); },
    h('button', { type: 'button', class: 'ghost', onclick: async () => {
      if (await dialog('App-Passwort vergessen? Die gespeicherten Daten werden auf diesem PC gelöscht, danach richtest du die App neu ein.', { ok: 'Daten löschen', danger: true })) { await api('forget'); boot(); }
    } }, 'Passwort vergessen?'));
}

function setupScreen() {
  const f = (props) => h('input', props);
  const host = f({ required: true, placeholder: 'z. B. 192.168.178.20' }), port = f({ type: 'number', value: 22, min: 1, max: 65535 });
  const user = f({ required: true, autocomplete: 'off' }), pass = f({ type: 'password', required: true });
  const a1 = f({ type: 'password', required: true, minLength: 4 }), a2 = f({ type: 'password', required: true });
  const np = f({ type: 'checkbox', checked: true }), wol = f({ type: 'checkbox', checked: true });
  formScreen('Einrichtung', 'Nur einmal nötig. Der Server muss eingeschaltet sein. Dein Server-Passwort wird nicht gespeichert.', [
    h('label', {}, 'IP-Adresse des Servers', host),
    h('div', { class: 'grid2' }, h('label', {}, 'Benutzername', user), h('label', {}, 'SSH-Port', port)),
    h('label', {}, 'Passwort auf dem Server', pass),
    h('label', { class: 'check' }, np, 'Neustart und Herunterfahren ohne Passwort erlauben'),
    h('label', { class: 'check' }, wol, 'Wecken per Netzwerk auf dem Server einrichten'),
    h('div', { class: 'grid2' }, h('label', {}, 'Neues App-Passwort', a1), h('label', {}, 'Wiederholen', a2)),
  ], 'Verbinden', async () => {
    if (a1.value !== a2.value) throw 'Die App-Passwörter stimmen nicht überein';
    const r = await api('setup', { host: host.value, port: Number(port.value), user: user.value, pass: pass.value, app_pw: a1.value, nopass_power: np.checked, wol: wol.checked });
    await start();
    if (r.warning) toast(r.warning, true);
  });
}

// ---------- Hauptfenster ----------
async function start() {
  S = fresh();
  S.cfg = await api('config');
  applyAccent();
  draw();
  tick();
  const me = S;
  api('graceful_state').then(on => { if (S === me && on) { me.graceful = true; drawHead(); } }, () => {});
}

function stopAll() {
  clearTimeout(pollTimer);
  closeTerm();
  document.querySelectorAll('.modal').forEach(m => m.remove());
  if (S) S.gen = -1;
  S = null;
}

const applyAccent = () => document.documentElement.style.setProperty('--accent', S.cfg.settings.accent);

async function lock() { stopAll(); await api('lock'); boot(); }

function openGroups() {
  try { return JSON.parse(localStorage.getItem('nav')) || []; } catch { return []; }
}
const navButton = k => h('button', { class: S.tab === k ? 'on' : '', onclick: () => go(k) }, icon(k), TABS[k]);

function draw() {
  closeTerm();
  root.replaceChildren(h('div', { class: 'app' },
    h('nav', {}, h('div', { class: 'brand' }, 'Server'),
      navButton('home'),
      GROUPS.flatMap(([group, tabs]) => {
        const open = openGroups().includes(group) || tabs.includes(S.tab);
        return [h('button', { class: 'navgroup' + (open ? ' open' : ''), 'aria-expanded': String(open), onclick: () => {
          const now = openGroups().filter(g => g !== group);
          if (!open) now.push(group);
          try { localStorage.setItem('nav', JSON.stringify(now)); } catch { /* egal */ }
          // Die Gruppe des offenen Reiters bleibt sichtbar
          const scroll = document.querySelector('nav').scrollTop;
          draw(); document.querySelector('nav').scrollTop = scroll;
        } }, group), ...(open ? tabs.map(navButton) : [])];
      }),
      navButton('set'),
      h('div', { class: 'foot' }, `Abfrage alle ${S.cfg.settings.interval} s`, h('br'), 'nur bei sichtbarem Fenster'),
      h('button', { title: 'Ansicht umschalten', onclick: () => setBig({ auto: 'on', on: 'off', off: 'auto' }[bigMode]) }, icon('screen'), h('span', { id: 'bigname' }, BIG_NAMES[bigMode])),
      h('button', { onclick: lock }, icon('lock'), 'Sperren')),
    h('main', {}, h('header', { id: 'head' }), h('div', { id: 'view' }))));
  drawHead();
  drawView();
}

function go(tab) {
  S.tab = tab;
  S.lastPrograms = 0;
  draw();
  clearTimeout(pollTimer);
  tick();
}

function drawHead() {
  const head = document.getElementById('head');
  if (!head) return;
  const up = S.online === true, down = S.online === false;
  const text = up ? `${S.stats?.host ?? S.cfg.host} ist online` + (S.stats ? ` · seit ${dur(S.stats.uptime)}` : '')
    : down ? (Date.now() < S.waking ? 'Wird geweckt …' : 'Nicht erreichbar oder ausgeschaltet') : 'Verbinde …';
  const off = up && S.stats?.shutdown_in != null ? clock(S.stats.shutdown_in) : '';
  const key = [S.tab, S.online, text, off, S.graceful].join('|');
  if (head.dataset.key === key) return;
  head.dataset.key = key;
  head.replaceChildren(
    h('div', { class: 'title' }, h('h1', {}, TABS[S.tab]), h('div', { class: 'state' }, h('span', { class: 'dot ' + (up ? 'run' : down ? 'off' : '') }), text)),
    up && S.stats?.shutdown_in != null ? h('button', { style: 'color:var(--amber)', title: 'Timer abbrechen', onclick: () => setTimer(0) }, `Aus in ${clock(S.stats.shutdown_in)} · Abbrechen`) : '',
    up && S.graceful ? h('button', { style: 'color:var(--amber)', onclick: async () => {
      try { await sudoApi('graceful_cancel'); S.graceful = false; drawHead(); toast('Abgebrochen.'); } catch (e) { fail(e); }
    } }, 'Vorwarnung läuft · Abbrechen') : '',
    up ? h('button', { onclick: timerDialog }, 'Timer') : '',
    up ? h('button', { onclick: () => power('reboot') }, 'Neustart') : '',
    up ? h('button', { class: 'danger', onclick: () => power('off') }, 'Herunterfahren') : '',
    down ? h('button', { class: 'primary', onclick: wake }, 'Einschalten') : '');
}

// Wer spielt gerade? Leer, wenn Crafty nicht verbunden ist.
async function playing() {
  try {
    const c = await api('crafty');
    return (c.servers || []).filter(s => s.running && s.online > 0);
  } catch { return []; }
}
const playerText = list => list.map(s => `${s.name}: ${s.online} Spieler${s.players.length ? ' (' + s.players.join(', ') + ')' : ''}`).join('; ');

function gone(op) {
  closeTerm();
  toast(op === 'off' ? 'Der Server fährt herunter.' : 'Der Server startet neu.');
  S.online = false; S.stats = S.prev = S.programs = S.running = null; S.graceful = false; S.quietUntil = Date.now() + 8000;
  draw();
}

// Du entscheidest: sofort, mit Vorwarnung oder gar nicht.
function choosePlayers(text, verb, warnable) {
  return new Promise(resolve => {
    const mins = h('input', { type: 'number', min: 1, max: 60, value: S.cfg.settings.warn_minutes, 'aria-label': 'Vorwarnzeit in Minuten' });
    const done = v => { modal.remove(); resolve(v); };
    const form = h('form', { class: 'panel', onsubmit: e => { e.preventDefault(); done({ warn: Math.min(60, Math.max(1, Math.round(Number(mins.value)) || 5)) }); } },
      h('h2', {}, `Es wird gespielt. ${text}`),
      warnable ? h('label', {}, 'Vorwarnzeit in Minuten', mins)
        : h('div', { style: 'color:var(--mute)' }, 'Für eine Chat-Warnung aktiviere sie unter „Minecraft“.'),
      h('div', { class: 'tools' },
        h('button', { type: 'button', onclick: () => done(null) }, 'Abbrechen'),
        h('button', { type: 'button', class: 'danger', onclick: () => done({ warn: 0 }) }, 'Sofort ' + verb),
        warnable ? h('button', { class: 'primary' }, 'Erst warnen') : null));
    const modal = h('div', { class: 'modal', onkeydown: e => e.key === 'Escape' && done(null) }, form);
    document.body.append(modal);
    form.querySelector('button').focus();
  });
}

async function power(op) {
  const verb = op === 'off' ? 'herunterfahren' : 'neu starten';
  try {
    const busy = await playing();
    if (busy.length) {
      const choice = await choosePlayers(playerText(busy), verb, await api('warn_state'));
      if (!choice) return;
      if (choice.warn) {
        await sudoApi('graceful', { op, minutes: choice.warn });
        S.graceful = true; drawHead();
        return toast(`Die Spieler wurden gewarnt. In ${choice.warn} Min. geht es los.`);
      }
    } else if (!(await dialog(`Server wirklich ${verb}?`, { ok: 'Ja, ausführen', danger: true }))) return;
    await sudoApi('power', { op });
    gone(op);
  } catch (e) { fail(e); }
}

const clock = s => s >= 3600 ? `${Math.floor(s / 3600)} Std. ${Math.floor(s % 3600 / 60)} Min.` : `${Math.max(1, Math.ceil(s / 60))} Min.`;

async function setTimer(minutes) {
  try {
    await sudoApi('timer', { minutes });
    toast(minutes ? `Der Server fährt in ${clock(minutes * 60)} herunter.` : 'Timer abgebrochen.');
    tick();
  } catch (e) { fail(e); }
}

function timerDialog() {
  const mins = h('input', { type: 'number', min: 1, max: 10080, placeholder: 'z. B. 90' });
  const at = h('input', { type: 'time' });
  const close = () => modal.remove();
  const go = m => { close(); setTimer(m); };
  const form = h('form', { class: 'panel', onsubmit: e => {
    e.preventDefault();
    if (at.value) {
      // Uhrzeit dieses PCs, in Minuten umgerechnet
      const [hh, mm] = at.value.split(':').map(Number);
      const t = new Date(); t.setHours(hh, mm, 0, 0);
      if (t <= new Date()) t.setDate(t.getDate() + 1);
      return go(Math.max(1, Math.round((t - Date.now()) / 60000)));
    }
    const m = Math.round(Number(mins.value));
    if (m >= 1 && m <= 10080) go(m); else toast('Gib Minuten oder eine Uhrzeit ein.', true);
  } },
    h('h2', {}, 'Herunterfahren planen'),
    h('div', { class: 'tools' }, [[15, '15 Min.'], [30, '30 Min.'], [60, '1 Std.'], [120, '2 Std.']].map(([m, n]) => h('button', { type: 'button', onclick: () => go(m) }, n))),
    h('label', {}, 'Oder in … Minuten', mins),
    h('label', {}, 'Oder um Uhrzeit', at),
    h('div', { class: 'tools' }, h('button', { type: 'button', onclick: close }, 'Abbrechen'), h('button', { class: 'primary' }, 'Timer starten')));
  const modal = h('div', { class: 'modal', onkeydown: e => e.key === 'Escape' && close() }, form);
  document.body.append(modal);
  form.querySelector('button').focus();
}

// ---------- Weboberflächen ----------
function webView(view) {
  const links = S.cfg.settings.links;
  let editing = -1;
  const open = (index, browser) => invoke('open_link', { index, browser }).catch(fail);
  const store = async next => {
    const c = S.cfg;
    try {
      await api('save', { settings: { ...c.settings, links: next }, host: c.host, port: c.port, mac: c.mac, broadcast: c.broadcast });
      S.cfg = await api('config');
      drawView();
      return true;
    } catch (e) { fail(e); return false; }
  };
  const name = h('input', { placeholder: 'Name, z. B. Portainer', 'aria-label': 'Name', required: true });
  const url = h('input', { placeholder: `http://${S.cfg.host}:9000`, 'aria-label': 'Adresse', required: true, style: 'flex:2' });
  view.append(
    links.length ? h('section', { class: 'tiles' }, links.map((l, i) => h('article', { class: 'card tile', style: `--n:${i}` },
      h('div', { class: 'top' }, h('div', { class: 'avatar' }, l.name.slice(0, 1).toUpperCase()),
        h('div', { class: 'main' }, h('div', { class: 'name' }, l.name), h('div', { class: 'sub' }, l.url))),
      h('div', { class: 'tools' },
        h('button', { class: 'primary grow', onclick: () => open(i, false) }, 'Öffnen'),
        h('button', { onclick: () => open(i, true) }, 'In Chrome')),
      h('div', { class: 'tools small' },
        h('button', { class: 'ghost', onclick: () => { editing = i; name.value = l.name; url.value = l.url; name.focus(); } }, 'Bearbeiten'),
        h('button', { class: 'ghost', onclick: async () => { if (await dialog(`„${l.name}“ entfernen?`, { ok: 'Entfernen', danger: true })) store(links.filter((_, n) => n !== i)); } }, 'Entfernen')))))
      : h('div', { class: 'card empty' }, 'Noch keine Weboberfläche gespeichert.'),
    h('form', { id: 'linkform', class: 'card tools', onsubmit: e => {
      e.preventDefault();
      let u = url.value.trim();
      if (!/^https?:\/\//i.test(u)) u = 'http://' + u;
      const link = { name: name.value.trim(), url: u };
      store(editing < 0 ? [...links, link] : links.map((l, n) => (n === editing ? link : l)));
    } }, name, url, h('button', { class: 'primary' }, 'Speichern')));
}

async function wake() {
  try {
    await api('wake');
    S.waking = Date.now() + 90000;
    toast('Wecksignal gesendet. Das Hochfahren dauert meist unter einer Minute.');
    drawHead();
  } catch (e) { fail(e); }
}

// ---------- Abfragen ----------
// Was bei ausgeschaltetem Server geändert wurde, jetzt übertragen
async function syncPending(me) {
  if (me.syncing || me.syncAsked || !me.online) return;
  me.syncing = true;
  try {
    // Zeitplan bei jeder Verbindung merken, damit er auch bei ausgeschaltetem Server da ist
    if (!me.planRead) { await api('plan'); me.planRead = true; }
    let warn = null;
    try { warn = localStorage.getItem('warnPending'); } catch { /* egal */ }
    const plan = await api('plan_pending');
    if (plan || warn) {
      me.syncAsked = true;
      if (await dialog('Der Server ist wieder an. Deine Änderungen von vorher jetzt übertragen?', { ok: 'Übertragen' })) {
        if (plan) await sudoApi('plan_sync');
        if (warn) { await sudoApi(warn); localStorage.removeItem('warnPending'); }
        saved('Übertragen');
      }
    }
  } catch (e) { if (e !== 'OFFLINE') fail(e); }
  me.syncing = false;
}

async function tick() {
  const me = S;
  if (!me || me.ticking) return;
  clearTimeout(pollTimer);
  me.ticking = true;
  try {
    const visible = !document.hidden && !(await invoke('minimized'));
    if (!(me.quietUntil > Date.now())) {
      if (visible) await poll(me);
      if (me.online) me.waking = null;
      else if (me.waking && Date.now() > me.waking) {
        me.waking = null;
        dialog('Der Server ist nach dem Wecksignal nicht angegangen. Leuchtet hinten am Server das Netzwerk-Lämpchen? Wenn nicht: einmal am Knopf einschalten, dann unter „Einstellungen“ bei „Wecken per Netzwerk“ auf „Einrichten“ klicken. War er vom Strom getrennt, muss er danach einmal normal gestartet und heruntergefahren werden.');
      }
      if (!me.online) me.syncAsked = me.planRead = false;
      else if (visible) syncPending(me);
      await background(me, visible);
    }
  } finally {
    me.ticking = false;
    // Im Hintergrund reicht eine Abfrage pro Minute
    if (S === me) pollTimer = setTimeout(tick, (document.hidden ? 60 : me.cfg.settings.interval) * 1000);
  }
}

async function poll(me) {
  const was = me.online;
  try {
    const s = await api('status');
    if (S !== me) return;
    me.prev = me.stats && { ...me.stats, at: me.at };
    me.stats = s; me.at = Date.now(); me.online = true; me.waking = 0;
  } catch (e) {
    if (S !== me) return;
    if (e !== 'OFFLINE' && was !== false) fail(e);
    me.online = false; me.stats = me.prev = me.programs = null;
  }
  drawHead();
  // Die Einstellungen nicht neu zeichnen, sonst gehen Eingaben verloren
  if (was !== me.online && !['set', 'web', 'back', 'clean', 'shop'].includes(me.tab) && !(me.tab === 'plan' && document.querySelector('.savebar.dirty'))) return drawView();
  if (!me.online) return;
  if (me.tab === 'home') drawStats();
  if (me.tab === 'home' && Date.now() - (me.lastCrafty || 0) > 10000) loadCrafty();
  if ((me.tab === 'home' || me.tab === 'apps') && Date.now() - me.lastPrograms > Math.max(10, me.cfg.settings.interval * 3) * 1000) await loadPrograms();
  if (me.tab === 'upd' && me.updating) await loadUpdates();
}
document.addEventListener('visibilitychange', () => { if (!document.hidden) tick(); });

// ---------- Hintergrund: Warnungen und geplantes Backup ----------
function warn(me, key, active, text) {
  if (!active) { delete me.warned[key]; return; }
  if (me.warned[key]) return;
  me.warned[key] = true;
  toast(text, true);
  invoke('notify', { title: 'Server Dashboard', body: text }).catch(() => {});
}

async function background(me, visible) {
  const s = me.cfg.settings;
  if (Date.now() - me.lastWatch < 60000) return;
  if (!s.alerts && !s.backup_hours && !me.graceful) return;
  me.lastWatch = Date.now();
  try {
    const st = visible && me.stats ? me.stats : await api('status');
    if (S !== me) return;
    if (s.alerts) {
      const disk = 100 * st.disk_used / ((st.disk_used + st.disk_avail) || 1);
      warn(me, 'disk', s.alert_disk > 0 && disk >= s.alert_disk, `Festplatte fast voll: ${Math.round(disk)} % belegt.`);
      warn(me, 'temp', s.alert_temp > 0 && st.temp != null && st.temp >= s.alert_temp, `Server sehr heiß: ${Math.round(st.temp)} °C.`);
      const list = s.alert_crash ? (await api('programs')).list : [];
      if (S !== me) return;
      const running = new Map(list.filter(p => p.running && (p.kind !== 'Skript' || p.id.startsWith('custom:'))).map(p => [p.kind + p.id, p.name]));
      const stopped = me.running ? [...me.running].filter(([k]) => !running.has(k) && !(Date.now() - (me.expected[k] || 0) < 180000)) : [];
      stopped.forEach(([k, name]) => warn(me, k, true, `${name} läuft nicht mehr.`));
      running.forEach((_, k) => delete me.warned[k]);
      me.running = running;
    }
    if (me.graceful) { me.graceful = await api('graceful_state'); drawHead(); }
    const due = s.backup_hours && me.cfg.backup_target && s.backup_dirs.length && Date.now() / 1000 - me.cfg.backup_last >= s.backup_hours * 3600;
    if (due && Date.now() - me.backupTry > 3600000) { me.backupTry = Date.now(); runBackup(false); }
  } catch (e) {
    if (S === me) me.running = null; // Server aus oder nicht erreichbar: kein "abgestürzt" melden
  }
}

async function runBackup(manual) {
  const me = S;
  if (!me || me.backingUp) return;
  me.backingUp = true;
  if (me.tab === 'back') drawView();
  try {
    const r = await (manual ? sudoApi('backup') : api('backup'));
    if (S !== me) return;
    me.cfg = await api('config');
    toast(`Backup fertig: ${r.name} (${size(r.size)})`);
  } catch (e) {
    if (!manual && S === me) {
      const text = e === 'NEED_SUDO' ? 'Geplantes Backup braucht dein Adminpasswort. Starte es einmal unter „Backup“.' : 'Geplantes Backup fehlgeschlagen: ' + e;
      toast(text, true); invoke('notify', { title: 'Server Dashboard', body: text }).catch(() => {});
    } else fail(e);
  } finally {
    me.backingUp = false;
    if (S === me && me.tab === 'back') drawView();
  }
}

// ---------- Backup ----------
function restoreCard() {
  const me = S;
  const list = h('div', {}, h('div', { class: 'empty' }, 'Lade …'));
  const restore = async (b, button) => {
    if (!(await dialog(`${b.name} wiederherstellen? Stoppe vorher Minecraft. Die jetzigen Ordner werden nicht gelöscht, sondern mit „.vor-…“ umbenannt.`, { ok: 'Wiederherstellen', danger: true }))) return;
    if (S !== me || me.restoring) return;
    me.restoring = true; button.disabled = true; button.textContent = 'Läuft …';
    try {
      const r = await sudoApi('restore', { name: b.name });
      await dialog(`Wiederhergestellt: ${r.folders.join(', ')}. Der alte Stand liegt daneben mit der Endung ${r.old}.`);
    } catch (e) { fail(e); }
    me.restoring = false; button.disabled = false; button.textContent = 'Wiederherstellen';
  };
  api('backups').then(all => list.replaceChildren(...(all.length ? all.map(b => h('div', { class: 'row' },
    h('div', { class: 'main' }, h('div', { class: 'name' }, b.name.slice(14, -7).replace('_', ' um ')), h('div', { class: 'sub' }, size(b.size))),
    h('button', { onclick: e => restore(b, e.currentTarget) }, 'Wiederherstellen')))
    : [h('div', { class: 'empty' }, 'Noch keine Backups auf diesem PC.')])), fail);
  return h('section', { class: 'card' }, h('h2', { style: 'padding-bottom:10px' }, 'Wiederherstellen'), list);
}

function backupView(view) {
  const c = S.cfg;
  const dirs = h('textarea', { rows: 4, 'aria-label': 'Ordner auf dem Server', placeholder: 'Ein Ordner pro Zeile, z. B.\n~/crafty/servers' });
  dirs.value = c.settings.backup_dirs.join('\n');
  const every = h('select', {}, [[0, 'Nur von Hand'], [6, 'Alle 6 Stunden'], [24, 'Einmal am Tag'], [168, 'Einmal pro Woche']].map(([v, n]) => h('option', { value: v, selected: v === c.settings.backup_hours }, n)));
  const keep = h('input', { type: 'number', min: 1, max: 100, value: c.settings.backup_keep, 'aria-label': 'Anzahl Backups' });
  const store = async () => {
    try {
      const settings = { ...c.settings, backup_keep: Math.min(100, Math.max(1, Math.round(Number(keep.value)) || 10)), backup_dirs: dirs.value.split('\n').map(x => x.trim()).filter(Boolean), backup_hours: Number(every.value) };
      await api('save', { settings, host: c.host, port: c.port, mac: c.mac, broadcast: c.broadcast });
      S.cfg = await api('config');
      return true;
    } catch (e) { fail(e); return false; }
  };
  view.append(
    h('section', { class: 'card set' }, h('h2', {}, 'Was wird gesichert (auf dem Server)'), dirs,
      h('div', {}, h('button', { onclick: async e => {
        const button = e.currentTarget;
        button.disabled = true; button.textContent = 'Suche läuft …';
        try {
          const found = await sudoApi('find_worlds');
          if (found.length) { dirs.value = found.join('\n'); toast('Gefunden und eingetragen. Prüfe die Liste und klick auf „Speichern“.'); }
          else toast('Kein Minecraft-Ordner gefunden.', true);
        } catch (err) { fail(err); }
        button.disabled = false; button.textContent = 'Minecraft-Ordner suchen';
      } }, 'Minecraft-Ordner suchen'))),
    h('section', { class: 'card set' }, h('h2', {}, 'Wohin und wie oft'),
      h('div', { class: 'tools' }, h('span', { class: 'grow' }, c.backup_target || 'Noch kein Ordner auf diesem PC gewählt'),
        h('button', { onclick: async () => { try { if ((await store()) && await api('backup_target')) { S.cfg = await api('config'); drawView(); } } catch (e) { fail(e); } } }, 'Ordner wählen')),
      h('label', {}, 'Automatisch (nur während die App offen und entsperrt ist)', every),
      h('label', {}, 'So viele Backups behalten (ältere löscht die App)', keep),
      h('div', { style: 'color:var(--mute)' }, 'Für eine saubere Minecraft-Welt den Server vorher stoppen.'),
      h('div', { style: 'color:var(--mute)' }, c.backup_last ? `Letztes Backup: ${new Date(c.backup_last * 1000).toLocaleString('de-DE')}` : 'Noch kein Backup.')),
    h('div', { class: 'tools' },
      h('button', { onclick: async () => { if (await store()) saved(); } }, 'Speichern'),
      h('button', { class: 'primary', disabled: !!S.backingUp, onclick: async () => { if (await store()) runBackup(true); } }, S.backingUp ? 'Backup läuft …' : 'Jetzt sichern')),
    restoreCard());
}

// ---------- Minecraft ----------
function mcView(view) {
  const me = S;
  const chips = h('div', { class: 'tools' }), out = h('pre', { class: 'console' }, 'Lade …'), players = h('div', {});
  const input = h('input', { style: 'flex:1;min-width:200px', placeholder: 'Befehl, z. B. say Hallo', 'aria-label': 'Minecraft-Befehl', maxLength: 250 });
  const name = h('input', { placeholder: 'Spielername', 'aria-label': 'Spielername', maxLength: 17 });
  let servers = [], timer;
  const setup = h('details', { class: 'card fold' }, h('summary', {}, 'Verbindung und Warnung'), craftyForm());
  const power = h('div', { class: 'tools' });
  const current = () => servers.find(s => s.id === me.mcServer) || servers.find(s => s.running) || servers[0];
  const send = async command => {
    const s = current();
    if (!s?.running) return fail('Dieser Server läuft nicht.');
    try { await api('mc_command', { id: s.id, command }); toast('Gesendet: ' + command); clearTimeout(timer); timer = setTimeout(load, 700); }
    catch (e) { fail(e); }
  };
  const act = async (command, player, question) => {
    if (!/^\.?[A-Za-z0-9_]{1,16}$/.test(player)) return fail('Das ist kein gültiger Spielername.');
    if (question && !(await dialog(question, { ok: 'Ja', danger: true }))) return;
    send(`${command} ${player}`);
  };
  const load = async () => {
    clearTimeout(timer);
    if (S !== me || !out.isConnected) return;
    try {
      const c = await api('crafty');
      if (!c.connected) { setup.open = true; out.textContent = 'Crafty ist noch nicht verbunden. Das geht unten bei „Verbindung und Warnung“.'; return; }
      servers = c.servers;
      const s = current();
      const control = async (op, question) => {
        if (question && !(await dialog(question, { ok: 'Ja', danger: true }))) return;
        try { await api('crafty_action', { id: s.id, op }); toast('Befehl an Crafty gesendet.'); clearTimeout(timer); timer = setTimeout(load, 1500); } catch (e) { fail(e); }
      };
      power.replaceChildren(...(!s ? [] : [
        h('span', { class: 'grow', style: 'font-weight:700' }, !s.running ? 'Gestoppt' : s.boot ? `Startet … ${s.boot.percent} % · ${s.boot.label}` : `Läuft · ${s.online ?? '?'} / ${s.max ?? '?'} Spieler`),
        s.running ? h('button', { onclick: () => control('restart_server', `${s.name} neu starten?`) }, 'Neu starten') : null,
        s.running ? h('button', { class: 'danger', onclick: () => control('stop_server', `${s.name} stoppen?`) }, 'Stoppen')
          : h('button', { class: 'primary', onclick: () => control('start_server') }, 'Server starten'),
      ].filter(Boolean)));
      chips.replaceChildren(...servers.map(x => h('button', { class: 'chip' + (x === s ? ' on' : ''), onclick: () => { me.mcServer = x.id; load(); } }, x.name + (x.running ? '' : ' (aus)'))));
      players.replaceChildren(...(s?.players.length ? s.players.map(p => h('div', { class: 'row' }, h('div', { class: 'main' }, h('div', { class: 'name' }, p)),
        h('button', { onclick: () => act('kick', p, `${p} kicken?`) }, 'Kicken'),
        h('button', { class: 'danger', onclick: () => act('ban', p, `${p} dauerhaft bannen?`) }, 'Bannen')))
        : [h('div', { class: 'empty' }, 'Gerade spielt niemand.')]));
      if (s) {
        const atEnd = out.scrollHeight - out.scrollTop - out.clientHeight < 40;
        const lines = await api('mc_log', { id: s.id });
        out.textContent = lines.join('\n') || 'Keine Ausgabe.';
        if (atEnd) out.scrollTop = out.scrollHeight;
      }
    } catch (e) { if (e !== 'OFFLINE') out.textContent = String(e); }
    if (S === me && out.isConnected) timer = setTimeout(load, document.hidden ? 30000 : 3000);
  };
  view.append(
    h('section', { class: 'card set' }, chips, power, out,
      h('form', { class: 'tools', onsubmit: e => { e.preventDefault(); const v = input.value.trim(); if (v) { send(v.replace(/^\//, '')); input.value = ''; } } }, input, h('button', { class: 'primary' }, 'Senden'))),
    h('section', { class: 'card' }, h('h2', { style: 'padding-bottom:10px' }, 'Spieler online'), players),
    h('section', { class: 'card set' }, h('h2', {}, 'Whitelist und Bann'),
      h('div', { class: 'tools' }, name,
        h('button', { onclick: () => act('whitelist add', name.value.trim()) }, 'Zur Whitelist'),
        h('button', { onclick: () => act('whitelist remove', name.value.trim()) }, 'Von Whitelist'),
        h('button', { onclick: () => act('pardon', name.value.trim()) }, 'Entbannen')),
      h('div', { class: 'tools' },
        h('button', { onclick: () => send('whitelist list') }, 'Whitelist anzeigen'),
        h('button', { onclick: () => send('whitelist on') }, 'Whitelist an'),
        h('button', { onclick: () => send('whitelist off') }, 'Whitelist aus'))),
    setup);
  load();
}

// ---------- Apps ----------
// Erst zeigen, was passiert, dann nach Bestätigung ausführen.
async function appAction(op, kind, target, name) {
  const me = S;
  const install = op === 'install';
  try {
    const plan = await api('apps_plan', { op, kind, target });
    const gone = plan.removes.length ? ` Entfernt wird: ${plan.removes.slice(0, 15).join(', ')}${plan.removes.length > 15 ? ` und ${plan.removes.length - 15} weitere` : ''}.` : '';
    const keep = install ? '' : kind === 'docker' ? ' Die Daten (Volumes) bleiben erhalten.' : ' Einstellungsdateien bleiben erhalten.';
    if (!(await dialog(`${name} ${install ? 'installieren' : 'deinstallieren'}?${gone}${keep} Befehl: ${plan.command}`, { ok: install ? 'Installieren' : 'Deinstallieren', danger: !install }))) return false;
    if (S !== me) return false;
    me.expected['Dienst' + target] = me.expected['Docker' + target] = Date.now();
    me.running = null;
    toast(`${name} wird ${install ? 'installiert' : 'entfernt'} … das kann einige Minuten dauern.`);
    await sudoApi('apps_run', { op, kind, target });
    toast(`${name} wurde ${install ? 'installiert' : 'entfernt'}.`);
    return true;
  } catch (e) { fail(e); return false; }
}

async function shopView(view) {
  const me = S;
  const chips = h('div', { class: 'tools' }), body = h('div', {});
  const term = h('input', { style: 'flex:1;min-width:220px', placeholder: 'Programm suchen, z. B. htop', 'aria-label': 'Programm suchen', value: me.shopTerm || '',
    oninput: () => { if (!term.value.trim()) { me.shopTerm = ''; draw(); } } });
  let catalog = null, found = null;
  const item = (name, text, button) => h('div', { class: 'app-item' },
    h('div', { class: 'avatar' }, name.slice(0, 1).toUpperCase()),
    h('div', { class: 'main' }, h('div', { class: 'name' }, name), h('div', { class: 'sub', title: text }, text)), button);
  const button = (installed, kind, target, name, off) => h('button', { class: installed ? 'ghost remove' : 'primary', disabled: off, title: off ? 'Zuerst Docker installieren' : null,
    onclick: async () => { if (await appAction(installed ? 'remove' : 'install', kind, target, name) && S === me && me.tab === 'shop') drawView(); } },
    installed ? 'Entfernen' : 'Installieren');
  const draw = () => {
    const cat = me.shopCat || 'Alle';
    if (me.shopTerm) {
      chips.replaceChildren();
      body.replaceChildren(!found ? h('div', { class: 'empty' }, 'Suche …')
        : found.length ? h('div', { class: 'app-list' }, found.map(f => item(f.package, f.text,
          f.protected ? h('span', { class: 'sub' }, 'Systemteil') : button(f.installed, 'paket', f.package, f.package))))
        : h('div', { class: 'empty' }, 'Nichts gefunden. Unter „Updates“ einmal nach Updates suchen.'));
      return;
    }
    if (!catalog) return body.replaceChildren(h('div', { class: 'empty' }, 'Lade Katalog …'));
    const names = ['Alle', 'Installiert', ...new Set(catalog.list.map(a => a.group))];
    chips.replaceChildren(...names.map(n => h('button', { class: 'chip' + (n === cat ? ' on' : ''), onclick: () => { me.shopCat = n; draw(); } }, n)));
    const list = catalog.list.filter(a => cat === 'Alle' || (cat === 'Installiert' ? a.installed : a.group === cat));
    const needsDocker = !catalog.docker && list.some(a => a.kind === 'docker');
    body.replaceChildren(...[
      needsDocker ? h('div', { class: 'note' }, 'Web-Apps brauchen Docker. Installiere zuerst Docker.') : null,
      list.length ? h('div', { class: 'app-list' }, list.map(a => item(a.name, a.text + (a.port ? ` · Port ${a.port}` : ''),
        button(a.installed, a.kind, a.kind === 'docker' ? a.id : a.package, a.name, a.kind === 'docker' && !catalog.docker))))
        : h('div', { class: 'empty' }, 'Noch nichts aus dem Katalog installiert.'),
    ].filter(Boolean));
  };
  const search = async () => {
    me.shopTerm = term.value.trim(); found = null; draw();
    if (!me.shopTerm) return;
    try { found = await api('apps_search', { term: me.shopTerm }); }
    catch (e) { me.shopTerm = ''; fail(e); }
    draw();
  };
  view.append(h('section', { class: 'card set' },
    h('form', { class: 'tools', onsubmit: e => { e.preventDefault(); search(); } }, term, h('button', {}, 'Suchen')), chips, body));
  draw();
  if (me.shopTerm) search();
  try { catalog = await api('apps_list'); }
  catch (e) { body.replaceChildren(h('div', { class: 'empty' }, 'Katalog nicht ladbar. Ist der Server an?')); return fail(e); }
  if (S === me && body.isConnected) draw();
}

// ---------- Aufräumen ----------
const CLEAN = {
  apt: ['Paket-Zwischenspeicher', 'Heruntergeladene Installationsdateien. Kann gefahrlos weg.'],
  autoremove: ['Nicht mehr benötigte Pakete', 'Alte Kernel und Abhängigkeiten, die nichts mehr braucht.'],
  journal: ['Alte Systemprotokolle', 'Behält die letzten 7 Tage.'],
  snap: ['Alte Snap-Versionen', 'Deaktivierte Vorgängerversionen.'],
  docker: ['Ungenutzte Docker-Reste', 'Images ohne Namen und Build-Speicher. Container und Daten bleiben.'],
  cache: ['Benutzer-Zwischenspeicher', 'Der Ordner ~/.cache. Programme legen ihn neu an.'],
  crash: ['Absturzberichte', 'Alte Fehlerberichte in /var/crash.'],
};

async function cleanView(view) {
  const me = S;
  view.append(h('div', { class: 'card empty' }, 'Prüfe den Server … das kann eine Minute dauern.'));
  let r;
  try { r = await api('clean_scan'); }
  catch (e) { if (S === me && me.tab === 'clean') view.replaceChildren(h('div', { class: 'card empty' }, 'Prüfung nicht möglich. Ist der Server an?')); return fail(e); }
  if (S !== me || me.tab !== 'clean' || !view.isConnected) return;
  const found = r.items.filter(i => i.found);
  const boxes = new Map();
  const amount = i => i.size != null && i.size > 0 ? size(i.size) : `${i.count} Stück`;
  const run = async e => {
    const ids = [...boxes].filter(([, b]) => b.checked).map(([id]) => id);
    if (!ids.length) return toast('Kreuze zuerst etwas an.', true);
    const auto = found.find(i => i.id === 'autoremove');
    const extra = ids.includes('autoremove') ? ` Entfernte Pakete: ${auto.names.slice(0, 12).join(', ')}${auto.names.length > 12 ? ' …' : ''}` : '';
    if (!(await dialog(`Aufräumen: ${ids.map(id => CLEAN[id][0]).join(', ')}?${extra}`, { ok: 'Aufräumen', danger: true }))) return;
    const btn = e.target; btn.disabled = true; btn.textContent = 'Räume auf …';
    try {
      const res = await sudoApi('clean_run', { ids });
      toast(res.failed.length ? `Nicht alles ging: ${res.failed.map(f => CLEAN[f.id][0] + ' (' + f.error + ')').join('; ')}` : `Fertig. ${size(res.freed)} frei geworden.`, !!res.failed.length);
      if (S === me && me.tab === 'clean') return drawView();
    } catch (err) { fail(err); }
    btn.disabled = false; btn.textContent = 'Ausgewählte aufräumen';
  };
  const list = (title, rows, empty) => h('section', { class: 'card' }, h('h2', { style: 'padding-bottom:10px' }, title),
    rows.length ? rows.map(([name, value]) => h('div', { class: 'row' }, h('div', { class: 'main' }, h('div', { class: 'name' }, name)), h('div', { class: 'use' }, value))) : h('div', { class: 'empty' }, empty));
  view.replaceChildren(
    h('section', { class: 'card' }, h('h2', { style: 'padding-bottom:10px' }, 'Kann aufgeräumt werden'),
      found.length ? found.map(i => {
        const box = h('input', { type: 'checkbox', 'aria-label': CLEAN[i.id][0] });
        boxes.set(i.id, box);
        return h('label', { class: 'row check' }, box, h('div', { class: 'main' }, h('div', { class: 'name' }, CLEAN[i.id][0]), h('div', { class: 'sub' }, CLEAN[i.id][1])), h('div', { class: 'use' }, amount(i)));
      }) : h('div', { class: 'empty' }, 'Alles sauber, nichts zu tun.')),
    h('div', { class: 'tools' }, h('button', { onclick: drawView }, 'Neu prüfen'), h('span', { class: 'grow' }),
      found.length ? h('button', { class: 'primary', onclick: run }, 'Ausgewählte aufräumen') : null),
    list('Größte Ordner (nur Anzeige)', r.big.map(b => [b.name, size(b.size)]), 'Keine Angaben.'),
    list('Braucht den meisten Arbeitsspeicher', r.memory.map(m => [m.name, size(m.size)]), 'Keine Angaben.'),
    list('Fehlgeschlagene Dienste', r.failed.map(n => [n, '']), 'Keine. Alles läuft.'));
}

// ---------- Verlauf ----------
function chart(title, rows, index, unit, max) {
  const ns = 'http://www.w3.org/2000/svg';
  const el = (n, attrs) => { const e = document.createElementNS(ns, n); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; };
  const svg = el('svg', { viewBox: '0 0 1000 120', preserveAspectRatio: 'none', class: 'chart', role: 'img', 'aria-label': title });
  const end = rows[rows.length - 1][0], start = end - 86400;
  // Lücken (Server aus) nicht verbinden
  let d = '', last = 0;
  for (const r of rows) {
    if (r[0] < start || r[index] == null) continue;
    const x = (1000 * (r[0] - start) / 86400).toFixed(1), y = (118 - 116 * Math.min(r[index], max) / max).toFixed(1);
    d += (r[0] - last > 180 ? `M${x} ${y}h1` : `L${x} ${y}`);
    last = r[0];
  }
  [30, 60, 90].forEach(y => svg.append(el('line', { x1: 0, x2: 1000, y1: y, y2: y, class: 'grid' })));
  svg.append(el('path', { d, class: 'line' }));
  const values = rows.filter(r => r[0] >= start && r[index] != null).map(r => r[index]);
  const hhmm = t => new Date(t * 1000).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' });
  return h('section', { class: 'card' }, h('div', { class: 'tools' }, h('h2', { class: 'grow' }, title),
    h('span', { style: 'color:var(--mute)' }, values.length ? `jetzt ${values[values.length - 1]} ${unit} · höchstens ${Math.max(...values)} ${unit}` : 'keine Werte')),
    svg, h('div', { class: 'axis' }, h('span', {}, 'vor 24 Std.'), h('span', {}, 'vor 12 Std.'), h('span', {}, hhmm(end))));
}

async function histView(view) {
  const me = S;
  view.append(h('div', { class: 'card empty' }, 'Lade Verlauf …'));
  let r;
  try { r = await api('history'); } catch (e) { return fail(e); }
  if (S !== me || me.tab !== 'hist') return;
  const set = async on => { try { await api(on ? 'history_enable' : 'history_disable'); drawView(); } catch (e) { fail(e); } };
  if (!r.on) return view.replaceChildren(h('div', { class: 'card empty' }, 'Der Server kann jede Minute Prozessor, Arbeitsspeicher und Temperatur notieren (24 Stunden, kaum Last).'),
    h('div', {}, h('button', { class: 'primary', onclick: () => set(true) }, 'Aufzeichnung starten')));
  view.replaceChildren(...(r.rows.length ? [chart('Prozessor', r.rows, 1, '%', 100), chart('Arbeitsspeicher', r.rows, 2, '%', 100), chart('Temperatur', r.rows, 3, '°C', 100)]
    : [h('div', { class: 'card empty' }, 'Noch keine Werte. In ein paar Minuten steht hier der Verlauf.')]),
    h('div', { class: 'tools' }, h('button', { onclick: drawView }, 'Aktualisieren'), h('span', { class: 'grow' }),
      h('button', { class: 'ghost', onclick: async () => { if (await dialog('Aufzeichnung beenden und Verlauf löschen?', { ok: 'Beenden', danger: true })) set(false); } }, 'Aufzeichnung beenden')));
}

// ---------- playit.gg ----------
async function loadPlayit() {
  const me = S;
  if (!me) return;
  try { me.playit = await api('playit'); } catch { return; }
  if (S === me) drawPlayit();
}
function drawPlayit() {
  const box = document.getElementById('playit');
  if (!box) return;
  const p = S.playit, own = S.cfg.settings.playit_addr;
  if (!p?.installed && !own) return box.replaceChildren();
  const address = own || p?.address || '';
  box.replaceChildren(h('div', { class: 'card' }, h('div', { class: 'row' },
    h('span', { class: 'dot' + (p?.active ? ' run' : '') }),
    h('div', { class: 'main' }, h('div', { class: 'name' }, 'playit.gg'),
      h('div', { class: 'sub' }, (p?.active ? 'läuft' : 'läuft nicht') + (address ? ' · ' + address : ' · Adresse in den Einstellungen eintragen'))),
    address ? h('button', { onclick: () => navigator.clipboard.writeText(address).then(() => toast('Adresse kopiert.'), fail) }, 'Adresse kopieren') : null)));
}

// ---------- Ansichten ----------
function drawView() {
  const view = document.getElementById('view');
  if (!view) return;
  closeTerm();
  view.replaceChildren();
  view.classList.remove('enter'); void view.offsetWidth; view.classList.add('enter');
  if (S.tab === 'set') return settingsView(view);
  if (S.tab === 'web') return webView(view);
  if (S.tab === 'back') return backupView(view);
  if (S.tab === 'plan') return planView(view);
  if (S.tab === 'mc') return mcView(view);
  if (!S.online) {
    view.append(h('div', { class: 'card empty' }, S.online === null ? 'Verbinde mit dem Server …' : 'Der Server ist nicht erreichbar. „Einschalten“ weckt ihn per Wake-on-LAN.'));
    return;
  }
  if (S.tab === 'home') { view.append(h('section', { class: 'stats', id: 'stats' }), h('section', { id: 'crafty' }), h('section', { id: 'playit' }), h('section', { id: 'running' }), h('section', { id: 'hw' })); drawHardware(); drawStats(); drawCrafty(); loadCrafty(); drawPlayit(); loadPlayit(); drawRunning(); loadPrograms(); }
  if (S.tab === 'apps') { view.append(programsCard()); drawPrograms(); loadPrograms(); }
  if (S.tab === 'logs') logsView(view);
  if (S.tab === 'hist') histView(view);
  if (S.tab === 'clean') cleanView(view);
  if (S.tab === 'shop') shopView(view);
  if (S.tab === 'term') termView(view);
  if (S.tab === 'files') filesView(view);
  if (S.tab === 'upd') updatesView(view);
}

function drawStats() {
  const box = document.getElementById('stats');
  const s = S.stats, p = S.prev;
  if (!box || !s) return;
  let cpu = null, net = null;
  if (p) {
    const total = s.cpu_total - p.cpu_total;
    if (total > 0) cpu = Math.min(100, Math.max(0, 100 * (1 - (s.cpu_idle - p.cpu_idle) / total)));
    net = Math.max(0, s.rx + s.tx - p.rx - p.tx) / ((S.at - p.at) / 1000);
  }
  const used = s.mem_total - s.mem_avail;
  const disk = s.disk_used + s.disk_avail ? 100 * s.disk_used / (s.disk_used + s.disk_avail) : 0;
  const data = [
    ['Prozessor', cpu == null ? '…' : Math.round(cpu) + ' %', cpu ?? 0, `${s.cores} Kerne`],
    ['Arbeitsspeicher', gb(used), 100 * used / s.mem_total, `von ${gb(s.mem_total)} belegt`],
    ['Festplatte', Math.round(disk) + ' %', disk, `${gb(s.disk_used)} von ${gb(s.disk_total)}`],
    ['Temperatur', s.temp == null ? '–' : Math.round(s.temp) + ' °C', Math.min(100, s.temp ?? 0), net == null ? 'Netz: …' : `Netz: ${size(Math.round(net))}/s`],
  ];
  if (!box.children.length) box.append(...data.map(([k]) => h('div', { class: 'card stat' }, h('div', { class: 'k' }, k), h('div', { class: 'v' }),
    h('div', { class: 'bar' }, h('i', {})), h('div', { class: 's' }))));
  data.forEach(([, value, pct, sub], n) => {
    const [, v, bar, note] = box.children[n].children;
    v.textContent = value; note.textContent = sub;
    bar.firstChild.style.width = pct + '%';
    bar.classList.toggle('hot', pct >= 85);
  });
}

async function drawHardware() {
  const me = S;
  if (!me.hw) {
    try { me.hw = await api('hardware'); } catch { return; }
  }
  const box = document.getElementById('hw');
  if (S !== me || !box) return;
  box.replaceChildren(h('details', { class: 'card fold', open: !!me.hwOpen, ontoggle: e => { me.hwOpen = e.target.open; } }, h('summary', {}, 'Hardware'),
    h('dl', { class: 'hw' }, me.hw.flatMap(([k, v]) => [h('dt', {}, k), h('dd', {}, v)]))));
}

async function loadCrafty() {
  const me = S;
  if (!me || me.craftyBusy) return;
  me.craftyBusy = true; me.lastCrafty = Date.now();
  try { me.crafty = await api('crafty'); me.craftyError = null; }
  catch (e) { me.craftyError = e === 'OFFLINE' ? null : String(e); }
  me.craftyBusy = false;
  if (S === me) drawCrafty();
  // Während des Starts öfter nachsehen
  clearTimeout(me.bootTimer);
  if (me.crafty?.servers?.some(s => s.boot)) me.bootTimer = setTimeout(() => { if (S === me && me.tab === 'home' && !document.hidden) loadCrafty(); }, 2000);
}

function drawCrafty() {
  const box = document.getElementById('crafty');
  if (!box) return;
  const c = S.crafty;
  if (S.craftyError) return box.replaceChildren(h('div', { class: 'note' }, S.craftyError));
  if (!c?.connected) return box.replaceChildren();
  const act = async (s, op, question) => {
    if (question && !(await dialog(question, { ok: 'Ja', danger: true }))) return;
    try { await api('crafty_action', { id: s.id, op }); toast('Befehl an Crafty gesendet.'); setTimeout(loadCrafty, 2000); } catch (e) { fail(e); }
  };
  box.replaceChildren(h('div', { class: 'card' }, h('h2', { style: 'padding-bottom:10px' }, 'Minecraft (Crafty)'),
    c.servers.length ? c.servers.map(s => h('div', { class: 'row' },
      h('span', { class: 'dot' + (s.boot ? ' starting' : s.running ? ' run' : '') }),
      h('div', { class: 'main' }, h('div', { class: 'name' }, s.name),
        h('div', { class: 'sub' }, !s.running ? 'gestoppt' : s.boot ? `startet … ${s.boot.percent} % · ${s.boot.label}` : s.players.length ? s.players.join(', ') : ['läuft', s.version].filter(Boolean).join(' · ')),
        s.boot ? h('div', { class: 'bar boot' }, h('i', { style: `width:${s.boot.percent}%` })) : null),
      s.running && !s.boot ? h('div', { style: 'font-weight:800;font-size:18px;white-space:nowrap' }, `${s.online ?? '?'} / ${s.max ?? '?'} Spieler`) : null,
      s.running ? h('div', { class: 'use' }, [s.cpu == null ? null : Math.round(s.cpu) + ' % CPU', s.mem].filter(Boolean).join(' · ')) : null,
      s.running ? h('button', { class: 'ghost', title: 'Neu starten', 'aria-label': s.name + ' neu starten', onclick: () => act(s, 'restart_server', `${s.name} neu starten?`) }, '↻') : null,
      s.running ? h('button', { class: 'act danger', onclick: () => act(s, 'stop_server', `${s.name} stoppen?`) }, 'Stopp')
        : h('button', { class: 'act', style: 'color:var(--accent)', onclick: () => act(s, 'start_server') }, 'Start')))
      : h('div', { class: 'empty' }, 'Keine Minecraft-Server in Crafty gefunden.')));
}

function craftyForm() {
  const user = h('input', { placeholder: 'Crafty-Benutzer', 'aria-label': 'Crafty-Benutzer', required: true, autocomplete: 'off' });
  const pass = h('input', { type: 'password', placeholder: 'Crafty-Passwort', 'aria-label': 'Crafty-Passwort', required: true });
  const port = h('input', { type: 'number', value: 8443, min: 1, max: 65535, 'aria-label': 'Crafty-Port', style: 'width:100px' });
  const btn = h('button', { class: 'primary' }, 'Verbinden');
  const st = S.cfg.settings;
  const warnBox = h('input', { type: 'checkbox' });
  const minutes = h('input', { type: 'number', min: 1, max: 60, value: st.warn_minutes, 'aria-label': 'Vorwarnzeit in Minuten', style: 'width:100px' });
  const message = h('input', { value: st.warn_text, maxLength: 200, 'aria-label': 'Chat-Nachricht', style: 'flex:1' });
  api('warn_state').then(on => { warnBox.checked = on; }).catch(() => {});
  const loud = h('input', { type: 'checkbox', checked: st.warn_loud });
  const apply = async () => {
    const c = S.cfg;
    try {
      const settings = { ...c.settings, warn_minutes: Math.min(60, Math.max(1, Math.round(Number(minutes.value)) || 5)), warn_text: message.value.trim() || c.settings.warn_text, warn_loud: loud.checked };
      await api('save', { settings, host: c.host, port: c.port, mac: c.mac, broadcast: c.broadcast });
      S.cfg = await api('config');
      const op = warnBox.checked ? 'warn_enable' : 'warn_disable';
      try { await sudoApi(op); localStorage.removeItem('warnPending'); }
      catch (e) {
        if (e !== 'OFFLINE') throw e;
        localStorage.setItem('warnPending', op);
        saved('Gemerkt');
        return toast('Der Server ist aus. Die Warnung wird übertragen, sobald er wieder an ist.');
      }
      saved(warnBox.checked ? 'Warnung gespeichert' : 'Warnung ist aus');
      if (warnBox.checked) toast('Für den Zeitplan diesen einmal neu speichern.');
    } catch (e) { fail(e); }
  };
  return h('form', { class: 'card set', onsubmit: async e => {
    e.preventDefault(); btn.disabled = true;
    try { await api('crafty_login', { user: user.value, pass: pass.value, port: Number(port.value) }); pass.value = ''; S.crafty = null; toast('Crafty ist verbunden. Die Server stehen auf der Übersicht.'); }
    catch (err) { fail(err); }
    btn.disabled = false;
  } }, h('h2', {}, 'Crafty-Infos auf der Übersicht'),
    h('div', { class: 'tools' }, user, pass, port, btn,
      h('button', { type: 'button', class: 'ghost', onclick: async () => { try { await api('crafty_logout'); S.crafty = null; toast('Crafty getrennt.'); } catch (e) { fail(e); } } }, 'Trennen')),
    h('label', { class: 'check' }, warnBox, 'Spieler vor dem Herunterfahren im Chat warnen'),
    h('div', { class: 'tools' }, minutes, h('span', {}, 'Min. vorher'), message),
    h('label', { class: 'check' }, loud, 'Auffällig: großer Titel und Töne (aus = nur Chat und kleine Zeile)'),
    h('div', { class: 'tools' }, h('button', { type: 'button', onclick: apply }, 'Warnung speichern')));
}

function programsCard() {
  const chips = h('div', { class: 'tools', id: 'chips' });
  return h('section', { class: 'card' },
    h('div', { class: 'tools', style: 'padding-bottom:10px' }, h('h2', { class: 'grow' }, 'Programme'),
      h('input', { placeholder: 'Suchen', 'aria-label': 'Programme suchen', value: S.search, oninput: e => { S.search = e.target.value; drawPrograms(); } }), chips),
    h('div', { id: 'plist' }));
}

async function loadPrograms() {
  const me = S;
  if (!me || me.loading) return;
  me.loading = true; me.lastPrograms = Date.now();
  try {
    const r = await api('programs');
    if (S !== me) return;
    me.programs = r.list; me.dockerLocked = r.docker_locked;
    drawPrograms();
  } catch (e) { if (S === me && e !== 'OFFLINE') fail(e); }
  finally { me.loading = false; }
}

// Auf der Übersicht nur, was gerade läuft
function drawRunning() {
  const box = document.getElementById('running');
  if (!box) return;
  const running = (S.programs || []).filter(p => p.running).sort((a, b) => a.name.localeCompare(b.name));
  box.replaceChildren(h('div', { class: 'card' },
    h('div', { class: 'tools', style: 'padding-bottom:6px' }, h('h2', { class: 'grow' }, 'Läuft gerade'), h('button', { class: 'ghost', onclick: () => go('apps') }, 'Alle Programme ›')),
    !S.programs ? h('div', { class: 'empty' }, 'Lade …') : running.length ? running.map(row) : h('div', { class: 'empty' }, 'Gerade läuft kein Programm.')));
}

function drawPrograms() {
  drawRunning();
  const list = document.getElementById('plist'), chips = document.getElementById('chips');
  if (!list) return;
  chips.replaceChildren(...['Alle', 'Docker', 'Dienst', 'Skript'].map(f => h('button', { class: 'chip' + (S.filter === f ? ' on' : ''), onclick: () => { S.filter = f; drawPrograms(); } }, f)));
  if (!S.programs) return list.replaceChildren(h('div', { class: 'empty' }, 'Lade Programme …'));
  const q = S.search.toLowerCase();
  const found = S.programs.filter(p => (S.filter === 'Alle' || p.kind === S.filter) && (p.name + ' ' + p.detail).toLowerCase().includes(q))
    .sort((a, b) => a.name.localeCompare(b.name));
  // Gestoppte Systemdienste sind meist uninteressant: erst auf Wunsch zeigen
  const hide = p => !p.running && p.kind === 'Dienst' && !q && S.filter === 'Alle' && !S.showStopped;
  const head = (text, n) => h('div', { class: 'group' }, `${text} · ${n}`);
  const running = found.filter(p => p.running), stopped = found.filter(p => !p.running);
  const rows = [
    running.length ? head('Läuft', running.length) : null, ...running.map(row),
    stopped.length ? head('Gestoppt', stopped.length) : null, ...stopped.filter(p => !hide(p)).map(row),
  ].filter(Boolean);
  const hidden = stopped.filter(hide).length;
  if (hidden || S.showStopped) rows.push(h('button', { class: 'ghost more', onclick: () => { S.showStopped = !S.showStopped; drawPrograms(); } }, S.showStopped ? 'Gestoppte Dienste ausblenden' : `${hidden} gestoppte Dienste anzeigen`));
  if (S.dockerLocked) rows.unshift(h('div', { class: 'row' }, h('div', { class: 'main' }, 'Docker braucht Adminrechte.'),
    h('button', { onclick: async () => {
      const pw = await dialog('Passwort deines Benutzers auf dem Server', { password: true });
      if (pw == null) return;
      try { await api('sudo', { password: pw }); loadPrograms(); } catch (e) { fail(e); }
    } }, 'Freischalten')));
  list.replaceChildren(...(rows.length ? rows : [h('div', { class: 'empty' }, 'Keine Programme gefunden. Eigene Skripte legst du in den Einstellungen an.')]));
}

// Seltenere Aktionen eines Programms
function menu(title, actions) {
  const done = () => modal.remove();
  const panel = h('div', { class: 'panel' }, h('h2', {}, title),
    actions.map(([label, run, cls]) => h('button', { class: cls, onclick: () => { done(); run(); } }, label)),
    h('button', { class: 'ghost', onclick: done }, 'Schließen'));
  const modal = h('div', { class: 'modal', onkeydown: e => e.key === 'Escape' && done(), onclick: e => e.target === modal && done() }, panel);
  document.body.append(modal);
  panel.querySelector('button').focus();
}

function row(p) {
  const key = p.kind + p.id;
  const busy = S.busy[key];
  const startable = p.kind !== 'Skript' || p.id.startsWith('custom:');
  const run = async op => {
    const me = S;
    if (op !== 'start' && !(await dialog(`${p.name} ${op === 'stop' ? 'stoppen' : 'neu starten'}?`, { ok: op === 'stop' ? 'Stoppen' : 'Neu starten', danger: true }))) return;
    me.busy[key] = true; me.expected[key] = Date.now(); drawPrograms();
    try { await sudoApi('action', { kind: p.kind, id: p.id, op }); }
    catch (e) { fail(e); }
    delete me.busy[key];
    if (S === me) { drawPrograms(); setTimeout(loadPrograms, 600); }
  };
  const hasLog = p.kind !== 'Skript' || p.id.startsWith('custom:');
  const use = [p.cpu == null ? null : p.cpu.toFixed(0) + ' %', p.mem == null ? null : size(p.mem)].filter(Boolean).join(' · ');
  const more = [
    p.running && startable ? ['Neu starten', () => run('restart')] : null,
    hasLog ? ['Logs ansehen', () => { S.logSource = { kind: p.kind, id: p.id, name: p.name }; go('logs'); }] : null,
    p.kind === 'Docker' || (p.kind === 'Dienst' && !/^sshd?\.service$/.test(p.id)) ? ['Deinstallieren', async () => {
      if (await appAction('remove', p.kind === 'Docker' ? 'docker' : 'dienst', p.id, p.name)) { S.programs = null; drawPrograms(); loadPrograms(); }
    }, 'danger'] : null,
  ].filter(Boolean);
  return h('div', { class: 'row' },
    h('span', { class: 'dot' + (p.running ? ' run' : '') }),
    h('div', { class: 'main' }, h('div', { class: 'name' }, p.name), h('div', { class: 'sub', title: p.detail }, p.kind)),
    h('div', { class: 'use' }, use),
    more.length ? h('button', { class: 'ghost', title: 'Mehr', 'aria-label': p.name + ' mehr', onclick: () => menu(p.name, more) }, '⋯') : null,
    p.running ? h('button', { class: 'act danger', disabled: busy, onclick: () => run('stop') }, busy ? '…' : 'Stopp')
      : h('button', { class: 'act', style: 'color:var(--accent)', disabled: busy, onclick: () => run('start') }, busy ? '…' : 'Start'));
}

function logsView(view) {
  const src = S.logSource;
  const out = h('pre', {}, 'Lade …');
  const load = async () => {
    try {
      const text = await sudoApi('logs', src);
      out.textContent = text || 'Keine Einträge.';
      out.scrollTop = out.scrollHeight;
    } catch (e) { out.textContent = String(e); }
  };
  view.append(h('div', { class: 'tools' }, h('h2', { class: 'grow' }, src.id ? src.name : 'Systemlog'),
    src.id ? h('button', { onclick: () => { S.logSource = { kind: 'System', id: '' }; drawView(); } }, 'Systemlog') : null,
    h('button', { onclick: load }, 'Aktualisieren')), out);
  load();
}

// ---------- Zeitplan ----------
// Zeigt, ob der Server sich selbst wecken kann
function wakeClock() {
  const text = h('div', { style: 'color:var(--mute)' }, 'Lese Weckuhr …');
  api('rtc_state').then(t => {
    text.textContent = t ? `Die Weckuhr des Servers steht auf ${new Date(t * 1000).toLocaleString('de-DE', { weekday: 'long', hour: '2-digit', minute: '2-digit' })} Uhr.`
      : 'Die Weckuhr des Servers ist nicht gestellt. Trage eine Zeit bei „Server an“ ein und speichere.';
  }).catch(() => { text.textContent = 'Weckuhr nicht lesbar.'; });
  return h('section', { class: 'card set' }, h('h2', {}, 'Automatisches Einschalten prüfen'), text,
    h('div', {}, h('button', { onclick: async () => {
      if (!(await dialog('Wecktest: Der Server schaltet sich jetzt ohne Vorwarnung aus und soll nach 4 Minuten von selbst angehen. Stoppe vorher Minecraft. Geht er nicht an, schalte ihn am Knopf wieder ein.', { ok: 'Test starten', danger: true }))) return;
      try { await sudoApi('rtc_test'); toast('Test läuft. Warte 5 Minuten, ohne den Server anzufassen.'); } catch (e) { fail(e); }
    } }, 'Wecktest starten')));
}

async function planView(view) {
  const me = S;
  view.append(h('div', { class: 'card empty' }, 'Lade Zeitplan …'));
  let plan;
  try { plan = await api('plan', { offline: me.online === false }); }
  catch (e) { view.replaceChildren(h('div', { class: 'card empty' }, 'Zeitplan nicht ladbar.')); return fail(e); }
  const days = plan.days;
  if (S !== me || me.tab !== 'plan') return;
  const names = ['Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag', 'Sonntag'];
  const FIELDS = [['on', 'Server an', 'einschalten'], ['off', 'Server aus', 'ausschalten'], ['mc_on', 'Minecraft an', 'Minecraft starten'], ['mc_off', 'Minecraft aus', 'Minecraft stoppen']];
  const values = days.map(d => Object.fromEntries(FIELDS.map(([k]) => [k, d[k] || ''])));
  let mcServer = plan.mc_server || '';
  const bar = h('div', { class: 'savebar show' }, h('span', { class: 'grow' }, ''), h('button', { class: 'primary', id: 'plansave' }, 'Zeitplan speichern'));
  const dirty = () => { bar.classList.add('dirty'); bar.firstChild.textContent = 'Noch nicht gespeichert'; };
  const chips = [];
  const paint = () => chips.forEach(({ el, i, k }) => { el.textContent = values[i][k] || '–'; el.classList.toggle('set', !!values[i][k]); });
  const chip = (i, k, word) => {
    const el = h('button', { class: 'time-chip', 'aria-label': `${names[i]} ${word}`, onclick: async () => {
      const t = await pickTime(`${names[i]}: ${word}`, values[i][k]);
      if (t !== null && t !== values[i][k]) { values[i][k] = t; paint(); dirty(); }
    } });
    chips.push({ el, i, k });
    return el;
  };
  const select = h('select', { 'aria-label': 'Minecraft-Server für den Zeitplan', onchange: () => { mcServer = select.value; dirty(); } },
    h('option', { value: '' }, 'Alle Server'), mcServer ? h('option', { value: mcServer, selected: true }, 'Gewählter Server') : null);
  api('crafty').then(c => {
    if (!c.connected) return;
    select.replaceChildren(h('option', { value: '' }, 'Alle Server'), ...c.servers.map(x => h('option', { value: x.id, selected: x.id === mcServer }, x.name)));
  }).catch(() => {});
  const btn = bar.lastChild;
  btn.onclick = async () => {
    btn.disabled = true;
    try {
      const r = await sudoApi('set_plan', { tz: Intl.DateTimeFormat().resolvedOptions().timeZone, mc_server: mcServer, days: values });
      bar.classList.remove('dirty'); bar.firstChild.textContent = '';
      saved(r.pending ? 'Gemerkt' : 'Zeitplan gespeichert');
      if (r.pending) toast('Der Server ist aus. Der Plan wird übertragen, sobald er wieder an ist.');
    } catch (e) { fail(e); }
    btn.disabled = false;
  };
  view.replaceChildren(...[
    plan.offline || plan.pending ? h('div', { class: 'note' }, plan.offline ? 'Der Server ist aus. Du kannst den Plan trotzdem ändern, er wird beim nächsten Einschalten übertragen. Bis dahin gelten auf dem Server die alten Zeiten.' : 'Dieser Plan ist noch nicht auf dem Server.') : null,
    h('section', { class: 'card' },
      h('div', { class: 'plan-row head' }, h('div', {}, 'Tag'), FIELDS.map(([, label]) => h('div', {}, label))),
      names.map((name, i) => h('div', { class: 'plan-row' }, h('div', { class: 'name' }, name), FIELDS.map(([k, , word]) => chip(i, k, word))))),
    h('div', { class: 'tools' },
      h('button', { onclick: () => { values.slice(1).forEach(v => Object.assign(v, values[0])); paint(); dirty(); } }, 'Montag für alle übernehmen'),
      h('button', { onclick: () => { values.forEach(v => FIELDS.forEach(([k]) => { v[k] = ''; })); paint(); dirty(); } }, 'Alles leeren'),
      h('span', { class: 'grow' }), h('span', {}, 'Minecraft-Server'), select),
    h('div', { style: 'color:var(--mute);line-height:1.6' }, '„–“ bedeutet: nichts tun. Der Plan läuft auf dem Server, die App muss dafür nicht offen sein. Minecraft startet nur, wenn der Server an ist.'),
    plan.offline ? null : wakeClock(),
    bar].filter(Boolean));
  paint();
}

// ---------- Terminal ----------
function closeTerm() {
  if (!term) return;
  resizeObs.disconnect();
  term.dispose();
  term = null;
  termId++;
  invoke('term_stop').catch(() => {});
}
listen('term', e => { if (term && e.payload.id === termId) term.write(new Uint8Array(e.payload.data)); });
listen('term-end', e => { if (term && e.payload === termId) term.write('\r\n\x1b[33mSitzung beendet. Über „Neu verbinden“ startest du eine neue.\x1b[0m\r\n'); });

function termView(view) {
  const host = h('div', {});
  view.append(h('div', { class: 'tools' }, h('span', { class: 'grow', style: 'color:var(--mute)' }, 'Kopieren: Strg+Umschalt+C · Einfügen: Strg+V'),
    h('button', { onclick: drawView }, 'Neu verbinden')), h('div', { class: 'term' }, host));
  term = new Terminal({ fontFamily: 'Mono, Consolas, monospace', fontSize: 13, cursorBlink: false, scrollback: 2000, theme: { background: '#080b10' } });
  fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open(host);
  fit.fit();
  const t = term, id = termId;
  t.attachCustomKeyEventHandler(e => {
    if (e.ctrlKey && e.shiftKey && e.code === 'KeyC') { if (e.type === 'keydown') navigator.clipboard.writeText(t.getSelection()); e.preventDefault(); return false; }
    if (e.ctrlKey && e.code === 'KeyV') return false;
    return true;
  });
  t.onData(data => invoke('term_input', { data }).catch(fail));
  t.onResize(({ cols, rows }) => invoke('term_resize', { cols, rows }).catch(() => {}));
  resizeObs = new ResizeObserver(() => fit.fit());
  resizeObs.observe(host);
  invoke('term_start', { id, cols: t.cols, rows: t.rows }).then(() => t.focus()).catch(fail);
}

// ---------- Dateien ----------
function filesView(view) {
  const path = h('input', { class: 'grow', style: 'flex:1', 'aria-label': 'Pfad' });
  const list = h('section', { class: 'card' }, h('div', { class: 'empty' }, 'Lade …'));
  const join = n => S.dir.replace(/\/$/, '') + '/' + n;
  const load = async dir => {
    try {
      const r = await api('ls', { path: dir });
      S.dir = r.path; path.value = r.path;
      const items = r.items.sort((a, b) => b.dir - a.dir || a.name.localeCompare(b.name));
      list.replaceChildren(...(items.length ? items.map(f => h('div', { class: 'row', style: 'min-height:48px' },
        h('div', { class: 'main' }, f.dir ? h('button', { class: 'link name', onclick: () => load(join(f.name)) }, '📁 ' + f.name) : h('div', { class: 'name', style: 'font-weight:500' }, f.name)),
        h('div', { class: 'use' }, f.dir ? '' : size(f.size)),
        h('div', { class: 'use' }, f.mtime ? new Date(f.mtime * 1000).toLocaleDateString('de-DE') : ''),
        f.dir ? null : h('button', { class: 'ghost', onclick: async () => { try { if (await api('download', { path: join(f.name), name: f.name })) toast('Gespeichert.'); } catch (e) { fail(e); } } }, 'Herunterladen'),
        h('button', { class: 'ghost', onclick: async () => {
          if (!(await dialog(`„${f.name}“ endgültig löschen?`, { ok: 'Löschen', danger: true }))) return;
          try { await api('delete', { path: join(f.name), dir: f.dir && !f.link }); load(S.dir); } catch (e) { fail(e); }
        } }, 'Löschen'))) : [h('div', { class: 'empty' }, 'Dieser Ordner ist leer.')]));
    } catch (e) { path.value = S.dir; fail(e); }
  };
  const upload = async (extra = {}) => {
    try { if (await api('upload', { dir: S.dir, ...extra })) { toast('Hochgeladen.'); load(S.dir); } }
    catch (e) {
      if (e !== 'EXISTS') return fail(e);
      if (await dialog('Die Datei gibt es schon. Überschreiben?', { ok: 'Überschreiben', danger: true })) upload({ retry: 'yes', overwrite: true });
    }
  };
  view.append(h('div', { class: 'tools' },
    h('button', { onclick: () => load(S.dir.replace(/\/[^/]*\/?$/, '') || '/') }, '↑ Zurück'),
    h('form', { style: 'display:flex;flex:1', onsubmit: e => { e.preventDefault(); load(path.value); } }, path),
    h('button', { onclick: async () => {
      const name = await dialog('Name des neuen Ordners', { input: true, ok: 'Anlegen' });
      if (!name) return;
      try { await api('mkdir', { path: join(name) }); load(S.dir); } catch (e) { fail(e); }
    } }, 'Neuer Ordner'),
    h('button', { class: 'primary', onclick: () => upload() }, 'Hochladen')), list);
  load(S.dir);
}

// ---------- Updates ----------
function updatesView(view) {
  view.append(h('div', { class: 'tools' }, h('h2', { class: 'grow', id: 'ucount' }, 'Prüfe …'),
    h('button', { id: 'urefresh', onclick: async e => {
      const b = e.target; b.disabled = true; b.textContent = 'Suche läuft …';
      try { await sudoApi('refresh'); await loadUpdates(); } catch (err) { fail(err); }
      b.disabled = false; b.textContent = 'Nach Updates suchen';
    } }, 'Nach Updates suchen'),
    h('button', { class: 'primary', id: 'uinstall', disabled: true, onclick: async () => {
      if (!(await dialog('Alle Updates jetzt installieren?', { ok: 'Installieren' }))) return;
      try { await sudoApi('upgrade'); S.updating = true; setTimeout(loadUpdates, 1000); } catch (e) { fail(e); }
    } }, 'Alle installieren')), h('div', { id: 'ubody', style: 'display:flex;flex-direction:column;gap:18px;flex:1' }));
  loadUpdates();
}
async function loadUpdates() {
  const me = S;
  try {
    const u = await api('updates');
    const body = document.getElementById('ubody');
    if (S !== me || !body) return;
    me.updating = u.running;
    document.getElementById('ucount').textContent = u.running ? 'Updates werden installiert …' : u.list.length ? `${u.list.length} Updates verfügbar` : 'Keine Updates offen';
    document.getElementById('uinstall').disabled = u.running || !u.list.length;
    const log = u.log ? h('pre', {}, u.log) : null;
    body.replaceChildren(...[
      u.reboot ? h('div', { class: 'note' }, 'Ein Neustart ist nötig, damit alle Updates wirken.') : null,
      u.running || !u.list.length ? null : h('pre', {}, u.list.join('\n')),
      log].filter(Boolean));
    if (log) log.scrollTop = log.scrollHeight;
  } catch (e) { fail(e); }
}

// ---------- Einstellungen ----------
function settingsView(view) {
  const c = S.cfg, st = structuredClone(c.settings);
  const inp = (value, props = {}) => h('input', { value, ...props });
  const host = inp(c.host), port = inp(c.port, { type: 'number' }), mac = inp(c.mac), bc = inp(c.broadcast);
  const interval = h('select', {}, [2, 3, 5, 10, 30].map(n => h('option', { value: n, selected: n === st.interval }, `${n} Sekunden`)));
  const sys = h('input', { type: 'checkbox', checked: st.system_services });
  const colors = h('div', { class: 'tools' });
  const drawColors = () => colors.replaceChildren(...[['#4fd8ab', 'Grün'], ['#6cb6ff', 'Blau'], ['#c4a1ff', 'Violett'], ['#ffb060', 'Orange']].map(([v, n]) =>
    h('button', { type: 'button', class: 'swatch' + (st.accent === v ? ' on' : ''), style: `background:${v}`, 'aria-label': n, title: n, onclick: () => { st.accent = v; drawColors(); } })));
  drawColors();
  const scripts = h('div', { class: 'set' });
  const drawScripts = () => scripts.replaceChildren(...st.scripts.map((s, i) => h('div', { class: 'script' },
    h('input', { value: s.name, placeholder: 'Name', 'aria-label': 'Name', oninput: e => (s.name = e.target.value) }),
    h('input', { value: s.dir, placeholder: 'Ordner, z. B. /home/du/bot', 'aria-label': 'Ordner', oninput: e => (s.dir = e.target.value) }),
    h('input', { value: s.cmd, placeholder: 'Befehl, z. B. python3 bot.py', 'aria-label': 'Befehl', oninput: e => (s.cmd = e.target.value) }),
    h('button', { type: 'button', class: 'ghost', onclick: () => { st.scripts.splice(i, 1); drawScripts(); } }, 'Entfernen'))));
  drawScripts();
  const save = async () => {
    st.interval = Number(interval.value); st.system_services = sys.checked; st.alerts = alerts.checked; st.playit_addr = playit.value.trim();
    st.alert_disk = Math.min(100, Math.max(0, Math.round(Number(aDisk.value)) || 0)); st.alert_temp = Math.min(110, Math.max(0, Math.round(Number(aTemp.value)) || 0)); st.alert_crash = aCrash.checked;
    try {
      await api('save', { settings: st, host: host.value, port: Number(port.value), mac: mac.value, broadcast: bc.value });
      S.cfg = await api('config');
      applyAccent(); S.programs = null; draw(); saved('Einstellungen gespeichert');
    } catch (e) { fail(e); }
  };
  const alerts = h('input', { type: 'checkbox', checked: st.alerts });
  const num = (value, max, label) => inp(value, { type: 'number', min: 0, max, 'aria-label': label });
  const aDisk = num(st.alert_disk, 100, 'Warnen ab Festplatte in Prozent'), aTemp = num(st.alert_temp, 110, 'Warnen ab Temperatur');
  const aCrash = h('input', { type: 'checkbox', checked: st.alert_crash });
  const playit = inp(st.playit_addr, { placeholder: 'z. B. name.joinmc.link' });
  const wolText = h('span', { class: 'grow', style: 'color:var(--mute)' }, 'Prüfe …');
  const wolCheck = () => api('wol_state').then(on => { wolText.textContent = on ? 'Ist auf dem Server eingerichtet.' : 'Noch nicht eingerichtet.'; }, () => { wolText.textContent = 'Server nicht erreichbar.'; });
  wolCheck();
  const oldPw = inp('', { type: 'password' }), newPw = inp('', { type: 'password' }), newPw2 = inp('', { type: 'password' });
  const bar = h('div', { class: 'savebar' }, h('span', { class: 'grow' }, 'Alles gespeichert'), h('button', { class: 'primary', onclick: save }, 'Einstellungen speichern'));
  const dirty = () => { bar.classList.add('dirty'); bar.firstChild.textContent = 'Änderungen noch nicht gespeichert!'; };
  const big = h('select', { onchange: e => { e.stopPropagation(); setBig(big.value); } },
    [['auto', 'Automatisch (spacedesk, Touch …)'], ['on', 'Immer groß'], ['off', 'Nie']].map(([v, n]) => h('option', { value: v, selected: v === bigMode }, n)));
  const changes = h('div', { class: 'changes', oninput: e => { if (e.target !== big) dirty(); }, onclick: e => { if (e.target.closest('.swatch, .script button, .addscript')) dirty(); } },
    h('section', { class: 'card set' }, h('h2', {}, 'Verbindung'),
      h('div', { class: 'grid2' }, h('label', {}, 'IP-Adresse', host), h('label', {}, 'SSH-Port', port), h('label', {}, 'MAC-Adresse (Wake-on-LAN)', mac), h('label', {}, 'Broadcast-Adresse', bc))),
    h('section', { class: 'card set' }, h('h2', {}, 'Anzeige'),
      h('label', {}, 'Große Bedienung (gilt sofort)' + (screenName ? ` · erkannt: ${screenName}` : ''), big),
      h('label', {}, 'Abfrage alle (länger = sparsamer)', interval), h('label', {}, 'Akzentfarbe'), colors,
      h('label', { class: 'check' }, sys, 'Auch Ubuntu-Systemdienste anzeigen'),
      h('label', { class: 'check' }, alerts, 'Windows-Warnungen anzeigen'),
      h('div', { class: 'grid2' }, h('label', {}, 'Festplatte ab … % (0 = aus)', aDisk), h('label', {}, 'Temperatur ab … °C (0 = aus)', aTemp)),
      h('label', { class: 'check' }, aCrash, 'Melden, wenn ein Programm stoppt'),
      h('label', {}, 'playit.gg-Adresse (leer = automatisch suchen)', playit)),
    h('section', { class: 'card set' }, h('h2', {}, 'Wecken per Netzwerk'),
      h('div', { class: 'tools' }, wolText, h('button', { type: 'button', onclick: async () => { try { await sudoApi('wol_setup'); toast('Eingerichtet.'); wolCheck(); } catch (e) { fail(e); } } }, 'Einrichten'))),
    h('section', { class: 'card set' }, h('h2', {}, 'Eigene Skripte'), scripts,
      h('div', {}, h('button', { type: 'button', class: 'addscript', onclick: () => { st.scripts.push({ name: '', dir: '', cmd: '' }); drawScripts(); } }, 'Skript hinzufügen'))),
    );
  const tabs = h('div', { class: 'tools' });
  const pages = h('div', { class: 'changes' });
  const NAMES = ['Verbindung', 'Anzeige', 'Skripte', 'App'];
  const show = n => {
    S.setTab = n;
    tabs.replaceChildren(...NAMES.map((t, i) => h('button', { class: 'chip' + (i === n ? ' on' : ''), onclick: () => show(i) }, t)));
    [...changes.children, ...pages.children].forEach(el => { el.hidden = Number(el.dataset.tab) !== n; });
    bar.hidden = n === 3;
  };
  // Reihenfolge: Verbindung, Anzeige, Wecken, Skripte
  [...changes.children].forEach((el, i) => { el.dataset.tab = [0, 1, 0, 2][i]; });
  view.append(tabs, changes, bar, pages);
  pages.append(
    h('section', { class: 'card set' }, h('h2', {}, 'App-Passwort ändern'),
      h('div', { class: 'grid2' }, h('label', {}, 'Altes Passwort', oldPw), h('span'), h('label', {}, 'Neues Passwort', newPw), h('label', {}, 'Wiederholen', newPw2)),
      h('div', {}, h('button', { onclick: async () => {
        if (newPw.value !== newPw2.value) return fail('Die neuen Passwörter stimmen nicht überein');
        try { await api('password', { old: oldPw.value, new: newPw.value }); oldPw.value = newPw.value = newPw2.value = ''; saved('Passwort geändert'); } catch (e) { fail(e); }
      } }, 'Passwort ändern'))),
    h('section', { class: 'card set' }, h('h2', {}, 'App-Update'),
      h('div', { style: 'color:var(--mute)' }, 'Wähle die neue Server-Dashboard-Setup.zip. Die App schließt sich und startet die Installation.'),
      h('div', {}, h('button', { onclick: async () => { try { await invoke('update_app'); } catch (e) { fail(e); } } }, 'Installationsdatei wählen'))),
    h('section', { class: 'card set' }, h('h2', {}, 'Zurücksetzen'),
      h('div', {}, h('button', { class: 'danger', onclick: async () => {
        const r = await dialog('App zurücksetzen? Alle gespeicherten Daten auf diesem PC werden gelöscht.', { ok: 'Zurücksetzen', danger: true, check: 'Auch den Schlüssel vom Server entfernen (muss eingeschaltet sein)' });
        if (!r) return;
        try { await sudoApi('reset', { remove_key: r.check }); boot(); } catch (e) { fail(e); }
      } }, 'App zurücksetzen'))));
  [...pages.children].forEach(el => { el.dataset.tab = 3; });
  show(S.setTab || 0);
}

boot().catch(fail);
