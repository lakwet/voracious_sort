# The site of voracious_radix_sort

Static pages, online at [voracioussort.fr](https://voracioussort.fr/), no
server, no build, no dependency: open them in a browser (double click), or
host the folder as it is (any static hosting).
- `index.html`: the home page (and the old addresses of the viewer, any
  `?…` query, sent on to `viewer.html`);
- `docs.html`: the documentation, the Markdown files of `docs/<en|fr>/` on the
  branch `master` (one page per file, in the order of their names; the menu
  lists each page and its `##` sections, filtered by the search box);
  addresses `docs.html?lang=<en|fr>&page=<file name>#<section>`;
- `viewer.html`: the bench viewer, below, and the publications (the articles
  of `articles/`, later the research papers), shown as "Publications" in the
  menu.

The site reads the repository: a change of the docs, of the articles or of
the benchmark files is online once merged into `master`; only a change of
these pages, scripts or styles needs an upload.

## The bench viewer

It reads the bench files of voracious_radix_sort and draws them for humans.

The select at the top lists the bench files published in the repository
(every `.csv` under `resultsbenchs/` on the branch `master`, read through the
GitHub API and `raw.githubusercontent.com`, cached for the session), folders
newest first; the newest one opens by default. Your own files can still be
opened or dropped on the page: they appear as chips next to the select, and
the Machines view compares every file loaded.

The radio buttons at the top left switch to the **articles**: a page (dark by
default, light with the Theme button) with
every article of `articles/` (branch `master`) on the left and the one chosen
on the right, rendered by a small Markdown formatter of our own
(`js/markdown.js`: headings, paragraphs, emphasis, code, links, images, lists,
quotes, tables). Each article has a fixed address,
`viewer.html?article=<file name without .md>`, for example
`viewer.html?article=how_to_bench`; links between
articles stay in the page, links to other files of the repository open them
on GitHub.

Files read: the `.csv` written by `make bench` / `make bench-type` /
`make bench-records` (in `resultsbenchs/<machine>/`), and the older
`bench-cpu-*.txt` (same raw lines). The `.txt` next to a `.csv` is the
human report and holds no raw lines.

Views:
- **Overview**: every type × size, geometric mean of the ratio
  "other sort / reference" over the distributions, and the distributions won;
- **Curves**: ns per key, duration of one sort or ratio, per size, one line
  per sort (all distributions or one), hover for the values;
- **Heatmap**: distributions × sizes for one type, the losing cells in red with
  the winning sort;
- **Detail**: one type and one size, every sort on every distribution
  (duration and ratio), sortable columns;
- **Losses**: every cell where the reference loses beyond the noise (band and floor);
- **Noise band** (every page, ± 3 % by default): a ratio within ± N % of 1 is measurement
  noise: the cell turns light grey, counts neither as won nor as lost, and the
  share of cases judged equal is shown; so is a gap under a floor in ns per
  sort (2 ns by default), whatever its ratio: 10 % of 100 ns is not 10 % of a
  second (sorted or constant arrays sort in a few ns per thousand keys);
- **Sizes, distributions** (every page): any array size or distribution can be left out (the chips under the sorts);
- **Machines** (two files or more): the same type compared across machines;
- **Machine info**: CPU, caches, compiler, commit, failed checks.

The reference (v2 by default), the sort it is compared to (the best of the
others by default) and the sorts shown are chosen at the top. The loaded
files and the choices are kept in the browser (localStorage), nothing is
sent anywhere.

Files: `viewer.html`, `style.css`, `js/parse.js` (the file format),
`js/charts.js` (SVG charts, colour scale), `js/markdown.js` (the article
formatter), `js/articles.js` (the articles view), `js/app.js` (views).

Files of the other pages: `index.html`, `docs.html`, `site.css` (the links
between the pages, the docs, the home page), `js/docs.js`, `js/home.js`.
