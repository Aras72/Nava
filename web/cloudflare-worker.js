/**
 * Nava Web — free YouTube CORS proxy for Cloudflare Workers
 * ---------------------------------------------------------------------------
 * Nava Web (https://aras72.github.io/Nava/) runs entirely inside the browser, so on
 * iPhone Safari it cannot read YouTube watch/search pages or caption tracks directly:
 * YouTube sends no CORS headers. A VPN does not change that (the block is the browser's
 * CORS rule, not the network). This Worker is the small CORS-enabled hop Nava needs.
 *
 * Deploy (free Cloudflare plan, ~2 minutes):
 *   1. Open https://dash.cloudflare.com → Workers & Pages → Create → Create Worker,
 *      give it a name (for example `nava-yt`) and click Deploy.
 *   2. Click Edit code, replace the sample with this whole file, and click Deploy.
 *   3. In Nava Web open Settings → YouTube proxy URL and paste your Worker URL
 *      followed by `?url=`, e.g.
 *        https://nava-yt.<your-subdomain>.workers.dev/?url=
 *   4. Tap Save, then Test. It should say “Reachable ✓ — YouTube responded through the proxy.”
 *
 * Safety: this is NOT an open proxy.
 *   - Only the YouTube hosts in ALLOWED_HOSTS are ever fetched; any other host is 403.
 *   - CORS is granted only to https://aras72.github.io (set the ALLOWED_ORIGIN
 *     environment variable in the Worker settings to a comma-separated list to test
 *     from another origin, e.g. http://localhost:8080).
 *   - GET, HEAD and OPTIONS are accepted for every allowlisted host. POST is accepted
 *     only for the InnerTube paths in ALLOWED_POST_PATHS (youtubei/v1/player), with a
 *     small JSON body; request cookies and credentials are never forwarded.
 *
 * v2 (Nava Web web-v2.0.1) — why POST is needed:
 *   YouTube's web watch page now returns caption track URLs carrying `&exp=xpe`, which
 *   answer HTTP 200 with an EMPTY body unless a player-minted proof-of-origin token
 *   (`&pot=`) is attached. The same caption tracks requested through the InnerTube
 *   `youtubei/v1/player` endpoint as the ANDROID app client do NOT carry `exp=xpe`, so a
 *   plain GET of those URLs returns the real captions. Nava Web therefore POSTs the tiny
 *   player request to https://www.youtube.com/youtubei/v1/player through this Worker.
 *   If your Worker was deployed from the v1 file (GET only), captions will fail with
 *   “proxy returned HTTP 405” — paste this file over the old code in the Cloudflare
 *   dashboard and click Deploy once; the proxy URL stays the same.
 */

export const DEFAULT_ALLOWED_ORIGIN = 'https://aras72.github.io';

/** The only target hosts this proxy will ever fetch. Exact host match, no wildcards. */
export const ALLOWED_HOSTS = Object.freeze([
  'youtube.com',
  'www.youtube.com',
  'm.youtube.com',
  'music.youtube.com',
  'youtu.be',
  'i.ytimg.com'
]);

const ALLOWED_HOST_SET = new Set(ALLOWED_HOSTS);

/**
 * InnerTube JSON paths that additionally accept POST (method override allowed).
 * Everything else stays GET/HEAD only, and the host must still be in ALLOWED_HOSTS.
 */
export const ALLOWED_POST_HOSTS = Object.freeze(['youtube.com', 'www.youtube.com', 'm.youtube.com', 'music.youtube.com']);
const ALLOWED_POST_HOST_SET = new Set(ALLOWED_POST_HOSTS);
export const ALLOWED_POST_PATHS = Object.freeze(['/youtubei/v1/player']);
/** Largest POST body relayed upstream (the InnerTube player request is ~300 bytes). */
export const MAX_POST_BODY_BYTES = 16 * 1024;

/** A realistic iPhone Safari User-Agent so YouTube serves its normal HTML pages. */
export const BROWSER_USER_AGENT = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1';

export const DEFAULT_ACCEPT_LANGUAGE = 'en-US,en;q=0.9,fa;q=0.8';

