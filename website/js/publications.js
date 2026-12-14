// The publications page: the Markdown files of `articles/` (Articles) and of
// `papers/` (Publications: the research papers, none yet) on the repository's
// working branch dev (online once merged there), listed on the left in two
// groups, in the order of their file names (`01-...`), the one chosen rendered
// on the right (markdown.js). Each has a fixed address:
// publications.html?article=<file name without its order prefix and .md>.
// Dark by default, light on demand (its own theme, as before in the viewer).

const PUB = { owner: 'lakwet', name: 'voracious_sort', branch: 'dev' };
const P = { list: null, error: null, texts: {}, titles: {}, loading: new Set() };
// The two groups of the menu: their title and folder.
const GROUPS = [
  { title: 'Articles', dir: 'articles' },
  { title: 'Publications', dir: 'papers' },
];
const DOC_RE = /^(articles|papers)\/[^/]+\.md$/;

function el(tag, attrs, kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k === 'text') e.textContent = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v);
  }
  for (const c of kids || []) e.append(c);
  return e;
}

async function cached(key, url, json) {
  try {
    const hit = JSON.parse(sessionStorage.getItem(key) || 'null');
    if (hit && Date.now() - hit.at < 5 * 60 * 1000) return json ? JSON.parse(hit.text) : hit.text;
  } catch (e) {}
  const res = await fetch(url);
  if (!res.ok) throw new Error(res.status + ' ' + res.statusText);
  const text = await res.text();
  try {
    sessionStorage.setItem(key, JSON.stringify({ at: Date.now(), text }));
  } catch (e) {}
  return json ? JSON.parse(text) : text;
}

// The address of a file: its name without the order prefix (`01-`) and `.md`
// (the addresses of the articles stay the same when they are reordered).
const slugOf = (path) => path.split('/').pop().replace(/\.md$/, '').replace(/^\d+-/, '');
const titleOf = (path) => P.titles[path] || slugOf(path).replace(/_/g, ' ');

async function listPublications() {
  const { owner, name, branch } = PUB;
  try {
    const tree = await cached('vp-tree:' + branch, `https://api.github.com/repos/${owner}/${name}/git/trees/${branch}?recursive=1`, true);
    P.list = tree.tree
      .filter((t) => t.type === 'blob' && DOC_RE.test(t.path))
      .map((t) => t.path)
      .sort();
  } catch (e) {
    P.error = 'The publications could not be listed (' + e.message + ').';
  }
  render();
}

async function fetchPublication(path) {
  if (P.texts[path] || P.loading.has(path)) return;
  P.loading.add(path);
  const { owner, name, branch } = PUB;
  try {
    const text = await cached('vp:' + branch + ':' + path, `https://raw.githubusercontent.com/${owner}/${name}/${branch}/${path}`, false);
    P.texts[path] = text;
    const h = /^#\s+(.+)$/m.exec(text);
    if (h) P.titles[path] = h[1].trim();
  } catch (e) {
    P.texts[path] = `# ${slugOf(path)}\n\nThis publication could not be read (${e.message}).`;
  } finally {
    P.loading.delete(path);
  }
  render();
}

// The publication the address asks for, else the first one.
function current() {
  const want = new URLSearchParams(location.search).get('article');
  return (P.list || []).find((p) => slugOf(p) === want) || (P.list || [])[0] || null;
}

