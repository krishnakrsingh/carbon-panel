/* Carbon Panel service worker: cache hashed app assets, never the API.
   Always fetch the HTML shell and live endpoints from the network so updates
   and status changes are never masked by a stale cache. */
const CACHE_VERSION = 'carbon-v2';

self.addEventListener('install', (event) => {
  event.waitUntil(self.skipWaiting());
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE_VERSION).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (
    event.request.method !== 'GET' ||
    url.origin !== self.location.origin ||
    url.pathname.startsWith('/api/') ||
    url.pathname.startsWith('/mcp') ||
    ['/livez', '/healthz', '/readyz', '/status'].includes(url.pathname)
  ) {
    return; // network only: API, telemetry streams, uploads, health endpoints
  }

  const isShell =
    event.request.mode === 'navigate' ||
    url.pathname === '/' ||
    url.pathname.endsWith('index.html');

  if (isShell) {
    event.respondWith(
      fetch(event.request)
        .then((resp) => {
          if (resp.ok) {
            const copy = resp.clone();
            caches.open(CACHE_VERSION).then((cache) => cache.put(event.request, copy));
          }
          return resp;
        })
        .catch(() => caches.match(event.request))
    );
    return;
  }

  // Content-hashed assets: cache-first with network fallback.
  event.respondWith(
    caches.match(event.request).then((cached) => {
      if (cached) return cached;
      return fetch(event.request).then((resp) => {
        if (resp.ok) {
          const copy = resp.clone();
          caches.open(CACHE_VERSION).then((cache) => cache.put(event.request, copy));
        }
        return resp;
      });
    })
  );
});