const HOP_BY_HOP = new Set([
  'connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
  'te', 'trailer', 'transfer-encoding', 'upgrade'
]);

// Response headers that must not be relayed as-is: hop-by-hop headers, cookies, and
// length/encoding headers that no longer match the body once Cloudflare has decoded it.
const STRIPPED_RESPONSE_HEADERS = new Set([
  ...HOP_BY_HOP, 'set-cookie', 'set-cookie2', 'content-encoding', 'content-length'
]);

const NULL_BODY_STATUSES = new Set([101, 204, 205, 304]);

/** Origins allowed to read this proxy's responses (env.ALLOWED_ORIGIN overrides). */
export function allowedOrigins(env = {}) {
  const raw = String((env && env.ALLOWED_ORIGIN) || '').trim();
  const list = (raw || DEFAULT_ALLOWED_ORIGIN)
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  return list.length ? list : [DEFAULT_ALLOWED_ORIGIN];
}

/** CORS headers for a request. Only a matching allowed origin is echoed back. */
export function corsHeaders(request, env = {}) {
  const list = allowedOrigins(env);
  const origin = request && request.headers ? String(request.headers.get('Origin') || '') : '';
  const allow = origin && list.includes(origin) ? origin : list[0];
  return {
    'Access-Control-Allow-Origin': allow,
    'Access-Control-Allow-Methods': 'GET, HEAD, POST, OPTIONS',
    'Access-Control-Allow-Headers': 'Content-Type, Range',
    'Access-Control-Expose-Headers': 'Content-Type, Content-Range, Accept-Ranges, Content-Disposition',
    'Access-Control-Max-Age': '86400',
    Vary: 'Origin'
  };
}

/**
 * Validate the `?url=` target. Returns { ok: true, target } or { ok: false, status, error }.
 * Only https/http URLs on an exact ALLOWED_HOSTS host are accepted; everything else is
 * rejected (403 for a foreign host, 400 for a missing or malformed URL).
 */
export function validateTarget(rawUrl) {
  const raw = String(rawUrl ?? '').trim();
  if (!raw) return { ok: false, status: 400, error: 'Missing ?url= target' };
  let target;
  try {
    target = new URL(raw);
  } catch {
    return { ok: false, status: 400, error: 'Invalid target URL' };
  }
  if (target.protocol !== 'https:' && target.protocol !== 'http:') {
    return { ok: false, status: 400, error: 'Only http(s) target URLs are allowed' };
  }
  if (target.username || target.password) {
    return { ok: false, status: 400, error: 'Credentials in the target URL are not allowed' };
  }
  const host = target.hostname.toLowerCase().replace(/\.$/, '');
  if (!ALLOWED_HOST_SET.has(host)) {
    return { ok: false, status: 403, error: `Host not allowed: ${host || '(empty)'}` };
  }
  if (target.port && target.port !== '80' && target.port !== '443') {
    return { ok: false, status: 403, error: 'Non-standard ports are not allowed' };
  }
  if (target.protocol === 'http:') target.protocol = 'https:';
  return { ok: true, target };
}

/** Headers sent upstream: browser-like defaults plus the few safe request headers. */
export function buildUpstreamHeaders(request, env = {}) {
  const headers = new Headers();
  headers.set('User-Agent', BROWSER_USER_AGENT);
  headers.set('Accept', 'text/html,application/xhtml+xml,application/json,text/xml;q=0.9,*/*;q=0.8');
  headers.set('Accept-Language', String((env && env.ACCEPT_LANGUAGE) || DEFAULT_ACCEPT_LANGUAGE));
  const src = request && request.headers ? request.headers : null;
  if (src) {
    const range = src.get('Range');
    if (range) headers.set('Range', range);
    const inm = src.get('If-None-Match');
    if (inm) headers.set('If-None-Match', inm);
  }
  return headers;
}

/** True when this method + validated target may be relayed as a POST. */
export function isPostAllowed(target) {
  if (!target) return false;
  const host = String(target.hostname || '').toLowerCase().replace(/\.$/, '');
  if (!ALLOWED_POST_HOST_SET.has(host)) return false;
  return ALLOWED_POST_PATHS.includes(String(target.pathname || ''));
}

