'use strict';
{
const { invoke, convertFileSrc } = window.__TAURI__.core;
const listen = window.__TAURI__.event.listen;
const dialog = window.__TAURI__.dialog;
const $ = id => document.getElementById(id);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => '&#' + c.charCodeAt(0) + ';');
const mmss = s => { s = Math.max(0, Math.floor(s || 0)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const count = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;

const ICONS = {
  disc: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4z', heart: 'M12 20 4 12a5 5 0 0 1 8-6 5 5 0 0 1 8 6z',
  pan: 'M3 10h12v3a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5zM15 11h7M7 3v3M11 3v3', car: 'M3 16v-4l3-6h11l4 6v4zM3 12h18M7 16v3M17 16v3',
  rain: 'M7 14a4 4 0 1 1 1-8 5 5 0 0 1 9 2 3 3 0 0 1 0 6zM8 18l-1 3M13 18l-1 3M18 18l-1 3', bolt: 'M13 2 5 14h6l-1 8 9-13h-6z',
  moon: 'M20 14A8 8 0 0 1 10 4a8 8 0 1 0 10 10z', sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.500 1.500M17.500 17.500 19 19M5 19l1.500-1.500M17.500 6.500 19 5',
  cup: 'M4 8h13v6a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5zM17 10h2a2 2 0 0 1 0 5h-2M8 2v3M12 2v3', star: 'm12 3 2.700 5.800 6.300.8-4.600 4.400 1.200 6.300L12 17.200l-5.600 3.100L7.600 14 3 9.600l6.300-.8z',
  leaf: 'M5 19C4 10 10 4 20 4c0 10-6 16-15 15zM5 19l8-8', book: 'M12 6c-2-2-5-2-8-2v14c3 0 6 0 8 2 2-2 5-2 8-2V4c-3 0-6 0-8 2zM12 6v14',
  knobs: 'M4 7h9M17 7h3M15 5v4M4 17h3M11 17h9M9 15v4',
  game: 'M7 8h10a5 5 0 0 1 5 5 4 4 0 0 1-7 3H9a4 4 0 0 1-7-3 5 5 0 0 1 5-5zM7 11v4M5 13h4M16 12v.1M18 14v.1', wave: 'M3 12h2l2-6 4 14 4-16 3 10 1-2h2'
};
const COLORS = ['#e4506a', '#f0a35e', '#8fa6e0', '#bcc76b', '#d9b48a'];
const THEMES = { Cherry: ['#211416', '#2f1c1f', '#f8eadb', '#e4506a', '8px'], Newsprint: ['#e9e4d8', '#f7f3ea', '#1d1c1a', '#c8321f', '0px'], Pond: ['#0f2624', '#173633', '#e2f0dc', '#f2c14e', '18px'], Bubblegum: ['#4a1233', '#651a47', '#ffe3ef', '#ff8fb8', '22px'] };
const COZY = ['#2b1a14', '#3d261b', '#fbe6c8', '#f0a35e', '16px'];
const VARS = ['ground', 'panel', 'text', 'accent', 'corner'];
const svg = d => `<svg viewBox="0 0 20 20" aria-hidden="true"><path d="${d}"/></svg>`;
const G = { play: svg('M5 2l13 8-13 8z'), pause: svg('M4 3h4v14H4zM12 3h4v14h-4z'), wait: svg('M10 3a7 7 0 1 0 7 7'), next: svg('M5 4l7 6-7 6zM15 4v12'), prev: svg('M15 4l-7 6 7 6zM5 4v12'),
  shuffle: svg('M2 5h3l8 10h5M2 15h3l2.500-3M10.500 8 13 5h5M16 3l2 2-2 2M16 13l2 2-2 2'), repeat: svg('M4 9V7a2 2 0 0 1 2-2h11M14 2l3 3-3 3M16 11v2a2 2 0 0 1-2 2H3M6 18l-3-3 3-3'),
  save: svg('M10 3v10M6 9l4 4 4-4M4 17h12'), ok: svg('m4 10 4 4 8-9'), bad: svg('M10 4v8M10 16v.1'), more: svg('M4 10v.1M10 10v.1M16 10v.1') };
const icon = (n, c) => String(n).startsWith('data:image/') ? `<img class="pic" src="${esc(n)}" alt="">` : `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"${c ? ` style="--c:${esc(c)}"` : ''}><path d="${ICONS[n] || ICONS.disc}"/></svg>`;

/* state */
let S, songs = new Map(), jobs = new Map(), view = { kind: 'home' }, picks = [], mods = [];
let queue = [], qi = -1, from = null, now = { id: 0, playing: false, pos: 0 }, waiting = 0, shuffle = false, repeat = 0, seeking = false;
let found = [], token = 0;
const ext = { pages: [], buttons: [], sources: [], on: { play: [], pause: [], finish: [] } };
const list = id => S.playlists.find(l => l.id === id);

const toast = t => { const e = $('toast'); e.textContent = t; e.classList.add('up'); clearTimeout(toast.t); toast.t = setTimeout(() => e.classList.remove('up'), 3600); };
const call = async (cmd, args) => { try { return await invoke(cmd, args); } catch (e) { toast(String(e)); throw e; } };
const set = patch => { Object.assign(S.settings, patch); return call('settings_set', { patch }); };
const fire = (ev, s) => ext.on[ev].forEach(f => { try { f(s); } catch (e) { console.error(e); } });
const pub = s => s && ({ id: s.id, title: s.title, artist: s.artist, album: s.album, secs: s.secs, saved: !!s.path });

/* look */
const applyTheme = () => {
  const s = S.settings, t = s.theme === 'Mine' ? s.colors : THEMES[s.theme] || THEMES.Cherry;
  const v = s.cozy && s.theme === 'Cherry' ? COZY : s.cozy ? [...t.slice(0, 4), `max(16px, ${t[4]})`] : t;
  $('theme').textContent = `:root{${VARS.map((k, i) => `--${k}:${String(v[i]).replace(/[;{}<]/g, '')}`).join(';')}}`;
  document.documentElement.classList.toggle('cozy', s.cozy);
  $('cozy').setAttribute('aria-pressed', s.cozy);
};
const fill = r => r.style.setProperty('--v', `${(r.value - r.min) / (r.max - r.min || 1) * 100}%`);

/* song rows */
const cover = s => s.id && s.path ? convertFileSrc(String(s.id), 'cover') : s.cover;
const art = s => { const u = cover(s); return u ? `<img src="${esc(u)}"${u !== s.cover && s.cover ? ` data-else="${esc(s.cover)}"` : ''} alt="" loading="lazy" draggable="false">` : ''; };
const stateOf = s => s.path ? 'saved' : jobs.get(s.id)?.state || '';
const svLabel = { saved: 'Saved on this computer', saving: 'Saving', waiting: 'Waiting to be saved', failed: 'Saving failed. Try again', '': 'Save to this computer' };
const svInner = st => st === 'saved' ? G.ok : st === 'failed' ? G.bad : G.save;
/* songs that were only listened to have an id, but aren't yours until you add them */
const kept = () => [...songs.values()].filter(s => s.kept);
const row = (s, i, extra) => `<li data-i="${i}" ${s.id ? `data-id="${s.id}"${s.kept ? ' draggable="true"' : ''}` : ''} class="${s.id && s.id === now.id ? 'on' : ''}">
  <button class="art" data-a="play" aria-label="Play ${esc(s.title)}">${art(s)}</button><b title="${esc(s.title)}">${esc(s.title)}</b><span title="${esc(extra ?? s.artist)}">${esc(extra ?? s.artist)}</span><span class="len">${s.secs ? mmss(s.secs) : ''}</span>
  ${s.kept ? `<button class="ib sv ${stateOf(s)}" data-a="save" title="${svLabel[stateOf(s)]}" aria-label="${svLabel[stateOf(s)]}">${svInner(stateOf(s))}</button><button class="ib" data-a="menu" aria-label="More for ${esc(s.title)}">${G.more}</button>` : `<i></i><button class="ib" data-a="add" title="Add" aria-label="Add ${esc(s.title)}">${svg('M10 4v12M4 10h12')}</button>`}</li>`;
const rows = (l, why, first = 0) => `<ol class="tracks">${l.map((s, i) => row(s, first + i, why?.[i])).join('')}</ol>`;
const markRows = () => document.querySelectorAll('.tracks li[data-id]').forEach(li => {
  const s = songs.get(+li.dataset.id); if (!s) return;
  li.classList.toggle('on', s.id === now.id);
  const b = li.querySelector('.sv'), st = stateOf(s); if (!b) return;
  if (!b.classList.contains(st || 'none')) { b.className = 'ib sv ' + st; b.innerHTML = svInner(st); b.title = svLabel[st]; b.setAttribute('aria-label', svLabel[st]); }
});

/* sidebar */
const PAGES = [['home', 'Home', 'cup'], ['songs', 'All songs', 'disc'], ['settings', 'Settings', 'knobs']];
const drawSide = () => {
  $('nav').innerHTML = PAGES.map(([k, n, i]) => `<button data-k="${k}" ${view.kind === k ? 'aria-current="page"' : ''}>${icon(i)}<span>${n}</span></button>`).join('')
    + ext.pages.map((p, i) => `<button data-k="page" data-i="${i}" ${view.kind === 'page' && view.i === i ? 'aria-current="page"' : ''}>${icon('star')}<span>${esc(p.name)}</span></button>`).join('');
  $('lists').innerHTML = S.playlists.map(l => `<button data-id="${l.id}" ${view.kind === 'list' && view.id === l.id ? 'aria-current="page"' : ''}>${icon(l.icon, l.color)}<span>${esc(l.name || 'Untitled')}</span></button>`).join('');
};
const go = v => { view = v; if (v.kind !== 'search') $('q').value = ''; draw(); $('view').scrollTop = 0; };

/* pages */
let shown = [];
const scene = '<div class="scene" aria-hidden="true"><div class="window"><b></b></div><div class="lamp"></div></div>';
const jar = (l, k) => {
  const n = l.songs.length, discs = Math.min(12, Math.ceil(n / 3)), h = 236, alt = COLORS[(k + 1) % 5];
  let d = '';
  for (let i = 0; i < discs; i++) {
    const y = h - 20 - i * 13, c = i % 4 === 2 ? alt : esc(l.color), top = i === discs - 1;
    d += `<g class="d" style="animation-delay:${i * .07}s"><path d="M26 ${y}v5a64 13 0 0 0 128 0v-5" fill="${c}" style="filter:brightness(.62)"/><ellipse cx="90" cy="${y}" rx="64" ry="13" fill="${c}"/>${top ? `<ellipse cx="90" cy="${y}" rx="21" ry="4.500" fill="#f3e3cc"/>` : ''}</g>`;
  }
  const body = `M38 48h104c22 12 28 26 28 46v${h - 118}q0 24-24 24H34q-24 0-24-24V94c0-20 6-34 28-46z`, name = l.name || 'Untitled', short = name.length > 16 ? name.slice(0, 15) + '…' : name;
  return `<button class="jar ${from === l.id ? 'on' : ''} ${now.playing ? 'going' : ''}" data-id="${l.id}" aria-label="Open ${esc(name)}, ${count(n, 'song')}"><svg viewBox="0 0 180 ${h + 2}"><path d="${body}" fill="${'var(--text)'}" fill-opacity=".09"/>${d}
  <path d="${body}" fill="none" stroke="var(--text)" stroke-opacity=".5" stroke-width="2.500"/><rect x="24" y="${h - 92}" width="132" height="58" rx="3" fill="#f3e3cc"/>
  <text x="90" y="${h - 65}"${short.length > 12 ? ' textLength="118" lengthAdjust="spacingAndGlyphs"' : ''}>${esc(short)}</text><text class="n" x="90" y="${h - 46}">${count(n, 'song')}</text>
  <g class="lid"><rect x="32" y="18" width="116" height="29" rx="5" fill="${alt}"/><path d="M32 37h116v5a5 5 0 0 1-5 5H37a5 5 0 0 1-5-5z" fill="#0003"/></g></svg></button>`;
};
const SLIDERS = ['You play this artist a lot', 'It suits the time of day', 'You haven’t heard it lately'];
/* new songs similar to what you play. null means they haven't been looked for yet */
let finds = null, findsAt = 0, looking = false, round = 0;
const look = async again => {
  if (looking) return; looking = true;
  const skip = again && finds ? finds.map(f => f.key) : [];
  if (again) { round++; drawFinds(); }
  try { finds = await invoke('discover', { round, skip }); } catch (e) { console.error(e); finds ??= []; if (again) toast('Couldn’t look for new songs. Are you online?'); }
  looking = false; findsAt = Date.now(); if (view.kind === 'home') drawHome();
};
const canFind = () => S.settings.discover && S.settings.sources.includes('spotdl');
const drawFinds = () => {
  const e = $('finds'); if (!e) return;
  const l = (canFind() && finds || []).map(f => known(f) || f); shown = [...shown.slice(0, e.dataset.first), ...l];
  e.innerHTML = l.length ? `<div class="sec"><h2>New to you</h2><small>Similar to what you play, found through YouTube Music</small><button class="b" data-a="finds" ${looking ? 'disabled' : ''}>${looking ? 'Looking…' : 'Find others'}</button></div>${rows(l, finds.map(f => f.why), +e.dataset.first)}`
    : looking && +e.dataset.first ? '<div class="sec"><h2>New to you</h2></div><p class="empty">Looking for new songs…</p>' : '';
};
const drawHome = async () => {
  if (canFind() && Date.now() - findsAt > 3 * 3600e3) look();
  try { picks = await invoke('suggest'); } catch { picks = []; }
  if (view.kind !== 'home') return;
  shown = picks.map(p => songs.get(p.song)).filter(Boolean);
  const why = picks.filter(p => songs.has(p.song)).map(p => p.why);
  const some = shown.length || (canFind() && finds?.length);
  if ($('picks') && shown.length) { $('picks').innerHTML = rows(shown, why); $('finds').dataset.first = shown.length; return drawFinds(); }
  $('view').innerHTML = scene + (S.playlists.length ? `<div class="shelf">${S.playlists.map(jar).join('')}</div>` : '')
    + (shown.length ? `<div class="sec"><h2>Picked for you</h2><small>Worked out on this computer</small></div><div id="picks">${rows(shown, why)}</div>
      <details class="tune"><summary>Change how songs are picked</summary>${SLIDERS.map((t, i) => `<label>${t}<input type="range" data-w="${i}" min="0" max="10" value="${S.settings.weights[i]}"></label>`).join('')}</details>` : '')
    + `<div id="finds" data-first="${shown.length}"></div>`
    + (some ? '' : `<div class="sec"><h1>Nothing in the jar yet</h1></div><p class="empty">Search for a song at the top, or add a folder of music you already have.</p><div class="acts"><button class="b main" data-a="search">Search for a song</button><button class="b" data-a="folder">Add a folder</button></div>`);
  drawFinds();
  $('view').querySelectorAll('[type=range]').forEach(fill);
};
const drawList = () => {
  const l = list(view.id); if (!l) return go({ kind: 'home' });
  shown = l.songs.map(i => songs.get(i)).filter(Boolean);
  const left = shown.filter(s => !s.path).length, n = shown.length, mins = Math.round(shown.reduce((a, s) => a + s.secs, 0) / 60);
  const meta = `${count(n, 'song')}${mins ? `, ${mins} min` : ''}${n ? left ? `, ${n - left} saved offline` : ', all saved offline' : ''}`;
  $('view').innerHTML = `${scene}<div class="title"><button id="icon" style="--c:${esc(l.color)}" aria-label="Change icon and colour" aria-expanded="${!!view.icons}">${l.icon.startsWith('data:image/') ? `<img src="${esc(l.icon)}" alt="">` : icon(l.icon)}</button>
    <div><input id="name" value="${esc(l.name)}" maxlength="60" aria-label="Playlist name" spellcheck="false"><p class="meta">${meta}</p></div>
    <div class="acts">${n ? '<button class="b main" data-a="playall">Play</button>' : ''}${left ? '<button class="b" data-a="saveall">Save all</button>' : ''}<button class="b" data-a="dellist">Delete</button></div></div>
    <div id="icons" ${view.icons ? '' : 'hidden'}>${Object.keys(ICONS).filter(k => k !== 'knobs').map(k => `<button class="k" data-icon="${k}" aria-label="${k} icon">${icon(k)}</button>`).join('')}<button class="b" data-a="picture">Use a picture</button><input type="color" id="color" value="${esc(l.color)}" aria-label="Colour"></div>
    ${n ? rows(shown) : '<p class="empty">This one is empty. Search for a song and press the plus next to it, or drag songs here from All songs.</p>'}`;
};
const drawSongs = () => {
  shown = kept().sort((a, b) => b.added - a.added || b.id - a.id);
  const left = shown.filter(s => !s.path).length;
  $('view').innerHTML = `${scene}<div class="title"><div><h1>All songs</h1><p class="meta">${count(shown.length, 'song')}${left ? `, ${shown.length - left} saved offline` : shown.length ? ', all saved offline' : ''}</p></div><div class="acts">${shown.length ? '<button class="b main" data-a="playall">Play</button>' : ''}${left ? '<button class="b" data-a="saveall">Save all</button>' : ''}<button class="b" data-a="folder">Add a folder</button></div></div>${shown.length ? rows(shown) : '<p class="empty">Songs you add show up here.</p>'}`;
};

/* search: your own songs first, then each source as its answer arrives */
const sourceList = () => [...S.sources.filter(s => S.settings.sources.includes(s.id)).map(s => ({ name: s.name, run: q => invoke('search', { source: s.id, query: q }) })), ...ext.sources];
/* longer than this is usually a mix or a loop. Your own songs are always shown */
const LONGEST = 600;
const SPOTIFY = /^(https?:\/\/)?open\.spotify\.com\/|^spotify:/i;
const search = async () => {
  const q = $('q').value.trim(), t = ++token;
  if (!q) { if (view.kind === 'search') go({ kind: 'home' }); return; }
  if (SPOTIFY.test(q)) return go({ kind: 'copy', link: q });
  const words = q.toLowerCase().split(/\s+/);
  const mine = kept().filter(s => { const x = `${s.title} ${s.artist} ${s.album}`.toLowerCase(); return words.every(w => x.includes(w)); }).slice(0, 8);
  found = [{ name: 'Your songs', hits: mine }, ...sourceList().map(s => ({ name: s.name, run: s.run, hits: null }))];
  view = { kind: 'search' }; draw(); $('view').scrollTop = 0;
  found.slice(1).forEach(async f => {
    try { f.hits = (await f.run(q)).filter(h => !(h.secs > LONGEST)); } catch (e) { f.hits = []; f.error = String(e?.message || e); }
    if (t !== token || view.kind !== 'search') return;
    drawSearch();
  });
};
const known = h => h.id ? h : [...songs.values()].find(x => x.source === h.source && x.key === h.key);
const asHit = h => ({ source: h.source, key: h.key, title: h.title, artist: h.artist || '', album: h.album || '', secs: Math.round(h.secs) || 0, cover: h.cover || '' });
/* finds out where a song can be heard before it's clicked, so it starts sooner */
const asked = new Map(), HOUR = 3e6;
const ready = h => { const k = `${h.source}:${h.key}`; if (!h.key || h.path || h.source === 'file' || Date.now() - (asked.get(k) || 0) < HOUR) return; asked.set(k, Date.now()); return invoke('prepare', { hit: asHit(h) })
  // if it didn't work, it isn't tried again for a minute
  .then(ok => ok, () => false).then(ok => { if (!ok) asked.set(k, Date.now() - HOUR + 6e4); return ok; }); };
/* The songs on screen get ready, three at a time. Scrolling past songs doesn't load them: it waits for a
   pause, and what has left the screen by then is no longer wanted. */
let wanted = [], workers = 0, fails = 0, calm = 0;
const work = async () => { workers++; while (wanted.length) {
  // nothing works: YouTube refuses or the internet is gone, so leave it alone for ten minutes
  if (await ready(wanted.shift()) === false) { if (++fails >= 4) { fails = 0; calm = Date.now() + 6e5; wanted = []; } } else fails = 0;
} workers--; };
const onScreen = () => {
  const box = $('view').getBoundingClientRect(), on = li => { const r = li.getBoundingClientRect(); return r.bottom > box.top && r.top < box.bottom; };
  wanted = document.hidden || Date.now() < calm ? [] : [...document.querySelectorAll('#view .tracks li')].filter(on).map(songOf).filter(Boolean);
  while (workers < 3 && wanted.length) work();
};
const glance = () => { clearTimeout(glance.t); glance.t = setTimeout(onScreen, 300); };
const drawSearch = () => {
  shown = found.flatMap(f => f.hits || []).map(s => known(s) || s);
  let i = 0;
  $('view').innerHTML = found.filter((f, k) => k || f.hits.length).map(f => `<div class="sec"><h2>${esc(f.name)}</h2></div>${f.hits ? f.hits.length ? `<ol class="tracks">${f.hits.map(s => row(known(s) || s, i++)).join('')}</ol>` : `<p class="empty">${f.error ? `This didn’t work: ${esc(f.error)}` : 'Nothing found here.'}</p>` : '<p class="empty">Looking…</p>'}`).join('');
};

/* settings */
const sw = (on, attrs, text = '') => `<button class="switch" aria-pressed="${!!on}" ${attrs}><i></i>${text}</button>`;
const upText = { unset: 'This copy isn’t connected to a GitHub project yet, so it can’t look for updates.', current: 'You have the newest version.', checking: 'Looking for a new version…', offline: 'You’re offline, so it didn’t look for a new version.', loading: 'Downloading a new version…' };
const blendSays = n => +n ? `The next song fades in over the last ${count(+n, 'second')}` : 'Off. The next song starts right when the last one ends';
const drawSettings = () => {
  const s = S.settings, u = S.update;
  $('view').innerHTML = `<div class="set"><h1>Settings</h1>
  <section><h2>Music</h2>
    <div class="line"><div>Music folder<small>${esc(s.music_dir)}</small></div><button class="b" data-a="show" data-v="music">Open</button><button class="b" data-a="musicdir">Change</button></div>
    <div class="line"><div>Save every song I add<small>So it plays without internet</small></div>${sw(s.save_all, 'data-s="save_all" aria-label="Save every song I add"')}</div>
    <div class="line"><div>Find new songs for me<small>Shows them on Home, and keeps the music going when your songs run out. To do that, it tells YouTube Music which songs you want more of</small></div>${sw(s.discover, 'data-s="discover" aria-label="Find new songs for me"')}</div>
    <div class="line"><div>Blend songs into each other<small id="blendsays">${blendSays(s.crossfade)}</small></div><input type="range" id="blend" style="width:150px;flex:none" min="0" max="12" value="${s.crossfade}" aria-label="Seconds songs blend into each other"></div>
    <div class="line"><div>Music I already have<small>Adds the songs in a folder. The files stay where they are</small></div><button class="b" data-a="folder">Add a folder</button></div></section>
  <section><h2>Where songs come from</h2>${S.sources.filter(x => x.id !== 'link').map(x => `<div class="line"><div>${esc(x.name)}<small>${esc(x.about)}</small></div>${sw(s.sources.includes(x.id), `data-src="${x.id}" aria-label="${esc(x.name)}"`)}</div>`).join('')}
    ${ext.sources.map(x => `<div class="line"><div>${esc(x.name)}<small>Added by a mod</small></div></div>`).join('')}
    <small>Only save music you have the right to download. Saving from YouTube goes against YouTube’s terms.</small></section>
  <section><h2>Look</h2><div class="themes">${[...Object.keys(THEMES), 'Mine'].map(n => { const t = THEMES[n] || s.colors; return `<button data-theme-name="${n}" aria-pressed="${s.theme === n}"><i style="background:${esc(t[0])};--a:${esc(t[3])}"></i><span>${n}</span></button>`; }).join('')}</div>
    ${s.theme === 'Mine' ? `<div class="mine">${['Background', 'Panels', 'Text', 'Accent'].map((n, i) => `<label><input type="color" data-c="${i}" value="${esc(s.colors[i])}">${n}</label>`).join('')}<label>Corners <input type="range" data-c="4" min="0" max="28" value="${parseInt(s.colors[4]) || 0}" style="width:110px"></label></div>` : ''}
    <div class="line"><div>Cozy mode<small>Lamp on, snow outside</small></div>${sw(s.cozy, 'data-s="cozy" aria-label="Cozy mode"')}</div></section>
  <section><h2>Mods</h2>${mods.map(m => `<div class="line"><div>${esc(m.name)} <small>${m.error ? esc(m.error) : esc([m.about, m.version && 'version ' + m.version, m.author && 'by ' + m.author].filter(Boolean).join(', '))}</small></div>${m.error ? '' : sw(s.mods.includes(m.id), `data-mod="${esc(m.id)}" aria-label="${esc(m.name)}"`)}</div>`).join('') || '<p class="meta">No mods yet.</p>'}
    <div class="line"><div>Make a mod<small>Creates a folder with a theme, a page, a button and a source to start from</small></div><input class="txt" id="modname" placeholder="Name of your mod" maxlength="40" aria-label="Name of your mod"><button class="b" data-a="newmod">Create</button></div>
    <div class="line"><div>Reload mods when their files change<small>For while you’re making one</small></div>${sw(s.reload_mods, 'data-s="reload_mods" aria-label="Reload mods when their files change"')}</div>
    <div class="line"><small>Mods can do anything Songjar can. Only switch on ones you trust.</small><button class="b" data-a="show" data-v="mods">Open mods folder</button></div></section>
  <section><h2>Listening history</h2><div class="line"><div>Used to pick songs for you<small>One text file on this computer. The file is never sent anywhere</small></div><button class="b" data-a="show" data-v="data">Show it</button><button class="b" data-a="forget">Delete it</button></div></section>
  <section><h2>Updates</h2><div class="line"><div>Songjar ${esc(S.version)}<small>${u.state === 'ready' ? `Version ${esc(u.version)} is downloaded. It installs when you close Songjar.` : u.state === 'failed' ? `Couldn’t check: ${esc(u.error)}` : upText[u.state]}</small></div>${u.state === 'ready' ? '<button class="b main" data-a="update">Restart now</button>' : u.state === 'unset' ? '' : '<button class="b" data-a="check">Check now</button>'}</div>
    <div class="line"><div>Update by itself<small>Looks for a new version each time Songjar opens, and skips it when you’re offline</small></div>${sw(s.auto_update, 'data-s="auto_update" aria-label="Update by itself"')}</div></section></div>`;
  $('view').querySelectorAll('[type=range]').forEach(fill);
};
const drawPage = () => {
  const p = ext.pages[view.i]; if (!p) return go({ kind: 'home' });
  $('view').innerHTML = `<div class="sec"><h1>${esc(p.name)}</h1></div><div class="modpage"></div>`;
  try { p.draw($('view').querySelector('.modpage')); } catch (e) { toast(`${p.name}: ${e.message}`); }
};
const draw = () => { drawSide(); ({ home: () => { $('view').innerHTML = ''; return drawHome(); }, list: drawList, songs: drawSongs, search: drawSearch, settings: drawSettings, page: drawPage, copy: drawCopy })[view.kind](); };
/* after a change: redraws without losing the place on the page */
const refresh = () => { const y = $('view').scrollTop; if (view.kind === 'home') { drawSide(); $('view').innerHTML = ''; drawHome().then(() => $('view').scrollTop = y); } else { draw(); $('view').scrollTop = y; } };

/* playback */
const cur = () => songs.get(waiting || now.id);
const drawNow = () => {
  const s = cur(), busy = !!waiting;
  document.body.classList.toggle('quiet', !s); $('keep').hidden = !s || s.kept;
  $('play').innerHTML = busy ? G.wait : now.playing ? G.pause : G.play; $('play').classList.toggle('wait', busy);
  $('play').setAttribute('aria-label', now.playing ? 'Pause' : 'Play');
  const key = s ? `${s.id}|${s.path}|${busy}` : '';
  if ($('np').dataset.key !== key) { $('np').dataset.key = key; $('np').innerHTML = s ? `<span class="art" style="flex:none">${art(s).replace('<img', '<img style="width:100%;height:100%;object-fit:cover"')}</span><div><strong>${esc(s.title)}</strong><span>${busy ? 'Starting…' : esc(s.artist)}</span></div>` : ''; }
  if (!seeking) { $('seek').max = s?.secs || 1; $('seek').value = busy ? 0 : now.pos; $('t0').textContent = mmss(busy ? 0 : now.pos); }
  $('t1').textContent = mmss(s?.secs); $('seek').disabled = !s || busy; fill($('seek'));
  document.querySelectorAll('.jar').forEach(j => { j.classList.toggle('on', from === +j.dataset.id); j.classList.toggle('going', now.playing); });
  document.title = s ? `${s.title} · Songjar` : 'Songjar';
};
let turn = 0;
const start = async id => {
  const s = songs.get(id), t = ++turn; if (!s) return;
  cued = 0; waiting = id; now = { id: 0, playing: false, pos: 0 }; drawNow(); markRows();
  let ok = false; try { ok = await call('play', { id }); } catch { /* call() has shown why */ }
  // something else was clicked in the meantime
  if (t !== turn) return;
  waiting = 0;
  if (ok) { now = { id, playing: true, pos: 0 }; fire('play', pub(s)); ahead(); }
  drawNow(); markRows();
};
/* What comes after this song. It gets ready as soon as this one starts, and shortly before the end
   the player is given it, so it can blend the two by itself. */
const COMING = 75;
let cued = 0, more = null, spare = null;
const after = () => repeat === 2 ? now.id : queue[qi + 1] ?? (repeat === 1 ? queue[0] : 0);
const cueNext = left => { const id = after() || 0; if (id === cued) return; cued = id; invoke('cue', { id, left }).catch(e => {
  console.error(e); if (cued !== id) return;
  // YouTube doesn't give out this song at all, so the one after it is next
  if (!repeat && queue[qi + 1] === id && /wouldn’t play it/.test(e)) { queue.splice(qi + 1, 1); cued = 0; ahead(); }
  else setTimeout(() => { if (cued === id) cued = 0; }, 8000);
}); };
const ahead = async () => { if (!repeat && queue.length - qi <= 2) await extend(); const n = songs.get(after()), n2 = !repeat && songs.get(queue[qi + 2]); if (n) await ready(n); if (n2) ready(n2); };
/* The queue runs out: similar songs you don't know yet follow. If there are none, the other search results do. */
const extend = () => {
  const q = queue, seed = songs.get(q[qi]); if (more?.q === q) return more.p;
  const p = (async () => {
    let l = []; if (seed && canFind()) try { l = await invoke('similar', { id: seed.id, skip: q }); } catch (e) { console.error(e); }
    if (q !== queue) return;
    l.forEach(s => { if (!songs.has(s.id)) songs.set(s.id, s); });
    q.push(...(l.length ? l.map(s => s.id) : spare?.q === q ? spare.ids : []).filter(i => !q.includes(i))); if (!l.length) spare = null;
  })().finally(() => { if (more?.q === q) more = null; });
  more = { q, p }; return p;
};
const radio = s => { toast('Similar songs follow'); return playFrom([s.id], 0); };
const halt = () => { turn++; cued = 0; waiting = 0; from = null; now = { id: 0, playing: false, pos: 0 }; invoke('control', { what: 'stop' }); drawNow(); markRows(); };
const playFrom = (ids, i, src = null) => {
  from = src; queue = [...ids]; qi = i;
  if (shuffle) { const [f] = queue.splice(i, 1); mix(queue); queue.unshift(f); qi = 0; }
  leave(); return start(queue[qi]);
};
const mix = a => { for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [a[i], a[j]] = [a[j], a[i]]; } };
/* more than half counts as heard, a few seconds counts as nothing, in between is a skip */
const leave = () => { const s = songs.get(now.id); if (!s || now.pos < 3) return; const heard = now.pos > (s.secs || 1) / 2; invoke('log', { id: s.id, what: heard ? 'finish' : 'skip' }); if (heard) fire('finish', pub(s)); now.pos = 0; };
const step = async d => {
  if (!queue.length) return;
  if (d < 0 && now.pos > 4) { now.pos = 0; return call('control', { what: 'seek', value: 0 }); }
  leave(); let i = qi + d;
  if (i >= queue.length && repeat !== 1) {
    const t = ++turn, q = queue; waiting = now.id; now = { id: 0, playing: false, pos: 0 }; drawNow(); await extend();
    if (t !== turn || q !== queue) return;
    waiting = 0; if (i >= queue.length) return halt();
  }
  if (i >= queue.length) i = 0;
  qi = Math.max(0, i); return start(queue[qi]);
};
const toggle = () => {
  if (waiting) return halt();
  if (now.broken) return start(now.id);
  if (!now.id) { const ids = shown.filter(s => s.id).map(s => s.id); if (ids.length) playFrom(ids, 0, view.kind === 'list' ? view.id : null); return; }
  if (now.playing) fire('pause', pub(cur()));
  call('control', { what: now.playing ? 'pause' : 'play' });
};
listen('player', ({ payload: p }) => {
  if (p.switched && !waiting) {
    // the player went on by itself
    const old = songs.get(now.id); if (old) { invoke('log', { id: old.id, what: 'finish' }); fire('finish', pub(old)); }
    if (repeat !== 2) { const i = qi + 1 < queue.length ? qi + 1 : 0; qi = queue[i] === p.id ? i : Math.max(0, queue.indexOf(p.id)); }
    now = { id: p.id, playing: p.playing, pos: p.pos }; cued = 0; seeking = false;
    fire('play', pub(songs.get(p.id))); drawNow(); markRows(); return ahead();
  }
  if (p.id !== now.id && p.id !== waiting) return;
  if (p.error) { toast(p.error); turn++; now = { id: p.id, playing: false, pos: p.id === now.id ? now.pos : 0, broken: true }; waiting = 0; return drawNow(); }
  if (p.id !== now.id) return;
  if (p.ended) {
    const s = songs.get(p.id); if (s) { invoke('log', { id: s.id, what: 'finish' }); fire('finish', pub(s)); }
    now.pos = 0; if (repeat === 2) return start(p.id); return step(1);
  }
  const was = now.playing; now = { id: p.id, playing: p.playing, pos: p.pos };
  drawNow(); if (was !== now.playing) markRows();
  if (p.playing && p.total && p.total - p.pos < COMING) cueNext(p.total - p.pos);
});
listen('job', async ({ payload: j }) => {
  const s = songs.get(j.id);
  // the first message can come before the song itself does
  if (!s) { if (j.state !== 'saved') jobs.set(j.id, j); return; }
  if (j.state === 'saved') {
    jobs.delete(j.id); s.path = 'yes'; if (j.secs) s.secs = j.secs;
    if (view.kind === 'list' || view.kind === 'songs') { clearTimeout(refresh.t); refresh.t = setTimeout(() => { if (!document.activeElement?.matches('#name')) refresh(); }, 250); }
  } else {
    jobs.set(j.id, j);
    if (j.state === 'failed') toast(`${s.title}: ${j.error}`);
  }
  markRows();
});
const drawTools = () => {
  const t = S.tools, e = $('tools'), u = S.update; e.hidden = t.state === 'ready' && u.state !== 'loading';
  if (u.state === 'loading') { e.textContent = `Updating to ${u.version}${u.total ? `, ${Math.round(u.done / u.total * 100)}%` : ''}`; return; }
  if (t.state === 'working') e.textContent = t.total ? `First start: getting ${t.what}, ${Math.round(t.done / 1e6)} of ${Math.round(t.total / 1e6)} MB` : t.done ? `First start: getting ${t.what}` : 'Getting ready…';
  if (t.state === 'failed') e.innerHTML = `<span title="${esc(t.error)}">Couldn’t finish setting up. Saved songs still play.</span><button data-a="retry">Try again</button>`;
};
listen('tools', ({ payload }) => { S.tools = payload; drawTools(); });
listen('update', ({ payload }) => { S.update = payload; drawTools(); if (payload.state === 'ready') toast(`Version ${payload.version} installs when you close Songjar`); if (view.kind === 'settings' && payload.state !== 'loading') refresh(); });

/* adding and changing */
const addSong = async hit => { const s = await call('song_add', { hit: asHit(hit) }), old = songs.get(s.id); songs.set(s.id, old ? Object.assign(old, s) : s); drawNow(); return songs.get(s.id); };
const setList = (l, ids) => { l.songs = ids; return call('playlist_set', { id: l.id, songs: ids }); };
const addTo = async (l, s) => { if (l.songs.includes(s.id)) return toast(`Already in ${l.name}`); await setList(l, [...l.songs, s.id]); toast(`Added to ${l.name}`); };
const newList = async (first) => {
  const color = COLORS[S.playlists.length % 5], icon = Object.keys(ICONS)[S.playlists.length % 10];
  const id = await call('playlist_new', { name: 'New playlist', icon, color });
  const l = { id, name: 'New playlist', icon, color, songs: [] }; S.playlists.push(l);
  if (first) await setList(l, [first.id]);
  go({ kind: 'list', id }); $('name').focus(); $('name').select();
};
const editList = (l, p) => { Object.assign(l, p); drawSide(); return call('playlist_edit', { id: l.id, ...p }); };
/* Copying a Spotify playlist. It goes on while you do something else; deleting the new playlist stops it. */
let copying = null;
const drawCopy = () => {
  const c = copying, busy = c && !c.over;
  $('view').innerHTML = `<div class="set"><h1>Copy from Spotify</h1>
  <section><p class="meta">Paste the link to a public playlist or album. In Spotify: Share, then Copy link.</p>
    <div class="line"><input class="txt" id="copylink" style="flex:1" value="${esc(view.link || '')}" placeholder="https://open.spotify.com/playlist/…" aria-label="Spotify link" spellcheck="false" ${busy ? 'disabled' : ''}><button class="b main" data-a="copylink" ${busy ? 'disabled' : ''}>Copy playlist</button></div>
    <small>Songjar reads the song names from Spotify’s public player page and finds the songs on YouTube Music. ${S.settings.save_all ? 'They’re saved to this computer one after another.' : 'They aren’t saved to this computer, because “Save every song I add” is off.'}</small></section>
  <section><div class="line"><div>Longer than 100 songs, or private?<small>Spotify only shows the first 100 songs without a login. Websites like Exportify can turn your playlist into a CSV file with all of them</small></div><button class="b" data-a="copyfile" ${busy ? 'disabled' : ''}>Choose a CSV file</button></div></section>
  <section id="copysays" role="status"></section></div>`;
  copySays();
};
const copySays = () => {
  const e = $('copysays'), c = copying; if (!e) return;
  e.hidden = !c; if (!c) return;
  if (!c.total) { e.innerHTML = '<p class="meta">Reading the playlist…</p>'; return; }
  e.innerHTML = `<div class="line"><div><b>${esc(c.name)}</b><small>${c.over ? `${c.stopped ? `Stopped: ${esc(c.stopped)}. ` : 'Done. '}${c.got} of ${count(c.total, 'song')} copied` : `Finding songs: ${c.done} of ${c.total}. About ${count(Math.ceil((c.total - c.done) * 1.4 / 60), 'minute')} left`}</small></div>${c.over && c.next.length ? '<button class="b main" data-a="copygo">Continue</button>' : ''}${list(c.id) ? '<button class="b" data-a="copyopen">Open playlist</button>' : ''}</div>
    ${c.cut ? '<p class="meta">Spotify only showed the first 100 songs. If there are more, use a CSV file.</p>' : ''}
    ${c.missing.length ? `<h2 style="margin-top:18px">Not found</h2>${c.missing.map((w, i) => `<div class="line"><div>${esc(w.title)}<small>${esc(w.artist)}</small></div><button class="b" data-a="copysearch" data-n="${i}">Search</button></div>`).join('')}` : ''}`;
};
const copyList = async from => {
  if (copying && !copying.over) return;
  const c = copying = { done: 0, got: 0, total: 0, missing: [] }; if (view.kind === 'copy') { view.link = from.link; drawCopy(); }
  let l; try { l = await call('copy_read', from); } catch { copying = null; if (view.kind === 'copy') drawCopy(); return; }
  const color = COLORS[S.playlists.length % 5], icon = Object.keys(ICONS)[S.playlists.length % 10], name = (l.name || 'From Spotify').slice(0, 60);
  Object.assign(c, { name, total: l.songs.length, cut: l.cut, ids: [], next: l.songs.map((w, i) => [w, i]), id: await call('playlist_new', { name, icon, color }) });
  S.playlists.push({ id: c.id, name, icon, color, songs: [] }); drawSide(); return copyOn();
};
/* One song at a time with a pause in between: YouTube Music shuts the door on anyone who asks too fast.
   If it does, the rest waits for the Continue button. */
const copyOn = async () => {
  const c = copying; c.over = false; c.stopped = null; if (view.kind === 'copy') drawCopy();
  const show = async () => { const p = list(c.id); if (!p) return; await setList(p, [...new Set([...c.ids.filter(Boolean), ...p.songs])]); if (view.kind === 'list' && view.id === c.id && document.activeElement?.id !== 'name') refresh(); };
  while (c.next.length) {
    const [w, i] = c.next[0], pause = new Promise(r => setTimeout(r, 1200));
    try {
      const h = await invoke('copy_find', { song: w });
      if (!list(c.id)) { c.stopped = 'the playlist was deleted'; c.next = []; break; }
      if (h) { c.ids[i] = (await addSong(h)).id; c.got++; } else c.missing.push(w);
    } catch (e) { c.stopped = String(e); break; }
    c.next.shift(); c.done++; if (c.done % 5 === 0) await show(); copySays(); if (c.next.length) await pause;
  }
  await show(); c.over = true; if (view.kind === 'copy') drawCopy();
  toast(c.stopped ? `Copying stopped: ${c.stopped}` : `Copied ${c.got} of ${count(c.total, 'song')} into ${c.name}`);
};
const addFolder = async () => {
  const folder = await dialog.open({ directory: true, title: 'Choose a folder with music' }); if (!folder) return;
  toast('Adding songs…'); const n = await call('import', { folder }); await reload(); refresh(); toast(n ? `Added ${count(n, 'song')}` : 'There are no songs in that folder');
};
const reload = async () => { const d = await invoke('load'); S = { ...S, ...d }; songs = new Map(d.songs.map(s => [s.id, s])); jobs = new Map([...[...jobs].filter(([, j]) => j.state === 'failed'), ...d.jobs.map(j => [j.id, j])]); };
/* asks for a second click instead of opening a dialog */
const sure = (b, text) => { if (b.dataset.sure) return true; b.dataset.sure = 1; const old = b.textContent; b.textContent = text; setTimeout(() => { delete b.dataset.sure; b.textContent = old; }, 3000); return false; };

/* menus */
const closeMenu = () => { $('menu').hidden = true; };
const openMenu = (x, y, items) => {
  const m = $('menu'); m.innerHTML = ''; m.hidden = false;
  for (const it of items) {
    if (!it) { m.append(document.createElement('hr')); continue; }
    const e = document.createElement(it.run ? 'button' : 'p'); if (it.run) e.setAttribute('role', 'menuitem');
    if (it.icon) e.innerHTML = it.icon; e.append(it.text);
    if (it.run) e.onclick = async () => { closeMenu(); try { await it.run(); } catch (err) { console.error(err); } };
    m.append(e);
  }
  const r = m.getBoundingClientRect(); m.style.left = Math.max(8, Math.min(x, innerWidth - r.width - 8)) + 'px'; m.style.top = Math.max(8, Math.min(y, innerHeight - r.height - 8)) + 'px';
  m.querySelector('button')?.focus();
};
const listItems = get => [...S.playlists.map(l => ({ text: l.name || 'Untitled', icon: icon(l.icon, l.color), run: async () => { await addTo(l, await get()); if (view.kind !== 'search' || true) refreshAfterAdd(); } })), { text: 'New playlist', run: async () => newList(await get()) }];
const refreshAfterAdd = () => { if (view.kind === 'search') drawSearch(); else if (view.kind === 'list') refresh(); else if (view.kind === 'home') drawHome(); };
const addMenu = (s, x, y) => openMenu(x, y, [{ text: 'Add to' }, ...listItems(() => addSong(s)), { text: 'All songs only', run: async () => { await addSong(s); refreshAfterAdd(); toast('Added'); } }, ...(canFind() ? [null, { text: 'Play similar songs', run: async () => { if (!s.id) { const [n] = await call('songs_hear', { hits: [asHit(s)] }); if (!songs.has(n.id)) songs.set(n.id, n); s = n; } return radio(songs.get(s.id)); } }] : [])]);
const songMenu = (s, x, y) => openMenu(x, y, [
  { text: 'Play next', run: () => { if (!queue.length) return playFrom([s.id], 0); queue.splice(qi + 1, 0, s.id); ready(s); toast('Plays next'); } },
  canFind() && { text: 'Play similar songs', run: () => radio(s) },
  view.kind === 'list' && { text: 'Take out of this playlist', run: async () => { const l = list(view.id); await setList(l, l.songs.filter(i => i !== s.id)); refresh(); } },
  s.path ? s.source !== 'file' && { text: 'Delete the saved file', run: async () => { if (now.id === s.id) halt(); await call('song_unsave', { id: s.id }); s.path = null; refresh(); } } : { text: 'Save to this computer', run: () => call('save', { ids: [s.id], now: false }) },
  { text: s.source === 'file' ? 'Remove from Songjar (keeps the file)' : 'Remove from Songjar', run: async () => {
    if (now.id === s.id || waiting === s.id) halt();
    await call('song_remove', { id: s.id }); songs.delete(s.id); jobs.delete(s.id); queue = queue.filter((i, k) => { if (i !== s.id) return true; if (k < qi) qi--; return false; }); S.playlists.forEach(l => l.songs = l.songs.filter(i => i !== s.id)); drawNow(); refresh(); } },
  ...(ext.buttons.length ? [null, ...ext.buttons.map(b => ({ text: b.label, run: () => b.run(pub(s)) }))] : []),
  null, { text: 'Add to' }, ...listItems(() => s)
].filter(x => x !== false));

/* events */
$('nav').onclick = e => { const b = e.target.closest('button'); if (b) { go({ kind: b.dataset.k, i: +b.dataset.i }); if (b.dataset.k === 'settings') loadMods().then(() => view.kind === 'settings' && refresh()); } };
$('lists').onclick = e => { const b = e.target.closest('button'); if (b) go({ kind: 'list', id: +b.dataset.id }); };
$('new').onclick = () => newList();
$('copy').onclick = () => go({ kind: 'copy' });
$('by').onclick = () => call('show', { what: 'discord' });
$('keep').onclick = () => { const s = cur(), q = $('keep').getBoundingClientRect(); if (s) addMenu(s, q.left, q.top - 60); };
const win = window.__TAURI__.window.getCurrentWindow();
$('w-min').onclick = () => win.minimize(); $('w-max').onclick = () => win.toggleMaximize(); $('w-close').onclick = () => win.close();
const drawMax = async () => { const m = await win.isMaximized(); $('w-max').setAttribute('aria-label', m ? 'Restore' : 'Maximise'); $('w-max').firstElementChild.innerHTML = m ? '<rect x="1.500" y="3.500" width="7" height="7" rx="1.300"/><path d="M4 1.500h5a1.500 1.500 0 0 1 1.500 1.500v5"/>' : '<rect x="2" y="2" width="8" height="8" rx="1.500"/>'; };
win.onResized(() => { clearTimeout(drawMax.t); drawMax.t = setTimeout(drawMax, 80); }); drawMax();
$('cozy').onclick = () => { set({ cozy: !S.settings.cozy }); applyTheme(); if (view.kind === 'settings') refresh(); };
$('q').addEventListener('focus', () => invoke('warm').catch(() => {}));
let typing; $('q').oninput = () => { clearTimeout(typing); typing = setTimeout(search, 300); };
$('q').onkeydown = e => { if (e.key === 'Enter') { clearTimeout(typing); search(); } if (e.key === 'Escape') { $('q').value = ''; search(); } };
$('play').onclick = toggle; $('next').onclick = () => step(1); $('prev').onclick = () => step(-1);
$('shuffle').onclick = () => { shuffle = !shuffle; $('shuffle').setAttribute('aria-pressed', shuffle); if (shuffle && queue.length) { const rest = queue.splice(qi + 1); mix(rest); queue.push(...rest); } };
$('repeat').onclick = () => { repeat = (repeat + 1) % 3; $('repeat').setAttribute('aria-pressed', !!repeat); $('repeat').classList.toggle('one', repeat === 2); $('repeat').setAttribute('aria-label', ['Repeat', 'Repeat: all', 'Repeat: this song'][repeat]); };
$('seek').oninput = () => { seeking = true; $('t0').textContent = mmss($('seek').value); fill($('seek')); };
$('seek').onchange = () => { seeking = false; now.pos = +$('seek').value; call('control', { what: 'seek', value: now.pos }); };
let volT; $('vol').oninput = () => { const v = +$('vol').value; fill($('vol')); invoke('control', { what: 'volume', value: v }); clearTimeout(volT); volT = setTimeout(() => set({ volume: v }), 400); };

const V = $('view');
const songOf = li => li.dataset.id ? songs.get(+li.dataset.id) : shown[+li.dataset.i];
const rowOf = e => { const li = e.target.closest('.tracks li'); return li && { li, s: songOf(li) }; };
const playRow = async ({ li, s }) => {
  const search = view.kind === 'search';
  if (search || li.closest('#finds')) {
    const from = [...li.parentNode.children].map(x => shown[+x.dataset.i]), i = from.indexOf(shown[+li.dataset.i]), fresh = from.filter(x => !x.id);
    if (fresh.length) (await call('songs_hear', { hits: fresh.map(asHit) })).forEach(n => { if (!songs.has(n.id)) songs.set(n.id, n); });
    const ids = from.map(x => known(x)?.id);
    if (V.contains(li)) { shown = shown.map(x => known(x) || x); document.querySelectorAll('.tracks li').forEach(x => { const k = shown[+x.dataset.i]; if (k?.id) x.dataset.id = k.id; }); }
    if (!search || !canFind()) return playFrom(ids, i);
    // similar songs follow a search result, instead of ten more versions of the same thing
    const p = playFrom(shuffle ? [ids[i]] : ids.slice(0, i + 1), shuffle ? 0 : i); spare = { q: queue, ids: ids.slice(i + 1) }; return p;
  }
  const ids = shown.map(x => x.id); return playFrom(ids, ids.indexOf(s.id), view.kind === 'list' ? view.id : null);
};
const acts = {
  play: (b, r) => playRow(r),
  menu: (b, r) => { const q = b.getBoundingClientRect(); songMenu(r.s, q.left - 180, q.bottom); },
  add: (b, r) => { const q = b.getBoundingClientRect(); addMenu(r.s, q.left - 180, q.bottom); },
  save: (b, r) => { if (!r.s.path) call('save', { ids: [r.s.id], now: false }); else toast('Saved on this computer'); },
  playall: () => shown.length && playFrom(shown.map(s => s.id), 0, view.kind === 'list' ? view.id : null),
  saveall: () => call('save', { ids: shown.filter(s => !s.path).map(s => s.id), now: false }),
  dellist: async b => { if (!sure(b, 'Delete playlist?')) return; const id = view.id; await call('playlist_delete', { id }); S.playlists = S.playlists.filter(l => l.id !== id); go({ kind: 'home' }); toast('Playlist deleted. Its songs are still in All songs'); },
  picture: () => { const f = document.createElement('input'); f.type = 'file'; f.accept = 'image/*'; f.onchange = async () => { try { const im = await createImageBitmap(f.files[0]), c = document.createElement('canvas'), k = Math.min(im.width, im.height); c.width = c.height = 256; c.getContext('2d').drawImage(im, (im.width - k) / 2, (im.height - k) / 2, k, k, 0, 0, 256, 256); await editList(list(view.id), { icon: c.toDataURL('image/webp', .86) }); refresh(); } catch { toast('That picture can’t be opened'); } }; f.click(); },
  search: () => $('q').focus(), folder: addFolder,
  show: b => call('show', { what: b.dataset.v }),
  musicdir: async () => { const d = await dialog.open({ directory: true, title: 'Where should new songs be saved?' }); if (d) { await set({ music_dir: d }); refresh(); toast('New songs go there. Saved ones stay where they are'); } },
  newmod: async () => { const id = await call('mod_new', { name: $('modname').value }); await loadMods(); refresh(); call('show', { what: 'mods' }); toast(`Created the folder ${id}`); },
  forget: async b => { if (!sure(b, 'Really delete?')) return; await call('history_clear'); finds = null; findsAt = 0; toast('Listening history deleted'); },
  copylink: () => { const link = $('copylink').value.trim(); if (!link) return $('copylink').focus(); return copyList({ link }); },
  copyfile: async () => { const file = await dialog.open({ title: 'Choose a CSV file with a playlist', filters: [{ name: 'Playlist', extensions: ['csv'] }] }); if (file) return copyList({ file }); },
  copygo: () => copying?.over && copyOn(),
  copyopen: () => go({ kind: 'list', id: copying.id }),
  copysearch: b => { const w = copying.missing[b.dataset.n]; $('q').value = `${w.artist} ${w.title}`; search(); },
  finds: () => look(true),
  check: () => call('update_check'), update: () => call('update_now')
};
V.onclick = async e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.a) return acts[b.dataset.a]?.(b, rowOf(e));
  if (b.classList.contains('jar')) return go({ kind: 'list', id: +b.dataset.id });
  if (b.id === 'icon') { view.icons = !view.icons; $('icons').hidden = !view.icons; b.setAttribute('aria-expanded', view.icons); return; }
  if (b.dataset.icon) { await editList(list(view.id), { icon: b.dataset.icon }); return refresh(); }
  if (b.dataset.s) { await set({ [b.dataset.s]: !S.settings[b.dataset.s] }); applyTheme(); return refresh(); }
  if (b.dataset.src) { const c = S.settings.sources, i = b.dataset.src; await set({ sources: c.includes(i) ? c.filter(x => x !== i) : [...c, i] }); return refresh(); }
  if (b.dataset.themeName) { await set({ theme: b.dataset.themeName }); applyTheme(); return refresh(); }
  // turning a mod off means starting the interface again, because its code can't be taken back out
  if (b.dataset.mod) { const c = S.settings.mods, i = b.dataset.mod; await set({ mods: c.includes(i) ? c.filter(x => x !== i) : [...c, i] }); restart(); }
};
V.ondblclick = e => { const r = rowOf(e); if (r && !e.target.closest('button')) playRow(r); };
V.oncontextmenu = e => { const r = rowOf(e); if (r?.s) { e.preventDefault(); (r.s.kept ? songMenu : addMenu)(r.s, e.clientX, e.clientY); } };
new MutationObserver(glance).observe(V, { childList: true, subtree: true });
V.addEventListener('scroll', glance, { passive: true }); addEventListener('resize', glance); document.addEventListener('visibilitychange', glance);
let hover; V.onpointerover = e => { const r = rowOf(e); clearTimeout(hover); if (r?.s) hover = setTimeout(() => ready(r.s), 150); };
V.addEventListener('pointerleave', () => clearTimeout(hover));
V.oninput = e => {
  const t = e.target;
  if (t.id === 'name') { const l = list(view.id); l.name = t.value; drawSide(); }
  if (t.dataset.w) { fill(t); const w = [...S.settings.weights]; w[t.dataset.w] = +t.value; S.settings.weights = w; clearTimeout(V.t); V.t = setTimeout(async () => { await set({ weights: w }); drawHome(); }, 200); }
  if (t.id === 'blend') { fill(t); $('blendsays').textContent = blendSays(t.value); S.settings.crossfade = +t.value; clearTimeout(V.t); V.t = setTimeout(() => set({ crossfade: +t.value }), 200); }
  if (t.dataset.c) { if (t.type === 'range') fill(t); const c = [...S.settings.colors]; c[t.dataset.c] = t.type === 'range' ? t.value + 'px' : t.value; S.settings.colors = c; applyTheme(); clearTimeout(V.t); V.t = setTimeout(() => set({ colors: c }), 300); }
};
V.onchange = async e => {
  if (e.target.id === 'name') editList(list(view.id), { name: e.target.value.trim() || 'Untitled' });
  if (e.target.id === 'color') { await editList(list(view.id), { color: e.target.value }); refresh(); }
};
V.onkeydown = e => { if (e.key === 'Enter' && e.target.id === 'name') e.target.blur(); if (e.key === 'Enter' && e.target.id === 'modname') acts.newmod(); if (e.key === 'Enter' && e.target.id === 'copylink') acts.copylink(); };
/* a file without a picture inside falls back to the one from the internet, then to none */
const noArt = ({ target: i }) => { if (i.tagName !== 'IMG') return; const u = i.dataset.else; if (u) { delete i.dataset.else; i.src = u; } else if (i.src.startsWith('https:') && !i.dataset.again) { i.dataset.again = 1; const src = i.src; i.style.visibility = 'hidden'; setTimeout(() => { i.style.visibility = ''; i.src = src; }, 1500); } else i.remove(); };
V.addEventListener('error', noArt, true); $('np').addEventListener('error', noArt, true);
$('tools').onclick = e => { if (e.target.dataset.a === 'retry') invoke('tools_retry'); };

