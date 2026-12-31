{
const $ = id => document.getElementById(id);
const esc = s => String(s).replace(/[&<>"']/g, c => '&#' + c.charCodeAt(0) + ';');
const ICONS = {
  pan: 'M3 10h12v3a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5zM15 11h7M7 3v3M11 3v3',
  car: 'M3 16v-4l3-6h11l4 6v4zM3 12h18M7 16v3M17 16v3',
  rain: 'M7 14a4 4 0 1 1 1-8 5 5 0 0 1 9 2 3 3 0 0 1 0 6zM8 18l-1 3M13 18l-1 3M18 18l-1 3',
  bolt: 'M13 2 5 14h6l-1 8 9-13h-6z',
  disc: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4z',
  moon: 'M20 14A8 8 0 0 1 10 4a8 8 0 1 0 10 10z',
  heart: 'M12 20 4 12a5 5 0 0 1 8-6 5 5 0 0 1 8 6z',
  cup: 'M4 8h13v6a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5zM17 10h2a2 2 0 0 1 0 5h-2M8 2v3M12 2v3'
};
const COLORS = ['#e4506a', '#f0a35e', '#8fa6e0', '#bcc76b', '#d9b48a'];
const ic = (n, c) => `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"${c ? ` style="--c:${c}"` : ''}><path d="${ICONS[n]}"/></svg>`;

const T = [['Kettle’s On','Marla Finch'],['Flour Everywhere','The Late Breakfast'],['Second Cup','Marla Finch'],['Toast, Again','Oskar Vale'],
 ['Exit 41','Low Beams'],['Petrol Station Flowers','June Harrow'],['Nobody on the Ring Road','Low Beams'],['Wipers','Tin Harbour'],
 ['Gutters','Tin Harbour'],['Window Seat','Oskar Vale'],['Four Days of This','June Harrow'],['Damp Socks','The Late Breakfast'],
 ['One More Set','BRICKS'],['Leg Day Is a Myth','BRICKS'],['Locker 19','Vera Volt'],['Slow Fade, 1974','Dale Corrigan Trio'],['Side Two','Dale Corrigan Trio'],['Mister Lonely Shoes','Pearl & the Porters']
].map(([t, a], i) => ({ t, a, i, saved: i % 4 !== 3 }));
const lists = [
  { n: 'Sunday kitchen', ic: 'pan', s: [0,1,2,3], tune: [0,4,7,9,12,9,7,4], bpm: 210, w: 'triangle' },
  { n: 'Night drive', ic: 'car', s: [4,5,6,7], tune: [-12,0,-5,0,-12,3,-5,7], bpm: 250, w: 'sawtooth' },
  { n: 'Rain on the roof', ic: 'rain', s: [8,9,10,11], tune: [12,null,7,null,3,null,8,10], bpm: 170, w: 'sine' },
  { n: 'Gym, sadly', ic: 'bolt', s: [12,13,14], tune: [-12,-12,0,-12,-9,-12,-2,0], bpm: 320, w: 'square' },
  { n: 'Dad’s records', ic: 'disc', s: [15,16,17], tune: [0,3,5,6,7,null,10,7], bpm: 225, w: 'triangle' }
].map((l, i) => ({ ...l, c: COLORS[i] }));

/* sound: a tiny looped synth, only ever started by a click */
let ctx, timer;
const stop = () => { clearInterval(timer); timer = 0; };
const start = (l, shift = 0) => {
  stop();
  try { ctx ??= new AudioContext(); ctx.resume(); } catch { return; }
  let i = 0;
  const step = () => {
    const n = l.tune[i++ % l.tune.length];
    if (n == null) return;
    const o = ctx.createOscillator(), g = ctx.createGain(), f = ctx.createBiquadFilter(), t = ctx.currentTime;
    o.type = l.w; o.frequency.value = 261.6 * 2 ** ((n + shift) / 12); f.type = 'lowpass'; f.frequency.value = 1100;
    g.gain.setValueAtTime(0, t); g.gain.linearRampToValueAtTime(.09, t + .02); g.gain.exponentialRampToValueAtTime(.0008, t + .55);
    o.connect(f).connect(g).connect(ctx.destination); o.start(t); o.stop(t + .6);
  };
  step(); timer = setInterval(step, 60000 / l.bpm);
};

/* shelf */
const counts = [42, 27, 35, 18, 51], discs = [11, 8, 10, 8, 13], tall = [250, 215, 240, 205, 262];
$('shelf').innerHTML = lists.map((l, k) => {
  const h = tall[k], alt = COLORS[(k + 1) % 5];
  let d = '';
  for (let i = 0; i < discs[k]; i++) {
    const y = h - 20 - i * 14, c = i % 4 === 2 ? alt : l.c, top = i === discs[k] - 1;
    d += `<g class="d" style="animation-delay:${i * .07}s"><path d="M26 ${y}v5a64 13 0 0 0 128 0v-5" fill="${c}" style="filter:brightness(.62)"/><ellipse cx="90" cy="${y}" rx="64" ry="13" fill="${c}"/>${top ? `<ellipse cx="90" cy="${y}" rx="44" ry="8.500" fill="none" stroke="#0003"/><ellipse cx="90" cy="${y}" rx="21" ry="4.500" fill="#f3e3cc"/><ellipse cx="90" cy="${y}" rx="3" ry="1" fill="#2a1618"/>` : ''}</g>`;
  }
  const body = `M38 48h104c22 12 28 26 28 46v${h - 118}q0 24-24 24H34q-24 0-24-24V94c0-20 6-34 28-46z`, ly = h - 92;
  return `<button class="jar" data-k="${k}" aria-pressed="false" aria-label="Play the ${esc(l.n)} jar"><svg viewBox="0 0 180 ${h + 2}">
  <path d="${body}" fill="#ffe9dc" fill-opacity=".09"/>${d}
  <path d="${body}" fill="#ffe9dc" fill-opacity=".05" stroke="#ffe9dc" stroke-opacity=".5" stroke-width="2.500"/>
  <path d="M18 96v${h - 130}" stroke="#fff" stroke-opacity=".5" stroke-width="6" stroke-linecap="round"/>
  <rect x="24" y="${ly}" width="132" height="58" rx="3" fill="#f3e3cc"/><text x="90" y="${ly + 27}"${l.n.length > 13 ? ' textLength="118" lengthAdjust="spacingAndGlyphs"' : ''}>${esc(l.n)}</text><text class="n" x="90" y="${ly + 46}">${counts[k]} songs</text>
  <g class="lid"><rect x="32" y="18" width="116" height="29" rx="5" fill="${alt}"/><path d="M32 37h116v5a5 5 0 0 1-5 5H37a5 5 0 0 1-5-5z" fill="#0003"/><path d="M40 25h70" stroke="#fff6" stroke-width="3" stroke-linecap="round"/></g></svg></button>`;
}).join('');
const jars = [...document.querySelectorAll('.jar')];
const closeJars = () => jars.forEach(j => { j.classList.remove('on'); j.setAttribute('aria-pressed', false); });
$('shelf').onclick = e => {
  const j = e.target.closest('.jar'); if (!j) return;
  const was = j.classList.contains('on');
  closeJars(); setPlaying(false);
  if (!was) { j.classList.add('on'); j.setAttribute('aria-pressed', true); start(lists[j.dataset.k]); }
};

/* app demo */
let cur = 0, song = T[0], songList = lists[0], playing = false, pos = 24;
const PLAY = '<svg viewBox="0 0 20 20"><path d="M5 2l13 8-13 8z"/></svg>', PAUSE = '<svg viewBox="0 0 20 20"><path d="M4 3h4v14H4zM12 3h4v14h-4z"/></svg>';
const DOWN = '<svg viewBox="0 0 20 20"><path d="M10 3v10M6 9l4 4 4-4M4 17h12"/></svg>', OK = '<svg viewBox="0 0 20 20"><path d="m4 10 4 4 8-9"/></svg>';
const busy = new Set();
const drawLists = () => { $('lists').innerHTML = lists.map((l, i) => `<li><button data-i="${i}" aria-current="${i === cur}">${ic(l.ic, l.c)}<span>${esc(l.n || 'Untitled')}</span></button></li>`).join(''); };
const drawTracks = () => {
  const q = $('q').value.trim().toLowerCase(), l = lists[cur];
  const s = q ? T.filter(x => (x.t + ' ' + x.a).toLowerCase().includes(q)) : l.s.map(i => T[i]);
  $('tracks').innerHTML = s.map(x => `<li class="${x === song ? 'on' : ''}"><button class="t" data-i="${x.i}"><b>${esc(x.t)}</b><span>${esc(x.a)}</span></button>${q && !l.s.includes(x.i) ? `<button class="add" data-i="${x.i}">Add</button>` : ''}<button class="sv ${x.saved ? 'ok' : ''} ${busy.has(x.i) ? 'dl' : ''}" data-i="${x.i}" aria-label="${x.saved ? 'Saved. Remove' : 'Save'} ${esc(x.t)}">${x.saved ? OK : DOWN}</button></li>`).join('')
    || `<li class="empty">${q ? 'Nothing here by that name. Try “wipers” or “Marla”.' : 'Empty so far. Search for a song and press Add.'}</li>`;
  const left = l.s.filter(i => !T[i].saved).length, n = l.s.length;
  $('meta').textContent = `${n} ${n === 1 ? 'song' : 'songs'}${n ? left ? `, ${n - left} saved offline` : ', all saved offline' : ''}`;
  $('saveall').textContent = 'Save all'; $('saveall').hidden = !left;
};
const drawHead = () => { const l = lists[cur]; $('name').value = l.n; $('icon').style.setProperty('--c', l.c); $('icon').innerHTML = ic(l.ic); };
const drawPlayer = () => { $('nt').textContent = song.t; $('na').textContent = song.a; $('play').innerHTML = playing ? PAUSE : PLAY; $('play').setAttribute('aria-label', playing ? 'Pause' : 'Play'); $('pg').style.width = pos + '%'; };
const all = () => { drawLists(); drawHead(); drawTracks(); drawPlayer(); };
function setPlaying(p) { playing = p; stop(); if (p) { closeJars(); start(songList, [0, 5, -3, 2][song.i % 4]); } drawPlayer(); }
const playSong = (x, l) => { song = x; songList = l; pos = 0; setPlaying(true); drawTracks(); };
const next = () => { const s = songList.s; if (s.length) playSong(T[s[(s.indexOf(song.i) + 1) % s.length]], songList); };
const save = x => { if (busy.has(x.i)) return; busy.add(x.i); drawTracks(); setTimeout(() => { busy.delete(x.i); x.saved = true; drawTracks(); }, 900 + x.i * 40); };
$('lists').onclick = e => { const b = e.target.closest('button'); if (!b) return; cur = +b.dataset.i; $('q').value = ''; $('icons').hidden = true; $('icon').setAttribute('aria-expanded', false); all(); $('lists').querySelector('[aria-current=true]').focus(); };
$('new').onclick = () => { const b = lists[lists.length % 5]; lists.push({ ...b, n: 'New playlist', ic: 'heart', s: [], c: COLORS[lists.length % 5] }); cur = lists.length - 1; $('q').value = ''; all(); $('name').focus({ preventScroll: true }); $('name').select(); };
$('name').oninput = e => { lists[cur].n = e.target.value; drawLists(); };
$('name').onkeydown = e => { if (e.key === 'Enter') e.target.blur(); };
$('q').oninput = drawTracks;
$('icons').innerHTML = Object.keys(ICONS).map(k => `<button data-k="${k}" aria-label="${k} icon">${ic(k)}</button>`).join('');
$('icon').onclick = () => { const h = $('icons').hidden = !$('icons').hidden; $('icon').setAttribute('aria-expanded', !h); };
$('icons').onclick = e => { const b = e.target.closest('button'); if (!b) return; lists[cur].ic = b.dataset.k; $('icons').hidden = true; $('icon').setAttribute('aria-expanded', false); drawLists(); drawHead(); $('icon').focus(); };
$('tracks').onclick = e => {
  const b = e.target.closest('button'); if (!b) return; const x = T[b.dataset.i];
  if (b.classList.contains('t')) playSong(x, lists[cur].s.includes(x.i) ? lists[cur] : lists.find(l => l.s.includes(x.i)));
  else if (b.classList.contains('add')) { lists[cur].s.push(x.i); drawTracks(); }
  else if (x.saved) { x.saved = false; drawTracks(); } else save(x);
};
$('saveall').onclick = () => lists[cur].s.filter(i => !T[i].saved).forEach(i => save(T[i]));
$('play').onclick = () => setPlaying(!playing);
$('next').onclick = next;
$('cozy').onclick = () => { const on = $('app').classList.toggle('cozy'); $('cozy').setAttribute('aria-pressed', on); };
setInterval(() => { if (!playing) return; pos += .6; if (pos >= 100) next(); else $('pg').style.width = pos + '%'; }, 200);
document.addEventListener('visibilitychange', () => { if (document.hidden && timer) { closeJars(); setPlaying(false); } });
all();

/* suggestions */
const C = [['Second Cup','Marla Finch',.9,.3,.2],['Wipers','Tin Harbour',.5,.9,.4],['Side Two','Dale Corrigan Trio',.2,.5,1],['Exit 41','Low Beams',.65,.6,.1]];
const rank = () => {
  const w = [1, 2, 3].map(i => +$('w' + i).value);
  const r = C.map(c => ({ c, v: w.map((x, i) => x * c[i + 2]) })).map(o => ({ ...o, s: o.v[0] + o.v[1] + o.v[2] })).sort((a, b) => b.s - a.s);
  const why = ['favourite artist', 'right time of day', 'not heard lately'];
  $('whyt').textContent = r[0].c[0];
  $('picks').innerHTML = r.map(o => `<li>${esc(o.c[0])}<span>${o.s ? why[o.v.indexOf(Math.max(...o.v))] : 'no reason at all'}</span></li>`).join('');
};
['w1', 'w2', 'w3'].forEach(i => $(i).oninput = rank); rank();

/* theme editor */
const KEYS = ['ground', 'panel', 'text', 'accent', 'corner'];
const TH = { Cherry: ['#211416', '#2f1c1f', '#f8eadb', '#e4506a', '8px'], Newsprint: ['#e9e4d8', '#f7f3ea', '#1d1c1a', '#c8321f', '0px'], Pond: ['#0f2624', '#173633', '#e2f0dc', '#f2c14e', '18px'], Bubblegum: ['#4a1233', '#651a47', '#ffe3ef', '#ff8fb8', '28px'] };
const css = v => `:root {\n${KEYS.map((k, i) => `  --${k}: ${v[i]};`).join('\n')}\n}`;
const apply = () => {
  const bad = [];
  KEYS.forEach(k => {
    const m = $('css').value.match(new RegExp('--' + k + '\\s*:\\s*([^;}\\n]+)')), v = m?.[1].trim();
    const ok = v && CSS.supports(k === 'corner' ? 'border-radius' : 'color', v);
    if (!ok) return bad.push('--' + k);
    [$('app'), $('mini')].forEach(e => e.style.setProperty('--' + k, v));
  });
  $('app').classList.add('themed');
  $('cssmsg').textContent = bad.length ? `Can’t read ${bad.join(' or ')} yet, so the last value stays.` : 'Try changing --accent to tomato.';
};
const pick = n => { document.querySelectorAll('#themes button').forEach(b => b.setAttribute('aria-pressed', b.textContent === n)); $('css').value = css(TH[n]); apply(); };
$('themes').innerHTML = Object.keys(TH).map(n => `<button>${n}</button>`).join('');
$('themes').onclick = e => { if (e.target.tagName !== 'BUTTON') return; pick(e.target.textContent); if (e.target.textContent === 'Cherry') reset(); };
$('css').oninput = apply;
const reset = () => { KEYS.forEach(k => $('app').style.removeProperty('--' + k)); $('app').classList.remove('themed'); };
pick('Cherry'); reset();

/* downloads: follows the newest GitHub release once config.js names a repo */
const ua = navigator.userAgent, mine = /Windows/.test(ua) ? 'Windows' : /Android|iPhone|iPad/.test(ua) ? '' : /Mac/.test(ua) ? 'macOS' : /Linux/.test(ua) ? 'Linux' : '';
const OS = [['Windows', 'Windows 10 and 11', /\.(msi|exe)$/i], ['macOS', 'Apple silicon and Intel', /\.dmg$/i], ['Linux', 'AppImage, runs on most distributions', /\.AppImage$/i]];
const drawOS = (files = []) => {
  $('os').innerHTML = OS.map(([n, d, re]) => { const f = files.find(x => re.test(x.name)); return `<li><strong>${n}</strong><span>${d}${n === mine ? ' <b class="me">(you’re on this one)</b>' : ''}</span>${f ? `<a class="btn" href="${esc(f.browser_download_url)}">Download, ${Math.max(1, Math.round(f.size / 1e6))} MB</a>` : '<span class="no">Not out yet</span>'}</li>`; }).join('');
};
drawOS();
const repo = window.SONGJAR?.repo;
if (!repo) { $('heroBtn').textContent = 'Try it in your browser'; $('heroBtn').href = '#try'; $('heroNote').textContent = 'Coming to Windows, macOS and Linux'; }
else {
  document.querySelectorAll('[data-repo]').forEach(a => { a.href = 'https://github.com/' + repo; a.hidden = false; });
  fetch(`https://api.github.com/repos/${repo}/releases/latest`).then(r => { if (r.status === 404) return null; if (!r.ok) throw r; return r.json(); }).then(r => {
    if (!r) return;
    drawOS(r.assets); $('relnote').textContent = `Version ${r.tag_name.replace(/^v/, '')}, released ${new Date(r.published_at).toLocaleDateString('en', { day: 'numeric', month: 'long', year: 'numeric' })}.`;
  }).catch(() => { $('relnote').innerHTML = `Couldn’t reach GitHub to find the newest version. <a href="https://github.com/${esc(repo)}/releases">See all releases</a> instead.`; });
}
}