/** Response headers relayed from upstream, minus hop-by-hop/cookie headers, plus CORS. */
export function buildResponseHeaders(upstream, request, env = {}) {
  const headers = new Headers();
  const source = upstream && upstream.headers;
  if (source && typeof source.forEach === 'function') {
    source.forEach((value, key) => {
      const k = String(key).toLowerCase();
      if (STRIPPED_RESPONSE_HEADERS.has(k)) return;
      if (k.startsWith('access-control-')) return; // our own CORS policy replaces theirs
      try { headers.append(key, value); } catch { /* skip a header Headers rejects */ }
    });
  }
  if (!headers.has('content-type')) headers.set('content-type', 'text/plain; charset=utf-8');
  const cors = corsHeaders(request, env);
  for (const key of Object.keys(cors)) headers.set(key, cors[key]);
  return headers;
}

function errorResponse(status, message, cors, extraHeaders = {}) {
  return new Response(JSON.stringify({ error: message }), {
    status,
    headers: {
      'content-type': 'application/json; charset=utf-8',
      ...cors,
      ...extraHeaders
    }
  });
}

/**
 * Worker entry point. Testable under Node: pass `deps.fetchImpl` to stub the upstream.
 *
 *   GET https://<worker>/?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3D...
 */
export async function handleRequest(request, env = {}, deps = {}) {
  const cors = corsHeaders(request, env);
  const method = String((request && request.method) || 'GET').toUpperCase();

  if (method === 'OPTIONS') {
    return new Response(null, { status: 204, headers: cors });
  }
  const isGet = method === 'GET' || method === 'HEAD';
  const isPost = method === 'POST';
  if (!isGet && !isPost) {
    return errorResponse(405, 'Method not allowed', cors, { Allow: 'GET, HEAD, POST, OPTIONS' });
  }

  let requestUrl;
  try {
    requestUrl = new URL(request.url);
  } catch {
    return errorResponse(400, 'Invalid request URL', cors);
  }

  const check = validateTarget(requestUrl.searchParams.get('url'));
  if (!check.ok) return errorResponse(check.status, check.error, cors);

  if (isPost && !isPostAllowed(check.target)) {
    return errorResponse(405, 'POST is only allowed for YouTube InnerTube player requests', cors, { Allow: 'GET, HEAD, OPTIONS' });
  }

  let postBody = null;
  if (isPost) {
    let raw = '';
    try {
      raw = await request.text();
    } catch {
      return errorResponse(400, 'Unreadable request body', cors);
    }
    if (raw.length > MAX_POST_BODY_BYTES) return errorResponse(413, 'Request body too large', cors);
    let parsed;
    try { parsed = JSON.parse(raw); } catch { parsed = null; }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return errorResponse(400, 'POST body must be a JSON object', cors);
    }
    postBody = raw;
  }

  const fetchImpl = deps.fetchImpl || globalThis.fetch;
  if (typeof fetchImpl !== 'function') return errorResponse(500, 'No fetch implementation', cors);

  const init = {
    method,
    headers: buildUpstreamHeaders(request, env),
    redirect: 'follow'
  };
  if (postBody != null) {
    init.headers.set('Content-Type', 'application/json');
    init.body = postBody;
  }
  if (env && env.CACHE_TTL) {
    const ttl = Number(env.CACHE_TTL);
    if (Number.isFinite(ttl) && ttl >= 0) init.cf = { cacheTtl: ttl, cacheEverything: true };
  }

  let upstream;
  try {
    upstream = await fetchImpl(check.target.toString(), init);
  } catch (e) {
    return errorResponse(502, `Upstream fetch failed: ${e && e.message ? e.message : e}`, cors);
  }

  const headers = buildResponseHeaders(upstream, request, env);
  const noBody = method === 'HEAD' || NULL_BODY_STATUSES.has(upstream.status);
  return new Response(noBody ? null : upstream.body, {
    status: upstream.status,
    statusText: upstream.statusText || '',
    headers
  });
}

export default {
  async fetch(request, env = {}) {
    return handleRequest(request, env);
  }
};