/* dragging: reorders a playlist, or drops a song on one in the sidebar */
let drag = 0;
V.ondragstart = e => { const r = rowOf(e); if (!r?.s?.kept) return; drag = r.s.id; e.dataTransfer.effectAllowed = 'copyMove'; e.dataTransfer.setData('text/plain', r.s.title); };
V.ondragover = e => { const r = rowOf(e); document.querySelectorAll('.over').forEach(x => x.classList.remove('over')); if (drag && view.kind === 'list' && r) { e.preventDefault(); r.li.classList.add('over'); } };
V.ondrop = async e => { const r = rowOf(e); if (!drag || view.kind !== 'list' || !r) return; e.preventDefault(); const l = list(view.id); if (r.s.id !== drag) { const a = l.songs.filter(i => i !== drag); a.splice(a.indexOf(r.s.id), 0, drag); await setList(l, a); refresh(); } };
document.ondragend = () => { drag = 0; document.querySelectorAll('.over,.drop').forEach(x => x.classList.remove('over', 'drop')); };
$('lists').ondragover = e => { document.querySelectorAll('.drop').forEach(x => x.classList.remove('drop')); const b = e.target.closest('button'); if (drag && b) { e.preventDefault(); b.classList.add('drop'); } };
$('lists').ondrop = e => { const b = e.target.closest('button'); if (drag && b) { e.preventDefault(); addTo(list(+b.dataset.id), songs.get(drag)); } };