// A link or image of a publication: another publication stays in this page,
// the site's pages open here, the repository's other files on GitHub (raw
// file for an image), anchors and absolute addresses stay.
function pubLink(url, image) {
  if (/^(https?:|mailto:|#)/.test(url)) return url;
  const { owner, name, branch } = PUB;
  const [pathPart, hash] = url.split('#');
  const parts = [(current() || 'articles/').split('/')[0]];
  for (const seg of pathPart.split('/')) {
    if (seg === '..') parts.pop();
    else if (seg && seg !== '.') parts.push(seg);
  }
  const path = parts.join('/');
  const anchor = hash ? '#' + hash : '';
  if (image) return `https://raw.githubusercontent.com/${owner}/${name}/${branch}/${path}`;
  if (DOC_RE.test(path)) return `?article=${slugOf(path)}${anchor}`;
  if (path.startsWith('website/')) return 'viewer.html';
  const kind = pathPart.endsWith('/') ? 'tree' : 'blob';
  return `https://github.com/${owner}/${name}/${kind}/${branch}/${path}${anchor}`;
}

function open(path) {
  history.pushState(null, '', '?article=' + slugOf(path));
  render();
  window.scrollTo(0, 0);
}

function render() {
  const main = document.getElementById('main');
  if (P.error) {
    main.replaceChildren(el('div', { class: 'articles' }, [el('p', { class: 'art-msg', text: P.error })]));
    return;
  }
  if (!P.list) {
    main.replaceChildren(el('div', { class: 'articles' }, [el('p', { class: 'art-msg', text: 'Listing the publications…' })]));
    return;
  }
  const cur = current();
  // Every title is wanted for the menu: the publications are read once (cached).
  for (const p of P.list) fetchPublication(p);
  const inGroup = (g) => P.list.filter((p) => p.startsWith(g.dir + '/'));
  const nav = el(
    'nav',
    { class: 'art-nav', 'aria-label': 'Publications' },
    GROUPS.flatMap((g) => {
      const docs = inGroup(g);
      return [
        el('div', { class: 'art-nav-title', text: g.title }),
        ...(docs.length
          ? docs.map((p) =>
              el('a', {
                class: 'art-link' + (p === cur ? ' active' : ''),
                href: '?article=' + slugOf(p),
                onclick: (e) => {
                  e.preventDefault();
                  open(p);
                },
                text: titleOf(p),
              }),
            )
          : [el('div', { class: 'art-nav-empty', text: 'None yet' })]),
      ];
    }),
  );
  const body = el('article', { class: 'art-body' });
  if (!cur) body.append(el('p', { class: 'art-msg', text: 'No publication found.' }));
  else if (!P.texts[cur]) body.append(el('p', { class: 'art-msg', text: 'Loading…' }));
  else {
    body.innerHTML = mdRender(P.texts[cur], pubLink);
    for (const a of body.querySelectorAll('a[href^="?article="]')) {
      a.addEventListener('click', (e) => {
        e.preventDefault();
        const [q, hash] = a.getAttribute('href').split('#');
        history.pushState(null, '', q + (hash ? '#' + hash : ''));
        render();
        if (hash) document.getElementById(hash)?.scrollIntoView();
        else window.scrollTo(0, 0);
      });
    }
    document.title = titleOf(cur) + ' · Voracious';
  }
  // Phones: the list as a select above the publication.
  const pick = el('select', { class: 'art-select', 'aria-label': 'Publication', onchange: (e) => open(e.target.value) });
  for (const g of GROUPS) {
    const docs = inGroup(g);
    if (!docs.length) continue;
    const og = el('optgroup', { label: g.title });
    for (const p of docs) {
      const o = el('option', { value: p, text: titleOf(p) });
      if (p === cur) o.selected = true;
      og.append(o);
    }
    pick.append(og);
  }
  main.replaceChildren(el('div', { class: 'articles' }, [nav, pick, body]));
}

function theme() {
  let t = 'dark';
  try {
    t = localStorage.getItem('vbv-art-theme') || 'dark';
  } catch (e) {}
  document.body.classList.toggle('art-light', t === 'light');
  document.getElementById('theme').textContent = t === 'light' ? 'Theme: light' : 'Theme: dark';
  return t;
}

document.getElementById('theme').addEventListener('click', () => {
  const next = theme() === 'dark' ? 'light' : 'dark';
  try {
    localStorage.setItem('vbv-art-theme', next);
  } catch (e) {}
  theme();
});
window.addEventListener('popstate', render);
theme();
render();
listPublications();
