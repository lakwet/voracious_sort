// A small Markdown renderer for the articles (no dependency): headings,
// paragraphs, emphasis, inline code, links, images, lists (nested by
// indentation), ordered lists, block quotes, fenced code, tables, rules.
// HTML in the text is escaped, except <sup>, <sub> and <br>; quotes too, so
// that a link or image address cannot close its attribute. The code is coloured
// by highlight.js, loaded before.
// `link(url)` rewrites each link or image address (relative paths).

function mdEscape(s) {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function mdInline(text, link) {
  // Inline code first: its content is left as it is.
  const codes = [];
  let s = text.replace(/`([^`]+)`/g, (_, c) => {
    codes.push(c);
    return `\u0000${codes.length - 1}\u0000`;
  });
  s = mdEscape(s);
  // The few HTML tags allowed back.
  s = s.replace(/&lt;(\/?)(sup|sub)&gt;/g, '<$1$2>').replace(/&lt;br\s*\/?&gt;/g, '<br>');
  s = s.replace(/!\[([^\]]*)\]\(([^)\s]+)\)/g, (_, alt, url) => `<img alt="${alt}" src="${link(url, true)}">`);
  s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, url) => {
    const href = link(url, false);
    const ext = /^https?:/.test(href) && !href.includes('?article=');
    return `<a href="${href}"${ext ? ' target="_blank" rel="noopener"' : ''}>${t}</a>`;
  });
  s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  s = s.replace(/(^|[^\w*])\*([^*\s][^*]*)\*(?!\w)/g, '$1<em>$2</em>');
  s = s.replace(/(^|[^\w])_([^_\s][^_]*)_(?!\w)/g, '$1<em>$2</em>');
  return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${mdEscape(codes[+i])}</code>`);
}

function mdSlug(text) {
  return text
    .toLowerCase()
    .replace(/<[^>]+>/g, '')
    .replace(/&(quot|#39);/g, '')
    .replace(/[^\p{L}\p{N}_\s-]/gu, '')
    .trim()
    .replace(/\s+/g, '-');
}

function mdRender(src, link) {
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  const out = [];
  let i = 0;
  const isTableSep = (l) => /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/.test(l);
  const cells = (l) =>
    l
      .trim()
      .replace(/^\|/, '')
      .replace(/\|$/, '')
      .split('|')
      .map((c) => c.trim());
  const listItem = (l) => /^(\s*)([-*+]|\d+\.)\s+(.*)$/.exec(l);

  // A list starting at line i, its items at indentation `indent`.
  function list(indent) {
    const first = listItem(lines[i]);
    const ordered = /\d/.test(first[2]);
    const items = [];
    while (i < lines.length) {
      const m = listItem(lines[i]);
      if (!m || m[1].length < indent) break;
      if (m[1].length > indent) {
        items[items.length - 1].push(list(m[1].length));
        continue;
      }
      if (/\d/.test(m[2]) !== ordered) break;
      const parts = [m[3]];
      i++;
      // Continuation lines of the item (indented text, not a new item).
      while (i < lines.length && lines[i].trim() && !listItem(lines[i]) && /^\s+/.test(lines[i])) {
        parts.push(lines[i].trim());
        i++;
      }
      items.push([mdInline(parts.join(' '), link)]);
      // A blank line inside a list: it goes on if the next line is an item.
      if (i < lines.length && !lines[i].trim() && i + 1 < lines.length && listItem(lines[i + 1]) && listItem(lines[i + 1])[1].length >= indent) i++;
    }
    const tag = ordered ? 'ol' : 'ul';
    return `<${tag}>${items.map((p) => `<li>${p.join('')}</li>`).join('')}</${tag}>`;
  }

  while (i < lines.length) {
    const l = lines[i];
    if (!l.trim()) {
      i++;
      continue;
    }
    const fence = /^\s*(```|~~~)(.*)$/.exec(l);
    if (fence) {
      const body = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence[1])) body.push(lines[i++]);
      i++;
      out.push(hlBlock(body.join('\n'), fence[2]));
      continue;
    }
    const h = /^(#{1,6})\s+(.*?)\s*#*\s*$/.exec(l);
    if (h) {
      const level = h[1].length;
      const inner = mdInline(h[2], link);
      out.push(`<h${level} id="${mdSlug(inner)}">${inner}</h${level}>`);
      i++;
      continue;
    }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(l)) {
      out.push('<hr>');
      i++;
      continue;
    }
    if (l.includes('|') && i + 1 < lines.length && isTableSep(lines[i + 1])) {
      const head = cells(l);
      const align = cells(lines[i + 1]).map((c) => (c.endsWith(':') ? (c.startsWith(':') ? 'center' : 'right') : ''));
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes('|') && lines[i].trim()) rows.push(cells(lines[i++]));
      const td = (tag, c, k) => `<${tag}${align[k] ? ` style="text-align:${align[k]}"` : ''}>${mdInline(c, link)}</${tag}>`;
      out.push(
        `<div class="table-wrap"><table><thead><tr>${head.map((c, k) => td('th', c, k)).join('')}</tr></thead><tbody>` +
          rows.map((r) => `<tr>${r.map((c, k) => td('td', c, k)).join('')}</tr>`).join('') +
          '</tbody></table></div>',
      );
      continue;
    }
    if (/^\s*>/.test(l)) {
      const body = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) body.push(lines[i++].replace(/^\s*>\s?/, ''));
      out.push(`<blockquote>${mdRender(body.join('\n'), link)}</blockquote>`);
      continue;
    }
    if (listItem(l)) {
      out.push(list(listItem(l)[1].length));
      continue;
    }
    const para = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^(#{1,6})\s/.test(lines[i]) &&
      !/^\s*(```|~~~)/.test(lines[i]) &&
      !/^\s*>/.test(lines[i]) &&
      !listItem(lines[i]) &&
      !(lines[i].includes('|') && i + 1 < lines.length && isTableSep(lines[i + 1]))
    )
      para.push(lines[i++].trim());
    out.push(`<p>${mdInline(para.join(' '), link)}</p>`);
  }
  return out.join('\n');
}
