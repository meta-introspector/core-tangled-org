import type { Env, ShardInfo, UrlEntry, WorkerState } from './types';
import { extractUrlAction, type ExtractedAction } from './hydrant';
import {
  flushShardToR2,
  formatShardFilename,
  getStaticUrls,
  loadShardEntries,
  splitEntriesByLimits,
  updateSitemapIndex,
} from './sitemap';
import {
  buildUrlsetXml,
  measureXmlBytes,
  PROTOCOL_MAX_BYTES,
  PROTOCOL_MAX_URLS,
  sanitizeLastmod,
} from './xml';

const KEY_WORKER_STATE = 'worker_state';

export function parseConfigLimits(env: Env): { maxUrls: number; maxBytes: number } {
  const parsedUrls = parseInt(env.SHARD_MAX_URLS || '', 10);
  const parsedBytes = parseInt(env.SHARD_MAX_BYTES || '', 10);

  const maxUrls = !isNaN(parsedUrls) && parsedUrls > 0
    ? Math.min(parsedUrls, PROTOCOL_MAX_URLS)
    : PROTOCOL_MAX_URLS;

  const maxBytes = !isNaN(parsedBytes) && parsedBytes > 0
    ? Math.min(parsedBytes, PROTOCOL_MAX_BYTES)
    : PROTOCOL_MAX_BYTES;

  return { maxUrls, maxBytes };
}

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    const url = new URL(request.url);
    const pathname = url.pathname;

    if (pathname === '/sitemap.xml') {
      const obj = await env.SITEMAP_BUCKET.get('sitemap.xml');
      if (!obj) {
        return new Response('Sitemap index not found. Has sync run yet?', { status: 404 });
      }

      return new Response(obj.body, {
        headers: {
          'Content-Type': 'application/xml; charset=utf-8',
          'Cache-Control': 'public, max-age=86400, s-maxage=86400',
        },
      });
    }

    if (pathname.startsWith('/sitemaps/')) {
      const filename = pathname.replace(/^\/sitemaps\//, '');
      const obj = await env.SITEMAP_BUCKET.get(`sitemaps/${filename}`);
      if (!obj) {
        return new Response('Sitemap shard not found', { status: 404 });
      }

      return new Response(obj.body, {
        headers: {
          'Content-Type': 'application/gzip',
          'Cache-Control': 'public, max-age=3600, stale-while-revalidate=86400',
        },
      });
    }



    return new Response('Not Found', { status: 404 });
  },

  async scheduled(event: ScheduledEvent, env: Env, ctx: ExecutionContext): Promise<void> {
    console.log(`[sitemap] Cron trigger fired at ${new Date().toISOString()} (cron: ${event.cron})`);
    ctx.waitUntil((async () => {
      try {
        const res = await syncFromHydrant(env);
        console.log(`[sitemap] Sync finished: success=${res.success}, events=${res.syncedEvents}, mutated=${res.mutatedUrls}, totalUrls=${res.totalUrls}, cursor=${res.newCursor}${res.error ? `, error=${res.error}` : ''}`);
      } catch (err) {
        console.error('[sitemap] Unhandled error during scheduled sync:', err);
      }
    })());
  },
};

const KV_CONCURRENCY = 32;

async function eachLimit<T>(items: T[], limit: number, fn: (item: T) => Promise<unknown>): Promise<void> {
  let next = 0;
  const workers = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length) await fn(items[next++]);
  });
  await Promise.all(workers);
}

// one kv prefix with a read cache and the writes held back until flush
class CachedKv {
  private cache = new Map<string, string | null>();
  private dirty = new Map<string, string | null>();

  constructor(
    private kv: KVNamespace,
    private prefix: string,
  ) {}

  async get(key: string): Promise<string | null> {
    if (!this.cache.has(key)) {
      this.cache.set(key, await this.kv.get(this.prefix + key));
    }
    return this.cache.get(key) ?? null;
  }

  set(key: string, value: string | null): void {
    this.cache.set(key, value);
    this.dirty.set(key, value);
  }

  // a backfill brings thousands of unknown keys, and reading them one per
  // event takes longer than the cron gets to run
  async prime(keys: Iterable<string>): Promise<void> {
    const missing = [...new Set(keys)].filter((key) => !this.cache.has(key));
    await eachLimit(missing, KV_CONCURRENCY, (key) => this.get(key));
  }

  hasDirty(): boolean {
    return this.dirty.size > 0;
  }

