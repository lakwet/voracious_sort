// The documentation page: the Markdown files of `docs/<lang>/` on the
// repository's branch master (written for users, kept apart from the code's
// own documentation), one page per file in the order of their names. The
// menu lists each page and its `##` sections (one per function), filtered by
// the search box; English by default (or the language chosen last on this
// browser), French on demand. Addresses:
// docs.html?lang=<en|fr>&page=<file name without .md>#<section>.

// `?branch=<name>`: the docs of another branch (the select of the header:
// dev, the version in progress; any branch to proofread a change before it
// is merged); master, the published version, otherwise.
const DOCS = {
  owner: 'lakwet',
  name: 'voracious_sort',
  branch: /^[\w.\/-]+$/.test(new URLSearchParams(location.search).get('branch') || '')
    ? new URLSearchParams(location.search).get('branch')
    : 'master',
};
const D = { lang: 'en', pages: {}, texts: {}, filter: '' };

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

// The pages of a language: the .md files of docs/<lang>/, by name.
async function listPages(lang) {
  if (D.pages[lang]) return D.pages[lang];
  const { owner, name, branch } = DOCS;
  const tree = await cached('vd-tree:' + DOCS.branch, `https://api.github.com/repos/${owner}/${name}/git/trees/${branch}?recursive=1`, true);
  const re = new RegExp(`^docs/${lang}/[^/]+\\.md$`);
  D.pages[lang] = tree.tree.filter((t) => t.type === 'blob' && re.test(t.path)).map((t) => t.path).sort();
  return D.pages[lang];
}

async function readPage(path) {
  if (D.texts[path]) return D.texts[path];
  const { owner, name, branch } = DOCS;
  D.texts[path] = await cached('vd:' + DOCS.branch + ':' + path, `https://raw.githubusercontent.com/${owner}/${name}/${branch}/${path}`, false);
  return D.texts[path];
}

