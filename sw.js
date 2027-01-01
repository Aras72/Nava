/* Nava web service worker — caches the app shell for instant launches and offline use. */
const CACHE_NAME = 'nava-web-v2.0.2';
const MODEL_CACHE_PREFIX = 'nava-models-';
const APP_SHELL = [
  './',
  './index.html',
  './app.css',
  './js/app.js',
  './js/nava-core.js',
  './js/engine-protocol.js',
  './js/engine-worker.js',
  './js/local-engines.js',
  './wasm/tinyasr.wasm',
  './wasm/tinytranslate.wasm',
  './manifest.webmanifest',
  './fonts/Vazirmatn-Regular.woff2',
  './fonts/Vazirmatn-Medium.woff2',
  './fonts/Vazirmatn-SemiBold.woff2',
  './icons/apple-touch-icon.png',
  './icons/icon-192.png',
  './icons/icon-512.png',
  './icons/icon-maskable-192.png',
  './icons/icon-maskable-512.png',
  './icons/favicon-32.png',
  './icons/favicon-64.png'
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME)
      .then((cache) => cache.addAll(APP_SHELL))
      .then(() => self.skipWaiting())
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      // Keep the downloaded model packs (nava-models-*) across app updates; drop only old shells.
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE_NAME && !k.startsWith(MODEL_CACHE_PREFIX)).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('message', (event) => {
  if (event.data && event.data.type === 'SKIP_WAITING') self.skipWaiting();
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  let url;
  try { url = new URL(request.url); } catch { return; }
  // Never touch cross-origin traffic (translation APIs, YouTube proxy, thumbnails).
  if (url.origin !== self.location.origin) return;

  // Model packs under /models/ are downloaded and cached by the page itself (nava-models-v1),
  // with byte progress and exact-size verification — keep them out of the app shell cache.
  if (url.pathname.includes('/models/')) return;

  // Page navigations: network first, fall back to the cached shell when offline.
  if (request.mode === 'navigate') {
    event.respondWith(
      fetch(request)
        .then((res) => {
          const copy = res.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put('./index.html', copy)).catch(() => {});
          return res;
        })
        .catch(() => caches.match(request).then((hit) => hit || caches.match('./index.html')))
    );
    return;
  }

  // Static same-origin assets: cache first, then update in the background.
  event.respondWith(
    caches.match(request).then((hit) => {
      const network = fetch(request)
        .then((res) => {
          if (res && res.ok && res.type === 'basic') {
            const copy = res.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(request, copy)).catch(() => {});
          }
          return res;
        })
        .catch(() => hit);
      return hit || network;
    })
  );
});