  async flush(): Promise<void> {
    await eachLimit([...this.dirty], KV_CONCURRENCY, ([key, value]) =>
      value === null ? this.kv.delete(this.prefix + key) : this.kv.put(this.prefix + key, value),
    );
    this.dirty.clear();
  }
}

// u:<url> is the shard a url sits in, r:<at-uri> is the url a record last made
export class SitemapKvStore {
  private shards: CachedKv;
  private records: CachedKv;

  constructor(kv: KVNamespace) {
    this.shards = new CachedKv(kv, 'u:');
    this.records = new CachedKv(kv, 'r:');
  }

  async getUrlShard(url: string): Promise<number | undefined> {
    const val = await this.shards.get(url);
    return val === null ? undefined : parseInt(val, 10);
  }

  setUrlShard(url: string, shardIndex: number): void {
    this.shards.set(url, String(shardIndex));
  }

  deleteUrl(url: string): void {
    this.shards.set(url, null);
  }

  async getRecordUrl(uri: string): Promise<string | undefined> {
    return (await this.records.get(uri)) ?? undefined;
  }

  setRecordUrl(uri: string, url: string | null): void {
    this.records.set(uri, url);
  }

  async prime(actions: ExtractedAction[]): Promise<void> {
    await this.records.prime(actions.map((action) => action.uri));
    const previous = await Promise.all(actions.map((action) => this.getRecordUrl(action.uri)));
    await this.shards.prime([
      ...actions.map((action) => action.url),
      ...previous.filter((url): url is string => url !== undefined),
    ]);
  }

  hasDirty(): boolean {
    return this.shards.hasDirty() || this.records.hasDirty();
  }

  async flush(): Promise<void> {
    await this.shards.flush();
    await this.records.flush();
  }
}

export async function loadWorkerState(kv: KVNamespace): Promise<WorkerState> {
  const raw = await kv.get(KEY_WORKER_STATE);
  if (!raw) {
    return {
      cursor: '0',
      lastSyncAt: 'never',
      totalUrls: 0,
      shards: [],
    };
  }

  try {
    const parsed = JSON.parse(raw);
    return {
      cursor: typeof parsed.cursor === 'string' ? parsed.cursor : '0',
      lastSyncAt: typeof parsed.lastSyncAt === 'string' ? parsed.lastSyncAt : 'never',
      totalUrls: typeof parsed.totalUrls === 'number' ? parsed.totalUrls : 0,
      shards: Array.isArray(parsed.shards) ? parsed.shards : [],
    };
  } catch {
    return {
      cursor: '0',
      lastSyncAt: 'never',
      totalUrls: 0,
      shards: [],
    };
  }
}