const slugOf = (path) => path.split('/').pop().replace(/\.md$/, '');
const titleOf = (text, path) => (/^#\s+(.+)$/m.exec(text) || [, slugOf(path)])[1].trim();
const sectionsOf = (text) => [...text.matchAll(/^##\s+(.+)$/gm)].map((m) => m[1].trim());

// A link of a page: another page of the docs stays here, a file of the
// repository opens on GitHub, absolute addresses and anchors stay.
function docLink(url) {
  if (/^(https?:|mailto:|#)/.test(url)) return url;
  const m = /^(?:\.\/)?([^/#]+)\.md(#.*)?$/.exec(url);
  if (m) return `?lang=${D.lang}&page=${m[1]}${BR}${m[2] || ''}`;
  const { owner, name, branch } = DOCS;
  return `https://github.com/${owner}/${name}/blob/${branch}/${url.replace(/^(\.\.\/)+/, '')}`;
}

function params() {
  const q = new URLSearchParams(location.search);
  let lang = q.get('lang');
  if (!lang) {
    try {
      lang = localStorage.getItem('vd-lang');
    } catch (e) {}
  }
  return { lang: lang === 'fr' ? 'fr' : 'en', page: q.get('page') };
}

const BR = DOCS.branch === 'master' ? '' : '&branch=' + DOCS.branch;

function go(lang, page, hash) {
  history.pushState(null, '', `?lang=${lang}&page=${page}${BR}${hash ? '#' + hash : ''}`);
  render();
}

async function render() {
  const { lang, page } = params();
  D.lang = lang;
  try {
    localStorage.setItem('vd-lang', lang);
  } catch (e) {}
  document.documentElement.lang = lang;
  document.getElementById('lang').textContent = lang === 'fr' ? 'English' : 'Français';
  branchSelect(lang);
  const nav = document.getElementById('docnav');
  const body = document.getElementById('docbody');
  let pages;
  try {
    pages = await listPages(lang);
  } catch (e) {
    body.replaceChildren(el('p', { class: 'art-msg', text: 'The documentation could not be listed (' + e.message + ').' }));
    return;
  }
  if (!pages.length) {
    body.replaceChildren(el('p', { class: 'art-msg', text: 'No page yet.' }));
    return;
  }
  const texts = await Promise.all(pages.map((p) => readPage(p).catch(() => '# ' + slugOf(p))));
  const cur = pages.find((p) => slugOf(p) === page) || pages[0];
  // The menu: each page, its sections under it, filtered by the search.
  const f = D.filter.toLowerCase();
  const items = [];
  pages.forEach((p, i) => {
    const secs = sectionsOf(texts[i]).filter((s) => !f || s.toLowerCase().includes(f));
    const title = titleOf(texts[i], p);
    if (f && !secs.length && !title.toLowerCase().includes(f)) return;
    items.push(el('a', { class: 'doc-page' + (p === cur ? ' active' : ''), href: `?lang=${lang}&page=${slugOf(p)}${BR}`, text: title, onclick: (e) => { e.preventDefault(); go(lang, slugOf(p)); window.scrollTo(0, 0); } }));
    for (const s of secs) {
      const id = mdSlug(mdInline(s, (u) => u));
      items.push(el('a', { class: 'doc-sec', href: `?lang=${lang}&page=${slugOf(p)}${BR}#${id}`, onclick: (e) => { e.preventDefault(); go(lang, slugOf(p), id); document.getElementById(id)?.scrollIntoView(); } }, [s.includes('`') ? el('code', { text: s.replace(/`/g, '') }) : document.createTextNode(s)]));
    }
  });
  nav.replaceChildren(...items);
  const text = texts[pages.indexOf(cur)];
  body.innerHTML = mdRender(text, docLink);
  for (const a of body.querySelectorAll('a[href^="?lang="]')) {
    a.addEventListener('click', (e) => {
      e.preventDefault();
      const [q, hash] = a.getAttribute('href').split('#');
      history.pushState(null, '', q + (hash ? '#' + hash : ''));
      render().then(() => (hash ? document.getElementById(hash)?.scrollIntoView() : window.scrollTo(0, 0)));
    });
  }
  document.title = titleOf(text, cur) + ' · Voracious docs';
  if (location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView();
}

function theme() {
  let pref = 'auto';
  try {
    pref = localStorage.getItem('vbv-theme') || 'auto';
  } catch (e) {}
  const root = document.documentElement;
  if (pref === 'auto') delete root.dataset.theme;
  else root.dataset.theme = pref;
  document.getElementById('theme').textContent = 'Theme: ' + pref;
}

document.getElementById('theme').addEventListener('click', () => {
  let pref = 'auto';
  try {
    pref = localStorage.getItem('vbv-theme') || 'auto';
  } catch (e) {}
  const next = { auto: 'light', light: 'dark', dark: 'auto' }[pref];
  try {
    localStorage.setItem('vbv-theme', next);
  } catch (e) {}
  theme();
});
// The version select: master (published) or dev (in progress), plus the
// branch of the address when it is another one; a choice reloads the page on
// that branch (master: no parameter).
function branchSelect(lang) {
  const sel = document.getElementById('docbranch');
  const label = {
    master: lang === 'fr' ? 'Version publiée' : 'Published version',
    dev: lang === 'fr' ? 'En cours (dev)' : 'In progress (dev)',
  };
  const names = ['master', 'dev'];
  if (!names.includes(DOCS.branch)) names.push(DOCS.branch);
  sel.replaceChildren(...names.map((b) => el('option', { value: b, text: label[b] || b })));
  sel.value = DOCS.branch;
}
document.getElementById('docbranch').addEventListener('change', (e) => {
  const { lang, page } = params();
  const b = e.target.value;
  location.href = `?lang=${lang}&page=${page || ''}${b === 'master' ? '' : '&branch=' + b}`;
});
document.getElementById('lang').addEventListener('click', () => {
  const { lang, page } = params();
  go(lang === 'fr' ? 'en' : 'fr', page || '');
});
document.getElementById('search').addEventListener('input', (e) => {
  D.filter = e.target.value;
  render();
});
window.addEventListener('popstate', render);
theme();
render();
