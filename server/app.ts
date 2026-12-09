import fastify from 'fastify';
import type { FastifyInstance } from 'fastify';
import fastifyWebsocket from '@fastify/websocket';
import fastifyStatic from '@fastify/static';
import fastifyMultipart from '@fastify/multipart';
import path from 'path';
import { fileURLToPath } from 'url';
import crypto from 'crypto';
import fs from 'fs';
import os from 'os';
import { resolveUploadTokenUser } from './uploadTokens.js';
import { restAuthRegister, restAuthLogin } from './restAuth.js';
import { existsSync } from 'fs';
import { handleConnection, startHeartbeatCheck, getTotalConnections, flushSessionWrites, terminateAllConnections } from './handlers.js';
import { getVapidPublicKey } from './push.js';
import { initializeDatabase, getMediaDir, getAvatarDir, getUserProfile, closeDatabase, getDataDir, savePushSubscription, removePushSubscription, stripDmSenderMetadata } from './database.js';
import {
  UPLOAD_RATE_LIMIT,
  UPLOAD_RATE_WINDOW,
  MAX_UPLOAD_SIZE,
  MAX_TOTAL_CONNECTIONS,
  MEDIA_RATE_LIMIT,
  MEDIA_RATE_WINDOW,
  MAX_MEDIA_STREAM,
  MAX_WS_PAYLOAD_SIZE,
  MAX_CONCURRENT_UPLOADS,
  UPLOAD_DAILY_BYTES,
  TRUSTED_PROXY_HOPS,
} from './constants.js';
import https from 'https';
import http from 'http';
import type { Readable } from 'stream';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

const MIME_RE = /^(image|video)\/[a-z0-9.+-]+$/i;

/** A bare host, optionally with a port - nothing that could smuggle directives into a header. */
const SAFE_HOST_RE = /^[a-z0-9]([a-z0-9.-]*[a-z0-9])?(:\d{1,5})?$/i;

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

const AVATAR_MIME: Record<string, string> = {
  png: 'image/png',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  gif: 'image/gif',
};

/**
 * Whether a forwarding header may be believed, and by how much.
 *
 * Only ever on TRUST_PROXY. It used to be inferred from a loopback peer, which is true of a same-host
 * tunnel and also of anything else that happens to bind the port - see `proxyHeadersTrusted` in
 * handlers.ts for why that let a client choose its own address.
 *
 * As a function rather than a number on purpose: Fastify 5 turns a bare hop count into "trust nothing",
 * because hop-count trust cannot validate the immediate peer. Expressing it as a trust function gets the
 * hop count behaviour, and `x-forwarded-for` is then read from the right for that many entries - the same
 * rule `getClientIp` applies, so `req.ip` and the address the socket handlers key their limits on cannot
 * drift apart.
 */
function trustProxySetting(): boolean | ((address: string, hop: number) => boolean) {
  if (!/^(1|true|yes)$/i.test(process.env.TRUST_PROXY || '')) return false;
  const hops = Math.max(1, TRUSTED_PROXY_HOPS);
  return (_address: string, hop: number) => hop < hops;
}

const uploadRateMap = new Map<string, { count: number; resetAt: number }>();
const mediaRateMap = new Map<string, { count: number; resetAt: number }>();
const uploadBytesMap = new Map<string, { bytes: number; resetAt: number }>();
const uploadsInFlight = new Map<string, number>();

setInterval(() => {
  const now = Date.now();
  for (const [ip, entry] of uploadRateMap) {
    if (now > entry.resetAt) uploadRateMap.delete(ip);
  }
  for (const [ip, entry] of mediaRateMap) {
    if (now > entry.resetAt) mediaRateMap.delete(ip);
  }
  // A day-long window, so the sweep runs hourly rather than on the same minute boundary as everything else.
  for (const [uid, entry] of uploadBytesMap) {
    if (now > entry.resetAt) uploadBytesMap.delete(uid);
  }
}, 60_000);

function checkUploadRate(key: string): boolean {
  const now = Date.now();
  const entry = uploadRateMap.get(key);
  if (!entry || now > entry.resetAt) {
    uploadRateMap.set(key, { count: 1, resetAt: now + UPLOAD_RATE_WINDOW });
    return true;
  }
  if (entry.count >= UPLOAD_RATE_LIMIT) return false;
  entry.count++;
  return true;
}

function checkMediaRate(key: string): boolean {
  const now = Date.now();
  const entry = mediaRateMap.get(key);
  if (!entry || now > entry.resetAt) {
    mediaRateMap.set(key, { count: 1, resetAt: now + MEDIA_RATE_WINDOW });
    return true;
  }
  if (entry.count >= MEDIA_RATE_LIMIT) return false;
  entry.count++;
  return true;
}

/**
 * Takes one of this account's upload slots, or refuses.
 *
 * `UPLOAD_RATE_LIMIT` counts requests and `MAX_UPLOAD_SIZE` is a gigabyte, so a hundred and twenty requests
 * inside a minute meant a hundred and twenty concurrent gigabyte temp files under os.tmpdir() and a hundred
 * and twenty concurrent fifteen-minute sockets to the media host - from a single sign-in, on a path whose only
 * credential is the token the handshake hands out. The slot is per resolved user rather than per address, so
 * one account cannot hand its allowance to another and a shared network is not affected.
 *
 * Released in a `finally` around the storage step, so a client that hangs up or whose upstream refuses still
 * gives the slot back.
 */
