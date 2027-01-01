// The documentation page: the Markdown files of `docs/<lang>/` in the
// repository (written for users, kept apart from the code's own
// documentation), one page per file in the order of their names. The
// menu lists each page and its `##` sections (one per function), filtered by
// the search box; English by default (or the language chosen last on this
// browser), French on demand. Addresses:
// docs.html?lang=<en|fr>&page=<file name without .md>#<section>.
//
// The versions (the select of the header): the last published version of each
// major one, found in the repository's tags (v1.2.2, v2.1.13...: nothing to
// change here at a release), then the version in development (the branch dev).
// `?version=v2`: the last 2.x; `?version=dev`; without it, the latest version
// published. `?branch=<name>`: the docs of any branch, to proofread a change
// before it is merged.
const DOCS = { owner: 'lakwet', name: 'voracious_sort', ref: 'master', dir: 'docs/', version: '' };
// The versions whose docs are not in their own tag: written since, in a folder of dev.
const WRITTEN_SINCE = { v1: { ref: 'dev', dir: 'docs/v1/' } };
// The major version in development, named in the select until its first release.
const IN_DEVELOPMENT = 'v3';
const D = { lang: 'en', pages: {}, texts: {}, filter: '', versions: [] };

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

// The last published version of each major one, latest first: { id: 'v2', tag, ref, dir }.
async function versions() {
  const { owner, name } = DOCS;
  const last = {};
  try {
    const tags = await cached('vd-tags', `https://api.github.com/repos/${owner}/${name}/tags?per_page=100`, true);
    for (const { name: tag } of tags) {
      const m = /^v(\d+)\.(\d+)\.(\d+)$/.exec(tag);
      if (!m) continue;
      const n = m.slice(1).map(Number);
      const best = last[n[0]] && last[n[0]].n;
      if (!best || n[1] > best[1] || (n[1] === best[1] && n[2] > best[2])) last[n[0]] = { tag, n };
    }
  } catch (e) {
    // The tags could not be read: the published version is still on master.
    return [{ id: '', tag: '', ref: 'master', dir: 'docs/' }];
  }
  return Object.values(last).filter(({ n }) => n[0] > 0).sort((a, b) => b.n[0] - a.n[0]).map(({ tag, n }) => {
    const id = 'v' + n[0];
    return { id, tag, ref: tag, dir: 'docs/', ...WRITTEN_SINCE[id] };
  });
}

// Sets DOCS to the version, or the branch, of the address.
async function choose() {
  const q = new URLSearchParams(location.search);
  const branch = q.get('branch') || '';
  D.versions = await versions();
  if (/^[\w.\/-]+$/.test(branch)) return Object.assign(DOCS, { ref: branch, dir: 'docs/', version: '', branch });
  if (q.get('version') === 'dev') return Object.assign(DOCS, { ref: 'dev', dir: 'docs/', version: 'dev' });
  const { id, ref, dir } = D.versions.find((v) => v.id === q.get('version')) || D.versions[0];
  Object.assign(DOCS, { ref, dir, version: id === D.versions[0].id ? '' : id });
}

// What the addresses of the page keep of the version.
const BR = () => (DOCS.branch ? '&branch=' + DOCS.branch : DOCS.version ? '&version=' + DOCS.version : '');

// The pages of a language: the .md files of <dir><lang>/, by name.
async function listPages(lang) {
  if (D.pages[lang]) return D.pages[lang];
  const { owner, name, ref, dir } = DOCS;
  const tree = await cached('vd-tree:' + ref, `https://api.github.com/repos/${owner}/${name}/git/trees/${ref}?recursive=1`, true);
  const re = new RegExp(`^${dir}${lang}/[^/]+\\.md$`);
  D.pages[lang] = tree.tree.filter((t) => t.type === 'blob' && re.test(t.path)).map((t) => t.path).sort();
  return D.pages[lang];
}

async function readPage(path) {
  if (D.texts[path]) return D.texts[path];
  const { owner, name, ref } = DOCS;
  D.texts[path] = await cached('vd:' + ref + ':' + path, `https://raw.githubusercontent.com/${owner}/${name}/${ref}/${path}`, false);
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
  if (m) return `?lang=${D.lang}&page=${m[1]}${BR()}${m[2] || ''}`;
  const { owner, name, ref } = DOCS;
  return `https://github.com/${owner}/${name}/blob/${ref}/${url.replace(/^(\.\.\/)+/, '')}`;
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

function go(lang, page, hash) {
  history.pushState(null, '', `?lang=${lang}&page=${page}${BR()}${hash ? '#' + hash : ''}`);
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
  versionSelect(lang);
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
    items.push(el('a', { class: 'doc-page' + (p === cur ? ' active' : ''), href: `?lang=${lang}&page=${slugOf(p)}${BR()}`, text: title, onclick: (e) => { e.preventDefault(); go(lang, slugOf(p)); window.scrollTo(0, 0); } }));
    for (const s of secs) {
      const id = mdSlug(mdInline(s, (u) => u));
      items.push(el('a', { class: 'doc-sec', href: `?lang=${lang}&page=${slugOf(p)}${BR()}#${id}`, onclick: (e) => { e.preventDefault(); go(lang, slugOf(p), id); document.getElementById(id)?.scrollIntoView(); } }, [s.includes('`') ? el('code', { text: s.replace(/`/g, '') }) : document.createTextNode(s)]));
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
// The version select: the last published version of each major one, the version in development,
// and the branch of the address when there is one; a choice reloads the page on that version.
function versionSelect(lang) {
  const sel = document.getElementById('docversion');
  const options = D.versions.map((v, i) => {
    const last = i === 0 ? (lang === 'fr' ? ' (dernière)' : ' (latest)') : '';
    const name = v.id ? `${v.id} · ${v.tag.slice(1)}` : lang === 'fr' ? 'Version publiée' : 'Published version';
    return el('option', { value: i === 0 ? '' : v.id, text: name + last });
  });
  const next = D.versions.some((v) => v.id === IN_DEVELOPMENT) ? '' : IN_DEVELOPMENT;
  const progress = lang === 'fr' ? 'en développement' : 'in development';
  options.push(el('option', { value: 'dev', text: next ? `${next} · ${progress}` : progress[0].toUpperCase() + progress.slice(1) }));
  if (DOCS.branch) options.push(el('option', { value: 'branch', text: DOCS.branch }));
  sel.replaceChildren(...options);
  sel.value = DOCS.branch ? 'branch' : DOCS.version;
}
document.getElementById('docversion').addEventListener('change', (e) => {
  if (e.target.value === 'branch') return;
  // Not the page: the versions do not have the same ones.
  location.href = `?lang=${params().lang}${e.target.value ? '&version=' + e.target.value : ''}`;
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
choose().then(render);
