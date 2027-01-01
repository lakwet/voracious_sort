// The colours of the code blocks (no dependency): Rust, TOML and shell, read token by token;
// anything else is left plain. Used by markdown.js, and by the home page on its own blocks
// (`<code data-lang="rust">`). The colours are in site.css (`.tok-*`).

const HL_KEYWORDS =
  'as|async|await|break|const|continue|crate|dyn|else|enum|extern|false|fn|for|if|impl|in|let|loop|match|mod|move|mut|pub|ref|return|self|Self|static|struct|super|trait|true|type|unsafe|use|where|while';
const HL_PRIMITIVES = 'bool|char|str|u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|f32|f64';

// For each language, the tokens in the order they are tried: a name and what it matches.
const HL_RULES = {
  rust: [
    ['comment', /\/\/[^\n]*|\/\*[\s\S]*?\*\//],
    ['string', /b?r(#*)"[\s\S]*?"\1|b?"(?:\\[\s\S]|[^"\\])*"/],
    // A character, not the start of a lifetime.
    ['string', /b?'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])'/],
    ['attr', /#!?\[[^\]\n]*\]/],
    ['attr', /'[a-z_]\w*/],
    ['number', /\b(?:0x[0-9a-fA-F_]+|0b[01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:e[+-]?\d+)?)(?:[iuf]\d+|usize|isize)?\b/],
    ['macro', /\b[a-z_]\w*!(?!=)/],
    ['keyword', new RegExp('\\b(?:' + HL_KEYWORDS + ')\\b')],
    ['type', new RegExp('\\b(?:' + HL_PRIMITIVES + '|[A-Z]\\w*)\\b')],
    ['func', /\b[a-z_]\w*(?=\s*(?:::<[^>()]*>)?\()/],
  ],
  toml: [
    ['comment', /#[^\n]*/],
    ['string', /"(?:\\.|[^"\\\n])*"|'[^'\n]*'/],
    ['keyword', /^[ \t]*\[\[?[^\]\n]+\]\]?/m],
    ['func', /[\w.-]+(?=\s*=)/],
    ['number', /\b(?:true|false|\d[\d_.]*)\b/],
  ],
  sh: [
    ['comment', /(?:^|(?<=\s))#[^\n]*/m],
    ['string', /"(?:\\.|[^"\\])*"|'[^']*'/],
    ['attr', /(?<=\s)--?[\w-]+/],
    ['keyword', /^[ \t]*(?:cargo|git|rustup|make|cd)\b/m],
  ],
};
HL_RULES.bash = HL_RULES.shell = HL_RULES.console = HL_RULES.sh;

function hlEscape(s) {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

// The language of a fence's words: ```rust,ignore is Rust; '' when it has no colours.
function hlLang(info) {
  const name = info.trim().toLowerCase().split(/[\s,]/)[0];
  return HL_RULES[name] ? name : '';
}

// The HTML of `code`: its tokens in spans, the text between them escaped.
function hlCode(code, lang) {
  const rules = HL_RULES[lang];
  if (!rules) return hlEscape(code);
  const all = rules.map(([name, re]) => [name, new RegExp(re.source, re.flags.replace('g', '') + 'g')]);
  let out = '';
  let at = 0;
  while (at < code.length) {
    // The first token from here: the leftmost match, the first rule among equals.
    let best = null;
    for (const [name, re] of all) {
      re.lastIndex = at;
      const m = re.exec(code);
      if (m && m[0] && (!best || m.index < best.at)) best = { at: m.index, text: m[0], name };
    }
    if (!best) break;
    out += hlEscape(code.slice(at, best.at)) + `<span class="tok-${best.name}">${hlEscape(best.text)}</span>`;
    at = best.at + best.text.length;
  }
  return out + hlEscape(code.slice(at));
}

// A code block: its language written in the corner when it has colours.
function hlBlock(code, info) {
  const lang = hlLang(info || '');
  const label = lang ? ` data-lang="${lang}"` : '';
  return `<div class="code"${label}><pre><code>${hlCode(code, lang)}</code></pre></div>`;
}

// The blocks written in the page itself (home page).
document.addEventListener('DOMContentLoaded', () => {
  for (const code of document.querySelectorAll('code[data-lang]')) {
    code.innerHTML = hlCode(code.textContent, code.dataset.lang);
  }
});
