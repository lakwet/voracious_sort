// The articles view: the Markdown files of `articles/` on the repository's
// branch master, listed on the left, the one chosen rendered on the right
// (markdown.js). Each article has a fixed address: viewer.html?article=<name>
// (its file name without `.md`).

const ART = { texts: {}, titles: {}, loading: new Set() };

function articleSlug(path) {
  return path.split('/').pop().replace(/\.md$/, '');
}

// The article asked by the address, else the first one.
function currentArticle() {
  const want = new URLSearchParams(location.search).get('article');
  const list = repo.articles || [];
  return list.find((p) => articleSlug(p) === want) || list[0] || null;
}

// The title of an article: its first `# ` heading, else its file name.
function articleTitle(path) {
  if (ART.titles[path]) return ART.titles[path];
  return articleSlug(path).replace(/_/g, ' ');
}

async function fetchArticle(path) {
  if (ART.texts[path] || ART.loading.has(path)) return;
  ART.loading.add(path);
  const { owner, name, branch } = REPO;
  try {
    const text = await cachedFetch('vbv-art:' + path, `https://raw.githubusercontent.com/${owner}/${name}/${branch}/${path}`, false, 5 * 60 * 1000);
    ART.texts[path] = text;
    const h = /^#\s+(.+)$/m.exec(text);
    if (h) ART.titles[path] = h[1].trim();
  } catch (e) {
    ART.texts[path] = `# ${articleSlug(path)}\n\nThis article could not be read (${e.message}).`;
  } finally {
    ART.loading.delete(path);
  }
  if (state.mode === 'articles') render();
}

// A link or image of an article, rewritten: another article becomes its
// address in this page, the repository's other files their GitHub page (or
// raw file for an image), anchors and absolute addresses stay.
function articleLink(url, image) {
  if (/^(https?:|mailto:|#)/.test(url)) return url;
  const { owner, name, branch } = REPO;
  const [pathPart, hash] = url.split('#');
  const parts = ['articles'];
  for (const seg of pathPart.split('/')) {
    if (seg === '..') parts.pop();
    else if (seg && seg !== '.') parts.push(seg);
  }
  const path = parts.join('/');
  const anchor = hash ? '#' + hash : '';
  if (image) return `https://raw.githubusercontent.com/${owner}/${name}/${branch}/${path}`;
  if (/^articles\/[^/]+\.md$/.test(path)) return `?article=${articleSlug(path)}${anchor}`;
  if (path.startsWith('website/')) return 'viewer.html';
  const kind = pathPart.endsWith('/') ? 'tree' : 'blob';
  return `https://github.com/${owner}/${name}/${kind}/${branch}/${path}${anchor}`;
}

function openArticle(path) {
  history.pushState(null, '', '?article=' + articleSlug(path));
  render();
  window.scrollTo(0, 0);
}

function renderArticles(main) {
  if (repo.error) {
    main.replaceChildren(html('div', { class: 'articles' }, [html('p', { class: 'art-msg', text: repo.error })]));
    return;
  }
  if (!repo.articles) {
    main.replaceChildren(html('div', { class: 'articles' }, [html('p', { class: 'art-msg', text: 'Listing the publications…' })]));
    return;
  }
  const cur = currentArticle();
  // Every title is wanted for the menu: the articles are read once (cached).
  for (const p of repo.articles) fetchArticle(p);
  const nav = html('nav', { class: 'art-nav', 'aria-label': 'Publications' }, [
    html('div', { class: 'art-nav-title', text: 'Publications' }),
    ...repo.articles.map((p) =>
      html('a', {
        class: 'art-link' + (p === cur ? ' active' : ''),
        href: '?article=' + articleSlug(p),
        onclick: (e) => {
          e.preventDefault();
          openArticle(p);
        },
        text: articleTitle(p),
      }),
    ),
  ]);
  const body = html('article', { class: 'art-body' });
  if (!cur) body.append(html('p', { class: 'art-msg', text: 'No publication found.' }));
  else if (!ART.texts[cur]) body.append(html('p', { class: 'art-msg', text: 'Loading…' }));
  else {
    body.innerHTML = mdRender(ART.texts[cur], articleLink);
    // Links to other articles stay in this page (no reload).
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
    document.title = articleTitle(cur) + ' · Voracious';
  }
  // Phones: the list as a select above the article (the side list is hidden).
  const pick = html('select', { class: 'art-select', 'aria-label': 'Publication', onchange: (e) => openArticle(e.target.value) });
  for (const p of repo.articles) {
    const o = html('option', { value: p, text: articleTitle(p) });
    if (p === cur) o.selected = true;
    pick.append(o);
  }
  main.replaceChildren(html('div', { class: 'articles' }, [nav, pick, body]));
}
