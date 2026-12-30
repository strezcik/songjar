// Everything a mod can do is on the `songjar` object. This file shows one of each.
// Keep the parts you need and delete the rest.

// 1. A button in the menu of every song
songjar.addSongButton('Copy title', async song => {
  await navigator.clipboard.writeText(`${song.artist} - ${song.title}`);
  songjar.toast('Copied');
});

// 2. A page of its own, listed in the sidebar
songjar.addPage('Most songs', page => {
  const count = {};
  for (const s of songjar.songs()) count[s.artist] = (count[s.artist] || 0) + 1;
  const list = document.createElement('ol');
  for (const [artist, n] of Object.entries(count).sort((a, b) => b[1] - a[1]).slice(0, 10)) {
    const li = document.createElement('li');
    li.textContent = `${artist}: ${n}`;
    list.append(li);
  }
  page.append(list);
});

// 3. A music source. `url` must be a direct https link to an mp3, flac, ogg, m4a or wav file.
songjar.addSource({
  name: 'Example source',
  async search(words) {
    // const found = await songjar.fetchJson('https://example.com/search?q=' + encodeURIComponent(words));
    // return found.map(x => ({ url: x.file, title: x.name, artist: x.by, album: '', secs: x.length, cover: x.image }));
    return [];
  }
});

// 4. Something that happens when a song starts
songjar.on('play', song => console.log('Now playing', song.title));
