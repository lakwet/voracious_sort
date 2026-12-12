// Home page: an address of the former single page (the bench viewer was
// index.html) still opens what it pointed to: any query goes on to
// viewer.html.
if (location.search) location.replace('viewer.html' + location.search + location.hash);