function claimUploadSlot(userId: string): boolean {
  if (process.env.DISABLE_RATE_LIMITS === '1') return true;
  const inFlight = uploadsInFlight.get(userId) || 0;
  if (inFlight >= MAX_CONCURRENT_UPLOADS) return false;
  uploadsInFlight.set(userId, inFlight + 1);
  return true;
}

function releaseUploadSlot(userId: string): void {
  const inFlight = uploadsInFlight.get(userId) || 0;
  if (inFlight <= 1) uploadsInFlight.delete(userId);
  else uploadsInFlight.set(userId, inFlight - 1);
}

/**
 * Charges bytes against this account's day, or refuses.
 *
 * Nothing counted bytes before: `UPLOAD_RATE_LIMIT` is a request count, so an account that sent one request
 * a minute for an hour spent an hour of somebody else's bandwidth and disk for exactly the same allowance as
 * somebody who sent a dozen photographs. Called with the size that was actually received, after the cap on
 * size has already been enforced, so nothing is charged for a request that was refused.
 */
function chargeUploadBytes(userId: string, size: number): boolean {
  if (process.env.DISABLE_RATE_LIMITS === '1') return true;
  const now = Date.now();
  const entry = uploadBytesMap.get(userId);
  const windowEnd = new Date(now);
  windowEnd.setUTCHours(24, 0, 0, 0);
  if (!entry || now > entry.resetAt) {
    uploadBytesMap.set(userId, { bytes: size, resetAt: windowEnd.getTime() });
    return true;
  }
  if (entry.bytes + size > UPLOAD_DAILY_BYTES) return false;
  entry.bytes += size;
  return true;
}

