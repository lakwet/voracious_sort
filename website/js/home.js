// Home page: an address of the former single page (the bench viewer was
// index.html) still opens what it pointed to: an article goes on to
// publications.html, any other query to viewer.html.
if (location.search) {
  const to = new URLSearchParams(location.search).has('article') ? 'publications.html' : 'viewer.html';
  location.replace(to + location.search + location.hash);
}
