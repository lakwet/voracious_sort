// How fast the sort is, for a reader in a hurry: one chart of bars, a few choices. The figures are
// in speed-data.js (tools/speed_data.py writes it from the published benchmark files); every
// result, cell by cell, is in the bench viewer.
//
// An element with `data-speed` gets the chart; with `data-speed="fixed"` (home page), no choices.

const SPEED_NAMES = {
  u32: 'Integers, 32 bits (u32)',
  u64: 'Integers, 64 bits (u64)',
  f32: 'Decimals, 32 bits (f32)',
  f64: 'Decimals, 64 bits (f64)',
};
const SPEED_KINDS = {
  random: 'Random',
  'nearly sorted': 'Nearly sorted',
  'few values': 'Few different values',
  dates: 'Dates',
};
const SPEED_US = 'Voracious';
const SPEED_STD = "Rust's own sort";

function speedCount(n) {
  return n >= 1e6 ? `${n / 1e6} million` : n.toLocaleString('en-US');
}

// A time in the unit a person would use.
function speedTime(ns) {
  const [value, unit] = ns >= 1e9 ? [ns / 1e9, 's'] : ns >= 1e6 ? [ns / 1e6, 'ms'] : ns >= 1e3 ? [ns / 1e3, 'µs'] : [ns, 'ns'];
  return `${value >= 100 ? Math.round(value) : value.toPrecision(2)} ${unit}`;
}

function speedEl(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

// The bars of one choice, from the fastest sort to the slowest.
function speedBars(choice) {
  const { cpu, type, size, kind } = choice;
  const cell = SPEED.cpus[cpu][type];
  const times = cell.times[size][kind];
  const ours = times[SPEED_US];
  const sorts = Object.entries(times).sort((a, b) => a[1] - b[1]);
  const longest = sorts[sorts.length - 1][1];
  const chart = speedEl('div', 'speed-bars');
  for (const [name, ns] of sorts) {
    const row = speedEl('div', name === SPEED_US ? 'speed-row ours' : 'speed-row');
    const track = speedEl('div', 'speed-track');
    const bar = speedEl('div', 'speed-bar');
    bar.style.width = `${Math.max(1, (100 * ns) / longest)}%`;
    track.append(bar);
    row.append(speedEl('span', 'speed-name', name), track, speedEl('span', 'speed-time', speedTime(ns * size)));
    chart.append(row);
  }
  const ratio = times[SPEED_STD] / ours;
  const [won, all] = cell.won[size];
  const head = speedEl('p', 'speed-head');
  head.append(
    speedEl('strong', '', ratio >= 1.05 ? `${ratio.toFixed(1)} times faster` : 'As fast'),
    ratio >= 1.05 ? ' than the sort that comes with Rust.' : ' as the sort that comes with Rust.',
  );
  const note = speedEl(
    'p',
    'speed-note',
    `Time to sort ${speedCount(size)} numbers on one thread; shorter is better. ${cpu}, Voracious ${SPEED.version}. ` +
      `Over ${all} kinds of data of this type and size, no other sort is faster on ${won}.`,
  );
  return [head, chart, note];
}

function speedChart(root) {
  const cpus = Object.keys(SPEED.cpus);
  const choice = { cpu: cpus[0], type: 'u64', size: SPEED.sizes[SPEED.sizes.length - 1], kind: 'random' };
  const out = speedEl('div', 'speed-out');
  const draw = () => out.replaceChildren(...speedBars(choice));
  if (root.dataset.speed !== 'fixed') {
    // A choice: a title, its buttons.
    const group = (title, key, values, label) => {
      const box = speedEl('div', 'speed-group');
      box.setAttribute('role', 'group');
      box.setAttribute('aria-label', title);
      box.append(speedEl('span', 'speed-label', title));
      const buttons = values.map((value) => {
        const button = speedEl('button', 'speed-choice', label(value));
        button.type = 'button';
        button.addEventListener('click', () => {
          choice[key] = value;
          press();
          draw();
        });
        return button;
      });
      const press = () => buttons.forEach((b, i) => b.setAttribute('aria-pressed', values[i] === choice[key]));
      press();
      box.append(...buttons);
      return box;
    };
    const choices = speedEl('div', 'speed-choices');
    choices.append(
      group('What', 'type', SPEED.types, (t) => SPEED_NAMES[t]),
      group('How many', 'size', SPEED.sizes, speedCount),
      group('In what order', 'kind', SPEED.kinds, (k) => SPEED_KINDS[k]),
      group('On which processor', 'cpu', cpus, (c) => c),
    );
    root.append(choices);
  }
  root.append(out);
  draw();
}

document.querySelectorAll('[data-speed]').forEach(speedChart);