function sanitizeFilename(name: string): string {
  return name.replace(/[\x00-\x1f\x7f/\\"]/g, '').slice(0, 128) || 'upload';
}

function resolveUploadUser(req: any): string | null {
  return resolveUploadTokenUser(req.headers?.['x-wn-upload-token'])
    ?? resolveUploadTokenUser((req.query as any)?.t);
}

function resolveUploadRateKey(req: any): string {
  // The token arrives in a header for uploads, but media is fetched by <img> and <video>, which cannot
  // carry one. Without reading it from the query string as well, every media request fell back to the
  // address, which put a whole family or office on one shared counter.
  const userId = resolveUploadUser(req);
  if (userId) return 'user:' + userId;
  // anonymous callers fall back to the address, which is all we know about them
  return 'ip:' + (req.ip || req.socket?.remoteAddress || 'unknown');
}

function getMediaBase(): URL {
  return new URL(process.env.MEDIA_BASE_URL || 'https://img.n1ko.dev');
}

function loadHttpsOptions(): { key: Buffer; cert: Buffer } | null {
  const keyPath = process.env.TLS_KEY || process.env.HTTPS_KEY;
  const certPath = process.env.TLS_CERT || process.env.HTTPS_CERT;
  if (!keyPath || !certPath) return null;
  try {
    return { key: fs.readFileSync(keyPath), cert: fs.readFileSync(certPath) };
  } catch (e) {
    console.error('Failed to load TLS certificates:', (e as Error).message);
    return null;
  }
}

export function createApp(clientDir?: string) {
  const trustProxy = trustProxySetting();
  const app = fastify({ logger: false, trustProxy });
  let mediaHost = 'img.n1ko.dev';
  try { mediaHost = getMediaBase().host; } catch {}

  app.addHook('onRequest', async (req, reply) => {
    reply.header('X-Content-Type-Options', 'nosniff');
    reply.header('X-Frame-Options', 'DENY');
    // X-XSS-Protection is deliberately absent. It has been deprecated for years, every modern browser
    // ignores it, and the filter it used to switch on has itself been a source of vulnerabilities.
    reply.header('Referrer-Policy', 'no-referrer');
    reply.header('Permissions-Policy', 'camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()');
    reply.header('Cross-Origin-Opener-Policy', 'same-origin');
    reply.header('Cross-Origin-Resource-Policy', 'same-site');
    if (req.protocol === 'https' || req.headers['x-forwarded-proto'] === 'https') {
      reply.header('Strict-Transport-Security', 'max-age=31536000; includeSubDomains');
    }
    const host = req.headers.host || 'localhost';
    // `X-Real-IP` is deliberately NOT promoted into `x-forwarded-for` here.
    //
    // It did look like a tidy way to make both paths read one value: the websocket handler prefers
    // `X-Real-IP`, and two answers to "where did this come from" is how a rate limit ends up keyed on one
    // thing while an operator reads another. But promoting it means a header the *client* chooses becomes
    // the entire chain that `req.ip` is derived from, and a client chooses it freely.
    //
    // `trustProxy: true` already reads `x-forwarded-for` from the right, which is what a real proxy appends
    // to and a client cannot reach past. `X-Real-IP` has no such property: Caddy, Traefik, cloudflared and
    // most hosting panels do not set it at all, so the client's own value passes straight through, and
    // `deploy.sh` ships `TRUST_PROXY=1` by default. That made every per-address limit in this file - media
    // rate, connections per address, auth attempts, registrations - a header the caller rotates at will.
    //
    // Unifying the two readings is still worth having, and `server/handlers.ts` does it the safe way: the
    // websocket path only believes `X-Real-IP` when it agrees with the rightmost `X-Forwarded-For` entry.
    const configured = (process.env.PUBLIC_HOST || '').replace(/^https?:\/\//, '').replace(/\/.*$/, '');
    const cspHost = SAFE_HOST_RE.test(configured) ? configured : (SAFE_HOST_RE.test(host) ? host : 'localhost');
    // The websocket scheme follows the one the page itself arrived on. Listing `ws:` unconditionally left
    // a plaintext socket permitted on an encrypted deployment, which is one misdirected request away
    // from being used.
    const secure = req.protocol === 'https' || req.headers['x-forwarded-proto'] === 'https';
    const wsScheme = secure ? 'wss:' : 'ws:';
    // This header, not the one in `src-tauri/tauri.conf.json`, is what the desktop shell actually runs under.
    //
    // Tauri's `security.csp` is only consulted for the custom protocol, which serves a *local* frontendDist.
    // This one points at a remote host, so the webview navigates straight there and the custom protocol is
    // never involved - making the whole CSP block in `tauri.conf.json` inert. It is left in place because it
    // documents the intent and because it takes effect the moment the shell is pointed at a local build;
    // changing it here would fix nothing, and someone "fixing" the config would be fixing the wrong file.
    //
    // `frame-src 'none'` is present and `frame-ancestors` alone was not enough: the first stops this page
    // embedding anything, the second only stops this page being embedded. A messenger has no use for either
    // direction, and a framing primitive against a page that renders conversation is worth not having.
    //
    // `http://${mediaHost}` is deliberately kept: it is what `MEDIA_STORAGE=local` serves over loopback, and
    // the alternative breaks self-hosting for a media URL that is ciphertext anyway - substituting it yields
    // a decryption failure, not a read.
    reply.header('Content-Security-Policy', `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://${mediaHost} http://${mediaHost}; media-src 'self' blob: https://${mediaHost} http://${mediaHost}; connect-src 'self' ${wsScheme}//${cspHost}; frame-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'; font-src 'self'`);
    const origin = req.headers.origin;
    if (origin) {
      let allowedHost = '';
      try {
        allowedHost = new URL(origin).host;
      } catch {
        allowedHost = '';
      }
      if (allowedHost && allowedHost === host) {
        reply.header('Access-Control-Allow-Origin', origin);
        reply.header('Access-Control-Allow-Methods', 'GET, POST, OPTIONS');
        reply.header('Access-Control-Allow-Headers', 'Content-Type');
      }
    }
    reply.header('Vary', 'Origin');
  });

  app.register(fastifyWebsocket, { options: { maxPayload: MAX_WS_PAYLOAD_SIZE } });
  app.register(fastifyMultipart, { limits: { fileSize: MAX_UPLOAD_SIZE, files: 1, fields: 0, parts: 1 } });

  // The streamed upload route posts the encrypted attachment as the request body, which fastify
  // refuses by default because it has no idea what to do with an unparsed octet stream. Passing the
  // stream through untouched is the point: anything that read it into memory here would defeat the
  // reason the route exists.
  app.addContentTypeParser('application/octet-stream', (_req, payload, done) => {
    done(null, payload);
  });

  const resolvedClientDir = clientDir || path.join(__dirname, '../dist/client');
  app.register(fastifyStatic, {
    root: resolvedClientDir,
    prefix: '/',
    wildcard: true,

    setHeaders(res, filePath) {
      // Before the extension match, because the extension match catches it. `/sw.js` is the service worker
      // script, and it was being served `immutable, max-age=1 year` behind the reverse proxy - which means a
      // fix to the worker could never be delivered to a browser that had already installed it, however many
      // times it was published. `public/sw.js` depends on being re-fetched too: its whole job is rotating a
      // cache name so a new build is picked up, and a worker is never evicted by the cache rules written for
      // static assets. So it is denied the year and given `no-cache`, like the HTML.
      if (/(^|[\\/])sw\.js$/.test(filePath)) {
        res.header('Cache-Control', 'no-cache');
        return;
      }
      if (/\.(js|mjs|css|woff2?|png|jpg|jpeg|gif|webp|svg|ico)$/i.test(filePath)) {
        res.header('Cache-Control', 'public, max-age=31536000, immutable');
      } else {
        res.header('Cache-Control', 'no-cache');
      }
    },
  });

  app.get('/health', async () => ({ status: 'ok' }));

  app.post('/api/auth/register', async (req, reply) => restAuthRegister(req, reply));
  app.post('/api/auth/login', async (req, reply) => restAuthLogin(req, reply));

  app.get('/api/vapid-public-key', async () => {
    const key = getVapidPublicKey();
    if (!key) {
      return { error: 'VAPID key not available' };
    }
    return { publicKey: key };
  });

  app.post('/api/push-subscribe', async (req, reply) => {
    const { endpoint, p256dhKey, authKey, deviceId } = req.body as any;
    if (!endpoint || !p256dhKey || !authKey) {
      return reply.code(400).send({ error: 'Missing subscription fields' });
    }
    // Use a temporary userId from query or header; in production this comes from auth
    const userId = (req.query as any).userId || (req.headers['x-user-id'] as string) || 'anonymous';
    await savePushSubscription(userId, deviceId || 'unknown', endpoint, p256dhKey, authKey);
    return { ok: true };
  });

  app.post('/api/push-unsubscribe', async (_req, _reply) => {
    const { deviceId } = _req.body as any;
    const userId = (_req.query as any).userId || (_req.headers['x-user-id'] as string) || 'anonymous';
    await removePushSubscription(userId, deviceId || 'unknown');
    return { ok: true };
  });

  app.get('/api/avatar/:id', async (req, reply) => {
    const id = (req.params as any).id || '';
    if (!UUID_RE.test(id)) return reply.code(400).send({ error: 'Invalid user id' });
    const prof = await getUserProfile(id);
    if (!prof || !prof.avatarExt) return reply.code(404).send({ error: 'Not found' });
    const mime = AVATAR_MIME[prof.avatarExt];
    if (!mime) return reply.code(404).send({ error: 'Not found' });
    const fp = path.join(getAvatarDir(), id);
    if (!existsSync(fp)) return reply.code(404).send({ error: 'Not found' });
    const buf = await fs.promises.readFile(fp);
    return reply
      .header('Content-Type', mime)
      .header('Cache-Control', 'public, max-age=86400')
      .send(buf);
  });

  app.get('/api/sticker/packs', async (req, reply) => {
    const stickersDir = path.join(getDataDir(), 'stickers');
    const packs: any[] = [];
    try {
      for (const entry of fs.readdirSync(stickersDir, { withFileTypes: true })) {
        if (!entry.isDirectory()) continue;
        const manifestPath = path.join(stickersDir, entry.name, 'manifest.json');
        try {
          const raw = fs.readFileSync(manifestPath, 'utf-8');
          const parsed = JSON.parse(raw) as { name?: string; emoji?: string; stickers?: string[] };
          packs.push({
            id: entry.name,
            name: parsed.name || entry.name,
            emoji: parsed.emoji || '📦',
            stickers: parsed.stickers || [],
          });
        } catch {
          packs.push({ id: entry.name, name: entry.name, emoji: '📦', stickers: [] });
        }
      }
    } catch {
      // директории нет — пустой список
    }
    return reply.send({ packs });
  });

  app.get('/api/sticker/:pack/*', async (req, reply) => {
    const pack = (req.params as any).pack || '';
    const file = (req.params as any)[0] || '';
    if (!/^[a-z0-9_-]+$/.test(pack)) return reply.code(400).send({ error: 'Invalid pack' });
    if (!/^[\w.-]+\.(png|jpg|jpeg|gif|webp)$/i.test(file)) return reply.code(400).send({ error: 'Invalid file' });
    const stickersDir = path.join(getDataDir(), 'stickers');
    const fp = path.join(stickersDir, pack, file);
    if (!existsSync(fp)) return reply.code(404).send({ error: 'Not found' });
    const ext = file.split('.').pop() ?? '';
    const mime: Record<string, string> = {
      png: 'image/png',
      jpg: 'image/jpeg',
      jpeg: 'image/jpeg',
      gif: 'image/gif',
      webp: 'image/webp',
    };
    return reply
      .header('Content-Type', mime[ext] || 'application/octet-stream')
      .header('Cache-Control', 'public, max-age=86400, immutable')
      .send(await fs.promises.readFile(fp));
  });

  /**
   * Streams a stored attachment out.
   *
   * It used to be read whole into a buffer and handed over with `send`. The ceiling on an attachment is
   * a gigabyte, this route needs no token - reading stays open, because an <img> cannot carry one - so a
   * single unauthenticated request was enough to make the process allocate a gigabyte. It goes out in
   * chunks now, and a Range header is honoured so seeking in a video does not restart from the
   * beginning, which is what makes a <video> element usable at all.
   */
  async function streamStoredMedia(req: any, reply: any, fp: string): Promise<any> {
    let stat: fs.Stats;
    try {
      stat = await fs.promises.stat(fp);
      if (!stat.isFile()) return reply.code(404).send({ error: 'Not found' });
    } catch {
      return reply.code(404).send({ error: 'Not found' });
    }

    const size = stat.size;
    const range = typeof req.headers?.range === 'string' ? req.headers.range : '';
    const match = /^bytes=(\d*)-(\d*)$/.exec(range.trim());

    // The range is settled before the content type is set. Once it has been, fastify no longer
    // serialises an object for this reply, and a refusal sent as `{error: ...}` comes back as a 500
    // about an invalid payload rather than the status that was meant.
    let start = 0;
    let end = size - 1;
    let partial = false;
    if (match && (match[1] || match[2])) {
      if (match[1] === '') {
        // a suffix range: the last N bytes
        const suffix = Number(match[2]);
        if (!Number.isFinite(suffix) || suffix <= 0) {
          reply.header('Content-Range', `bytes */${size}`);
          return reply.code(416).type('text/plain').send('Range not satisfiable');
        }
        start = Math.max(0, size - suffix);
      } else {
        start = Number(match[1]);
        end = match[2] === '' ? size - 1 : Number(match[2]);
      }
      if (!Number.isFinite(start) || !Number.isFinite(end) || start > end || start >= size) {
        reply.header('Content-Range', `bytes */${size}`);
        return reply.code(416).type('text/plain').send('Range not satisfiable');
      }
      if (end >= size) end = size - 1;
      partial = true;
    }

    reply.header('Content-Type', 'application/octet-stream');
    reply.header('Accept-Ranges', 'bytes');
    reply.header('Cache-Control', 'public, max-age=86400');
    reply.header('X-Content-Type-Options', 'nosniff');

    if (partial) {
      reply.code(206);
      reply.header('Content-Range', `bytes ${start}-${end}/${size}`);
      reply.header('Content-Length', String(end - start + 1));
      return reply.send(fs.createReadStream(fp, { start, end }));
    }

    reply.header('Content-Length', String(size));
    return reply.send(fs.createReadStream(fp));
  }

  app.get('/api/media', async (req, reply) => {
    if (!checkMediaRate(resolveUploadRateKey(req))) {
      return reply.code(429).send({ error: 'Rate limit' });
    }
    const url = (req.query as any).url;
    if (!url || typeof url !== 'string') return reply.code(400).send({ error: 'Missing url' });

    if (url.startsWith('/media/')) {
      const id = path.basename(url);
      if (!/^[a-f0-9]{32}$/.test(id)) return reply.code(400).send({ error: 'Invalid media id' });
      const fp = path.join(getMediaDir(), id);
      if (!existsSync(fp)) return reply.code(404).send({ error: 'Not found' });
      return streamStoredMedia(req, reply, fp);
    }

    let parsed: URL;
    try {
      parsed = new URL(url);
    } catch {
      return reply.code(400).send({ error: 'Invalid URL' });
    }

    const allowed = getMediaBase();
    if (parsed.protocol !== allowed.protocol || parsed.hostname !== allowed.hostname || parsed.port !== allowed.port) {
      return reply.code(403).send({ error: 'Forbidden' });
    }

    const hijacked = reply.hijack();
    const raw = hijacked.raw;

    const lib = parsed.protocol === 'https:' ? https : http;
    const proxyReq = lib.get(url, {
      headers: { 'User-Agent': 'WhisperNet' },
      timeout: 15000,
    }, (proxyRes) => {
      const proxyResCt = proxyRes.headers['content-type'] || 'application/octet-stream';
      const MEDIA_CT_ALLOW_RE = /^(image\/(png|jpeg|jpg|webp|gif)|video\/(mp4|webm|quicktime)|audio\/(mpeg|mp4|ogg|wav|webm)|application\/octet-stream)\b/i;
      if (!MEDIA_CT_ALLOW_RE.test(proxyResCt)) {
        proxyRes.destroy();
        try { raw.writeHead(415); raw.end('Unsupported media type'); } catch {}
        return;
      }

      const contentLength = parseInt(proxyRes.headers['content-length'] || '0', 10);
      if (contentLength > MAX_MEDIA_STREAM) {
        proxyRes.destroy();
        try { raw.writeHead(413); raw.end('Too large'); } catch {}
        return;
      }

      let totalBytes = 0;
      const MAX_RESPONSE = MAX_MEDIA_STREAM;

      raw.writeHead(proxyRes.statusCode || 502, {
        'Content-Type': proxyResCt,
        'Cache-Control': 'public, max-age=86400',
        'X-Content-Type-Options': 'nosniff',
        'Content-Security-Policy': "default-src 'none'; sandbox",
        'Content-Disposition': 'inline',
      });

      proxyRes.on('data', (chunk) => {
        totalBytes += chunk.length;
        if (totalBytes > MAX_RESPONSE) {
          proxyRes.destroy();
          try { raw.end(); } catch {}
          return;
        }
        raw.write(chunk);
      });

      proxyRes.on('end', () => { try { raw.end(); } catch {} });
    });

    proxyReq.on('error', () => { try { raw.writeHead(502); raw.end('Proxy error'); } catch {} });
    proxyReq.setTimeout(15000, () => { proxyReq.destroy(); try { raw.writeHead(504); raw.end('Timeout'); } catch {} });
    return reply;
  });

  /**
   * Everything that happens once the bytes are safely on disk: kept locally, or handed to the media
   * host. Shared by the multipart and the streamed route so a large encrypted attachment and a small
   * picture are stored in exactly the same way, and neither is ever held in memory to do it.
   */
  async function storeTempUpload(
    reply: any,
    tmpPath: string,
    size: number,
    rawName: string,
    mimeType: string
  ): Promise<void> {
    const cleanup = () => { try { fs.unlinkSync(tmpPath); } catch { /* already gone */ } };

    try {
      if ((process.env.MEDIA_STORAGE || 'remote') === 'local') {
        const id = crypto.randomBytes(16).toString('hex');
        await fs.promises.copyFile(tmpPath, path.join(getMediaDir(), id));
        reply.send({ url: '/media/' + id });
        return;
      }

      const boundary = '----FormBoundary' + crypto.randomUUID();
      const fileName = sanitizeFilename((rawName || 'upload').replace(/\.[a-z0-9]{1,5}$/i, '')) + '.bin';
      const head = Buffer.from(`--${boundary}\r\nContent-Disposition: form-data; name="file"; filename="${fileName}"\r\nContent-Type: ${mimeType}\r\n\r\n`);
      const tail = Buffer.from(`\r\n--${boundary}--\r\n`);
      const contentLength = head.length + size + tail.length;

      await new Promise<void>((resolve) => {
        const uploadUrl = new URL('/upload', getMediaBase());
        const lib = uploadUrl.protocol === 'https:' ? https : http;
        let answered = false;
        const respond = (code: number, body: Record<string, unknown>) => {
          if (answered) return;
          answered = true;
          try { reply.code(code).send(body); } catch { /* the client is already gone */ }
          resolve();
        };
        const req2 = lib.request(uploadUrl, {
          method: 'POST',
          headers: {
            'Content-Type': `multipart/form-data; boundary=${boundary}`,
            'Content-Length': contentLength,
            'User-Agent': 'WhisperNet',
          },
          timeout: 15 * 60 * 1000,
        }, (res) => {
          let resBody = '';
          let resBytes = 0;
          const MAX_UPLOAD_RESPONSE = 64 * 1024;
          res.on('data', (c: Buffer) => {
            resBytes += c.length;
            if (resBytes > MAX_UPLOAD_RESPONSE) {
              req2.destroy();
              respond(502, { error: 'Upstream response too large' });
              return;
            }
            resBody += c;
          });
          res.on('end', () => {
            for (const line of resBody.split('\n')) {
              if (line.startsWith('data: ')) {
                try {
                  const d = JSON.parse(line.substring(6));
                  if (d.status === 'ready' && d.url) {
                    respond(200, { url: d.url });
                    return;
                  }
                  if (d.status === 'failed') {
                    respond(500, { error: d.error || 'Upload failed' });
                    return;
                  }
                } catch { /* not a json line */ }
              }
            }
            respond(500, { error: 'Upload failed' });
          });
        });

        req2.on('error', (e) => {
          console.error('Upload proxy error:', e.message);
          respond(502, { error: 'Network error' });
        });

        req2.on('timeout', () => {
          req2.destroy();
          respond(504, { error: 'Timeout' });
        });

        const readStream = fs.createReadStream(tmpPath);
        readStream.on('error', () => {
          req2.destroy();
          respond(500, { error: 'Storage error' });
        });
        readStream.on('end', () => { req2.end(tail); });
        req2.write(head);
        readStream.pipe(req2, { end: false });
      });
    } finally {
      cleanup();
    }
  }

  /**
   * Refuses an upload from anybody who cannot name an account.
   *
   * Both upload routes used to take the token only to decide whose rate limit to charge, and never to
   * decide whether to serve the request at all. Since the ceiling is a gigabyte and the websocket
   * handshake is the only thing that issues a token, that left the endpoint open to anyone who could
   * reach the port: no account, no password, just a body of whatever size they liked. Reading is a
   * separate matter and stays open, because an <img> cannot carry a header.
   */
  function requireUploadUser(req: any, reply: any): string | null {
    const userId = resolveUploadUser(req);
    if (!userId) {
      reply.code(401).send({ error: 'Upload token required' });
      return null;
    }
    return userId;
  }

  /** Writes a request stream to disk, refusing anything past the ceiling without buffering it. */
  async function drainToTempFile(source: Readable, tmpPath: string): Promise<number> {
    return new Promise<number>((resolve) => {
      const out = fs.createWriteStream(tmpPath);
      let bytes = 0;
      let settled = false;
      const finish = (n: number) => { if (!settled) { settled = true; resolve(n); } };

      source.on('data', (c: Buffer) => {
        bytes += c.length;
        if (bytes <= MAX_UPLOAD_SIZE || settled) return;
        // Past the ceiling the answer is decided. Stopped rather than drained: letting a client keep
        // sending a gigabyte it has already been refused is the one thing this route must not do, and
        // waiting for the body to finish before replying would hang it instead.
        try { source.unpipe(out); } catch { /* already detached */ }
        out.end();
        finish(-1);
        try { source.destroy(); } catch { /* already gone */ }
      });
      source.on('error', () => finish(-1));
      out.on('error', () => finish(-1));
      out.on('finish', () => finish(bytes));
      source.pipe(out);
    });
  }

  /**
   * The body of the multipart route.
   *
   * The route itself is only three lines because the in-flight slot is claimed and released around it, and
   * that is what stops the cap from being something a future second upload route has to remember to apply.
   */
  async function handleMultipartUpload(req: any, reply: any, userId: string): Promise<void> {
    if (!checkUploadRate('user:' + userId)) {
      await reply.code(429).send({ error: 'Rate limit' });
      return;
    }

    const tmpPath = path.join(os.tmpdir(), 'wn-upload-' + crypto.randomBytes(8).toString('hex'));
    const cleanup = () => { try { fs.unlinkSync(tmpPath); } catch { /* already gone */ } };

    let part: any;
    try {
      part = await req.file();
    } catch (e: any) {
      const code = String(e?.code || '');
      if (code.startsWith('FST_FIELDS_LIMIT') || code.startsWith('FST_FILES_LIMIT') || code.startsWith('FST_PARTS_LIMIT')) {
        await reply.code(400).send({ error: 'No file' });
        return;
      }
      if (code.startsWith('FST_REQ_FILE_TOO_LARGE')) {
        await reply.code(413).send({ error: 'File too large' });
        return;
      }
      throw e;
    }
    if (!part) { await reply.code(400).send({ error: 'No file' }); return; }
    if (!MIME_RE.test(part.mimetype)) {
      part.file.resume();
      await reply.code(400).send({ error: 'Invalid file type' });
      return;
    }

    // the file may be a gigabyte, so it never sits in memory: it lands in a temp file and every
    // later step streams from there
    const size = await new Promise<number>((resolve, reject) => {
      const out = fs.createWriteStream(tmpPath);
      let bytes = 0;
      part.file.on('data', (c: Buffer) => { bytes += c.length; });
      part.file.on('error', reject);
      out.on('error', reject);
      out.on('finish', () => resolve(bytes));
      part.file.pipe(out);
    }).catch(() => -1);

    if (size < 0 || size > MAX_UPLOAD_SIZE) {
      cleanup();
      await reply.code(413).send({ error: 'File too large' });
      return;
    }
    if (!chargeUploadBytes(userId, size)) {
      cleanup();
      await reply.code(429).send({ error: 'Daily upload quota exceeded' });
      return;
    }

    await storeTempUpload(reply, tmpPath, size, part.filename || 'upload', part.mimetype);
  }

  /** The body of the streamed route, which arrives as the ciphertext itself rather than a form. */
  async function handleRawUpload(req: any, reply: any, userId: string): Promise<void> {
    if (!checkUploadRate('user:' + userId)) {
      await reply.code(429).send({ error: 'Rate limit' });
      return;
    }

    const mimeType = String((req.query as any)?.type || 'application/octet-stream');
    if (!MIME_RE.test(mimeType)) { await reply.code(400).send({ error: 'Invalid file type' }); return; }
    const name = String((req.query as any)?.name || 'media.png').slice(0, 128);

    const declared = Number((req.headers as any)?.['content-length'] || 0);
    if (Number.isFinite(declared) && declared > MAX_UPLOAD_SIZE) {
      await reply.code(413).send({ error: 'File too large' });
      return;
    }

    const tmpPath = path.join(os.tmpdir(), 'wn-upload-' + crypto.randomBytes(8).toString('hex'));
    // the registered parser hands the stream through untouched, so nothing has read it yet
    const body = (req as any).body;
    const source = body && typeof body.pipe === 'function' ? body : req.raw;
    const size = await drainToTempFile(source, tmpPath);
    if (size < 0 || size > MAX_UPLOAD_SIZE) {
      try { fs.unlinkSync(tmpPath); } catch { /* already gone */ }
      await reply.code(413).send({ error: 'File too large' });
      return;
    }
    if (!chargeUploadBytes(userId, size)) {
      try { fs.unlinkSync(tmpPath); } catch { /* already gone */ }
      await reply.code(429).send({ error: 'Daily upload quota exceeded' });
      return;
    }

    await storeTempUpload(reply, tmpPath, size, name, mimeType);
  }

  app.post('/api/upload', async (req, reply) => {
    const uploadUser = requireUploadUser(req, reply);
    if (!uploadUser) return;
    if (!claimUploadSlot(uploadUser)) {
      return reply.code(429).send({ error: 'Too many uploads in progress' });
    }
    try {
      await handleMultipartUpload(req, reply, uploadUser);
    } finally {
      releaseUploadSlot(uploadUser);
    }
    return reply;
  });

  /**
   * The same upload, but the body is the encrypted stream itself rather than a multipart form.
   *
   * A multipart request has to arrive as one finished Blob, so a client with a large attachment had
   * to hold it whole before the request could start. Here the request begins with the first chunk and
   * the bytes are written straight to disk as they arrive, which is what lets a private chat carry
   * the same gigabyte the global chat already did.
   */
  app.post('/api/upload-raw', async (req, reply) => {
    const uploadUser = requireUploadUser(req, reply);
    if (!uploadUser) return;
    if (!claimUploadSlot(uploadUser)) {
      return reply.code(429).send({ error: 'Too many uploads in progress' });
    }
    try {
      await handleRawUpload(req, reply, uploadUser);
    } finally {
      releaseUploadSlot(uploadUser);
    }
    return reply;
  });

  app.register(async (fastify) => {

    fastify.addHook('preValidation', async (request, reply) => {
      if (String(request.headers.upgrade || '').toLowerCase() !== 'websocket') return;
      const origin = request.headers.origin;
      const host = request.headers.host;
      if (!host) return reply.code(400).send({ error: 'Missing Host header' });
      if (origin) {
        try {
          if (new URL(origin).host !== host) return reply.code(403).send({ error: 'Origin mismatch' });
        } catch {
          return reply.code(400).send({ error: 'Invalid Origin' });
        }
      }
    });

    fastify.get('/ws', { websocket: true }, (ws, req) => {
      const origin = req.headers.origin;
      const host = req.headers.host;

      if (!host) {
        ws.close(1008, 'Missing host');
        return;
      }

      if (origin) {
        try {
          const originHost = new URL(origin).host;
          if (originHost !== host) {
            ws.close(1008, 'Origin mismatch');
            return;
          }
        } catch {
          ws.close(1008, 'Invalid origin');
          return;
        }
      }

      if (getTotalConnections() >= MAX_TOTAL_CONNECTIONS) {
        ws.close(1013, 'Server full');
        return;
      }

      handleConnection(ws, req);
    });
  });

  app.setNotFoundHandler((req, reply) => {
    if (req.url.startsWith('/ws') || req.url.startsWith('/health') || req.url.startsWith('/api/')) {
      reply.code(404).send({ error: 'Not found' });
      return;
    }
    reply
      .header('Cache-Control', 'no-cache')
      .sendFile('index.html');
  });

  return app;
}

export async function startServer(clientDir?: string, dataDir?: string) {
  const PORT = process.env.PORT ? parseInt(process.env.PORT) : 50025;
  const HOST = process.env.HOST || '127.0.0.1';

  const resolvedDataDir = dataDir || process.env.DATA_DIR;
  if (resolvedDataDir) {
    const { setDataDir } = await import('./database.js');
    setDataDir(resolvedDataDir);
  }
  initializeDatabase();
  startHeartbeatCheck();

  // Strip sender attribution from old DM messages so the server cannot say who wrote which message
  // after the retention window. Runs hourly; disabled when DM_METADATA_TTL_MS <= 0.
  const metadataTtlMs = Number(process.env.DM_METADATA_TTL_MS || 24 * 60 * 60 * 1000);
  if (metadataTtlMs > 0) {
    setInterval(async () => {
      try {
        const stripped = await stripDmSenderMetadata(metadataTtlMs);
        if (stripped) console.log(`[metadata] stripped sender attribution from ${stripped} old DM messages`);
      } catch (e) {
        console.error('[metadata] cleanup failed:', (e as Error)?.message);
      }
    }, 60 * 60 * 1000);
    // Run once soon after start to clean up any pre-existing backlog.
    void stripDmSenderMetadata(metadataTtlMs).then((stripped) => {
      if (stripped) console.log(`[metadata] stripped sender attribution from ${stripped} old DM messages`);
    }).catch((e) => console.error('[metadata] initial cleanup failed:', (e as Error)?.message));
  }

  const app = createApp(clientDir);

  app.server.on('connection', (socket) => { socket.on('error', () => {}); });
  app.server.on('clientError', (err, socket) => {
    try { socket.end('HTTP/1.1 400 Bad Request\r\n\r\n'); } catch {}
  });

  const httpsOpts = loadHttpsOptions();
  const listenOpts: any = { port: PORT, host: HOST };
  if (httpsOpts) Object.assign(listenOpts, { https: httpsOpts });

  try {
    await app.listen(listenOpts);
    console.log(`Server running on ${HOST}:${PORT}${httpsOpts ? ' (HTTPS/WSS)' : ''}`);
  } catch (err) {
    console.error('Server failed:', err);
    process.exit(1);
  }

  // `once`, not `on`: a second signal is left to the default behaviour, so an operator who wants the process
  // gone now still can.
  process.once('SIGTERM', () => {
    console.log('Received SIGTERM, shutting down');
    shutdownServer(app)
      .then(() => process.exit(0))
      .catch((e: unknown) => { console.error('Shutdown failed:', (e as Error).message); process.exit(1); });
  });
  process.once('SIGINT', () => {
    console.log('Received SIGINT, shutting down');
    shutdownServer(app)
      .then(() => process.exit(0))
      .catch((e: unknown) => { console.error('Shutdown failed:', (e as Error).message); process.exit(1); });
  });

  return app;
}

/**
 * Shuts down in an order, instead of dying where it happens to be standing.
 *
 * `scripts/start.js` sends SIGTERM on every restart, and the default response to one is to stop mid-stride:
 * the listener is not closed, sockets in the middle of a `saveMessage` are abandoned with their promise
 * unresolved, the write-ahead log is not checkpointed, and session writes that were deliberately left in
 * memory are lost. A restart every few days is not a rare event, so this is a normal path rather than a
 * shutdown path.
 *
 * Sockets first, because a graceful close is a handshake and a peer that went away without a clean goodbye
 * never answers it - the restart would sit waiting rather than finishing. Then the app, which stops accepting
 * and waits for the requests in flight; then the writes that were only in memory; and last the database,
 * whose close checkpoints the log.
 *
 * Deliberately does not exit the process: `startServer` owns the exit code, so this can also be driven
 * directly by a test or an embedder.
 */
export async function shutdownServer(app: FastifyInstance): Promise<void> {
  terminateAllConnections();
  await app.close();
  await flushSessionWrites();
  closeDatabase();
}