document.addEventListener('pointerdown', e => { if (!e.target.closest('#menu')) closeMenu(); });
document.addEventListener('keydown', e => {
  const m = $('menu');
  if (!m.hidden) { const b = [...m.querySelectorAll('button')], i = b.indexOf(document.activeElement); if (e.key === 'Escape') closeMenu(); if (e.key === 'ArrowDown') { e.preventDefault(); b[(i + 1) % b.length].focus(); } if (e.key === 'ArrowUp') { e.preventDefault(); b.at(i - 1).focus(); } return; }
  const typing = e.target.matches('input:not([type=range]),textarea');
  if ((e.ctrlKey || e.metaKey) && 'fk'.includes(e.key)) { e.preventDefault(); $('q').focus(); $('q').select(); }
  else if (e.ctrlKey && e.key === 'ArrowRight') step(1); else if (e.ctrlKey && e.key === 'ArrowLeft') step(-1);
  else if (e.key === ' ' && !typing && !e.target.matches('button,summary')) { e.preventDefault(); toggle(); }
});

/* mods */
const loadMods = async () => { mods = await invoke('mods_list'); };
const restart = () => { invoke('control', { what: 'stop' }); location.reload(); };
window.songjar = Object.freeze({
  songs: () => kept().map(pub), playlists: () => S.playlists.map(l => ({ id: l.id, name: l.name, songs: [...l.songs] })), now: () => pub(songs.get(now.id)) || null,
  play: id => playFrom([id], 0), pause: () => { if (now.playing) toggle(); }, next: () => step(1), previous: () => step(-1),
  addPage: (name, d) => { ext.pages.push({ name: String(name), draw: d }); drawSide(); },
  addSongButton: (label, run) => ext.buttons.push({ label: String(label), run }),
  addSource: ({ name, search }) => ext.sources.push({ name: String(name), run: async q => (await search(q)).filter(h => h.url && h.title).map(h => ({ source: 'link', key: String(h.url), title: String(h.title), artist: String(h.artist || ''), album: String(h.album || ''), secs: +h.secs || 0, cover: String(h.cover || '') })) }),
  on: (ev, f) => { if (!ext.on[ev]) throw new Error(`There is no event called ${ev}`); ext.on[ev].push(f); },
  fetchJson: url => invoke('fetch_json', { url }), toast
});
const runMods = async () => {
  for (const id of S.settings.mods) try {
    const c = await invoke('mod_code', { id });
    if (c.css) { const s = document.createElement('style'); s.dataset.mod = id; s.textContent = c.css; document.head.append(s); }
    if (c.js.trim()) { const u = URL.createObjectURL(new Blob([c.js], { type: 'text/javascript' })); await import(u); URL.revokeObjectURL(u); }
  } catch (e) { toast(`The mod ${id} has a problem: ${e?.message || e}`); }
  let stamp = await invoke('mods_stamp');
  setInterval(async () => { if (!S.settings.reload_mods) return; const n = await invoke('mods_stamp'); if (n !== stamp) { stamp = n; restart(); } }, 1200);
};

(async () => {
  for (const k of ['prev', 'next', 'shuffle', 'repeat']) $(k).innerHTML = G[k];
  $('keep').innerHTML = svg('M10 4v12M4 10h12');
  S = await invoke('load'); await reload();
  $('vol').value = S.settings.volume; fill($('vol'));
  applyTheme(); drawTools(); draw(); drawNow(); await runMods();
})().catch(e => { document.getElementById('view').textContent = `Songjar couldn’t open its library: ${e}`; });
}
