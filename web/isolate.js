// A service worker that serves the page as one that may share memory between
// threads.
//
// Browsers give a page that only if its server sends two headers, and GitHub's
// sends none of a page's choosing. A page may put this between itself and its
// server, though, and it adds them. It keeps nothing: every request still goes
// to the server.
addEventListener('install', () => skipWaiting());
addEventListener('activate', (event) => event.waitUntil(clients.claim()));

addEventListener('fetch', (event) => {
  const { request } = event;
  if (new URL(request.url).origin !== location.origin) return;
  event.respondWith(
    fetch(request).then((answer) => {
      if (!answer.ok) return answer;
      const headers = new Headers(answer.headers);
      headers.set('Cross-Origin-Opener-Policy', 'same-origin');
      headers.set('Cross-Origin-Embedder-Policy', 'require-corp');
      headers.set('Cross-Origin-Resource-Policy', 'same-origin');
      return new Response(answer.body, {
        status: answer.status,
        statusText: answer.statusText,
        headers,
      });
    }),
  );
});