export async function syncFromHydrant(env: Env): Promise<{
  success: boolean;
  syncedEvents: number;
  mutatedUrls: number;
  newCursor: string;
  totalUrls: number;
  error?: string;
}> {
  const baseUrl = env.BASE_URL || 'https://tangled.org';
  const { maxUrls, maxBytes } = parseConfigLimits(env);
  const now = new Date();

  const state = await loadWorkerState(env.SITEMAP_KV);
  const kvStore = new SitemapKvStore(env.SITEMAP_KV);

  // Initialize shard 1 if needed
  if (state.shards.length === 0) {
    state.shards.push({
      index: 1,
      filename: formatShardFilename(1),
      count: 0,
      uncompressedBytes: 0,
      sealed: false,
      lastmod: sanitizeLastmod(undefined, now),
    });
  }

  let activeShard = state.shards[state.shards.length - 1];
  if (activeShard.sealed) {
    const nextIndex = activeShard.index + 1;
    activeShard = {
      index: nextIndex,
      filename: formatShardFilename(nextIndex),
      count: 0,
      uncompressedBytes: 0,
      sealed: false,
      lastmod: sanitizeLastmod(undefined, now),
    };
    state.shards.push(activeShard);
  }

  // Load active shard entries
  const activeEntries = await loadShardEntries(env.SITEMAP_BUCKET, activeShard.filename);

  // Seed static URLs on initial empty setup
  let mutated = false;
  if (activeShard.index === 1 && activeEntries.size === 0) {
    const staticUrls = getStaticUrls(baseUrl, now);
    for (const entry of staticUrls) {
      activeEntries.set(entry.loc, entry);
      kvStore.setUrlShard(entry.loc, activeShard.index);
    }
    mutated = true;
  }

  let highestCursor = state.cursor;
  let totalEventCount = 0;
  let totalMutationCount = 0;
  let page = 0;
  const MAX_PAGES = 10;
  const parsedBatch = parseInt(env.SYNC_BATCH_SIZE || '', 10);
  const BATCH_SIZE = !isNaN(parsedBatch) && parsedBatch > 0 ? parsedBatch : 10000;

  // Track historical shards modified by in-place updates or deletes: shardIndex -> { upserts, deletes }
  const historicalModifications = new Map<
    number,
    { upserts: Map<string, UrlEntry>; deletes: Set<string> }
  >();

  function getHistoricalMod(shardIndex: number) {
    let mod = historicalModifications.get(shardIndex);
    if (!mod) {
      mod = { upserts: new Map(), deletes: new Set() };
      historicalModifications.set(shardIndex, mod);
    }
    return mod;
  }

  async function removeUrl(url: string): Promise<boolean> {
    const shardIndex = await kvStore.getUrlShard(url);
    if (!shardIndex) return false;
    if (shardIndex === activeShard.index) {
      activeEntries.delete(url);
    } else {
      const mod = getHistoricalMod(shardIndex);
      mod.deletes.add(url);
      mod.upserts.delete(url);
    }
    kvStore.deleteUrl(url);
    mutated = true;
    return true;
  }

  while (page < MAX_PAGES) {
    page++;
    const fetchResult = await fetchHydrantStreamPages(env, highestCursor, BATCH_SIZE);
    if (!fetchResult.ok) {
      if (page === 1) {
        return {
          success: false,
          syncedEvents: 0,
          mutatedUrls: 0,
          newCursor: state.cursor,
          totalUrls: state.totalUrls,
          error: fetchResult.error,
        };
      }
      break;
    }

    const hydrantEvents = fetchResult.events;
    if (hydrantEvents.length === 0) {
      break;
    }

    totalEventCount += hydrantEvents.length;
    for (const evt of hydrantEvents) {
      highestCursor = String(Math.max(Number(highestCursor), evt.id));
    }

    const actions = hydrantEvents.flatMap((evt) => extractUrlAction(evt, baseUrl, now) ?? []);
    await kvStore.prime(actions);

    for (const action of actions) {
      const previous = await kvStore.getRecordUrl(action.uri);

      if (action.type === 'delete') {
        kvStore.setRecordUrl(action.uri, null);
        if (await removeUrl(previous ?? action.url)) totalMutationCount++;
        continue;
      }

      if (previous !== action.url) {
        // a repo rename keeps its at-uri but changes its url
        if (previous) await removeUrl(previous);
        kvStore.setRecordUrl(action.uri, action.url);
      }

      const existingShardIndex = await kvStore.getUrlShard(action.url);
      if (!existingShardIndex || existingShardIndex === activeShard.index) {
        activeEntries.set(action.url, action.entry);
        if (!existingShardIndex) kvStore.setUrlShard(action.url, activeShard.index);
      } else {
        const mod = getHistoricalMod(existingShardIndex);
        mod.upserts.set(action.url, action.entry);
        mod.deletes.delete(action.url);
      }
      mutated = true;
      totalMutationCount++;
    }

    if (hydrantEvents.length < BATCH_SIZE) {
      break;
    }
  }

  // Apply in-place modifications to historical shards
  for (const [shardIndex, mod] of historicalModifications.entries()) {
    const shardMeta = state.shards.find((s) => s.index === shardIndex);
    if (!shardMeta) continue;

    const shardEntries = await loadShardEntries(env.SITEMAP_BUCKET, shardMeta.filename);
    for (const url of mod.deletes) {
      shardEntries.delete(url);
    }
    for (const [url, entry] of mod.upserts) {
      shardEntries.set(url, entry);
    }

    const updatedBytes = await flushShardToR2(
      env.SITEMAP_BUCKET,
      shardMeta.filename,
      Array.from(shardEntries.values()),
    );
    shardMeta.count = shardEntries.size;
    shardMeta.uncompressedBytes = updatedBytes;
    shardMeta.lastmod = sanitizeLastmod(undefined, now);
  }

  // Enforce both maxUrls and maxBytes rollover limits (finding #1)
  let entriesArray = Array.from(activeEntries.values());
  while (true) {
    const currentBytes = measureXmlBytes(buildUrlsetXml(entriesArray));
    if (entriesArray.length <= maxUrls && currentBytes <= maxBytes) {
      break;
    }

    const { chunk, remainder } = splitEntriesByLimits(entriesArray, maxUrls, maxBytes);
    if (chunk.length === 0 || remainder.length === 0) {
      break;
    }

    activeShard.count = chunk.length;
    activeShard.sealed = true;
    activeShard.lastmod = sanitizeLastmod(undefined, now);
    activeShard.uncompressedBytes = await flushShardToR2(
      env.SITEMAP_BUCKET,
      activeShard.filename,
      chunk,
    );

    // Open next shard
    const nextIndex = activeShard.index + 1;
    activeShard = {
      index: nextIndex,
      filename: formatShardFilename(nextIndex),
      count: remainder.length,
      uncompressedBytes: 0,
      sealed: false,
      lastmod: sanitizeLastmod(undefined, now),
    };
    state.shards.push(activeShard);
    for (const entry of remainder) {
      kvStore.setUrlShard(entry.loc, nextIndex);
    }
    entriesArray = remainder;
    mutated = true;
  }

  // Only flush active shard and index if changes actually occurred
  if (mutated) {
    activeShard.count = entriesArray.length;
    activeShard.lastmod = sanitizeLastmod(undefined, now);
    activeShard.uncompressedBytes = await flushShardToR2(
      env.SITEMAP_BUCKET,
      activeShard.filename,
      entriesArray,
    );

    await updateSitemapIndex(env.SITEMAP_BUCKET, state.shards, baseUrl);
  }

  // Compute total URL count
  state.totalUrls = state.shards.reduce((acc, s) => acc + s.count, 0);
  state.cursor = highestCursor;

  // Commit ordering: granular KV entries saved first, then worker state is canonical commit marker
  if (mutated || totalEventCount > 0 || kvStore.hasDirty()) {
    state.lastSyncAt = now.toISOString();
    await kvStore.flush();
    await env.SITEMAP_KV.put(KEY_WORKER_STATE, JSON.stringify(state));
  }

  return {
    success: true,
    syncedEvents: totalEventCount,
    mutatedUrls: totalMutationCount,
    newCursor: state.cursor,
    totalUrls: state.totalUrls,
  };
}

export async function fetchHydrantStreamPages(
  env: Env,
  startCursor: string,
  maxEvents = 10000,
  idleTimeoutMs = 3000,
): Promise<{ ok: boolean; events: any[]; error?: string }> {
  const client = env.HYDRANT ?? { fetch };
  const endpoint = env.HYDRANT
    ? `http://hydrant.internal/stream?cursor=${startCursor}`
    : `${(env.HYDRANT_URL || 'https://api.tangled.org').replace(/\/+$/, '')}/stream?cursor=${startCursor}`;

  try {
    const res = await client.fetch(endpoint, {
      headers: { Upgrade: 'websocket' },
    });

    const ws = (res as any).webSocket;
    if (!ws) {
      // Fallback for mocks / non-websocket responses in tests
      if (!res.ok) {
        const errText = await res.text();
        return { ok: false, events: [], error: `Hydrant returned HTTP ${res.status}: ${errText}` };
      }
      const body = await res.json();
      const events: any[] = Array.isArray(body) ? body : (body as any)?.events ?? [];
      return { ok: true, events };
    }

    ws.accept();

    return new Promise((resolve) => {
      const events: any[] = [];
      let timer: ReturnType<typeof setTimeout> | null = null;

      function resetIdleTimer() {
        if (timer) clearTimeout(timer);
        timer = setTimeout(() => {
          cleanup();
          resolve({ ok: true, events });
        }, idleTimeoutMs);
      }

      function cleanup() {
        if (timer) clearTimeout(timer);
        try {
          ws.close(1000, 'batch finished');
        } catch {}
      }

      ws.addEventListener('message', (event: any) => {
        try {
          const raw = typeof event.data === 'string' ? event.data : new TextDecoder().decode(event.data);
          const parsed = JSON.parse(raw);
          if (parsed && typeof parsed === 'object') {
            if (parsed.type === 'error') {
              cleanup();
              resolve({ ok: false, events, error: parsed.error || 'Hydrant stream error' });
              return;
            }
            events.push(parsed);
            if (events.length >= maxEvents) {
              cleanup();
              resolve({ ok: true, events });
              return;
            }
          }
          resetIdleTimer();
        } catch (err: any) {
          console.error('[sitemap] Error parsing ws frame:', err);
        }
      });

      ws.addEventListener('error', (err: any) => {
        cleanup();
        resolve({ ok: events.length > 0, events, error: err?.message || 'WebSocket error' });
      });

      ws.addEventListener('close', () => {
        if (timer) clearTimeout(timer);
        resolve({ ok: true, events });
      });

      resetIdleTimer();
    });
  } catch (err: any) {
    return { ok: false, events: [], error: err?.message || 'Network error' };
  }
}
