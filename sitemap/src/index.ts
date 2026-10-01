import type { Env, ShardInfo, UrlEntry, WorkerState } from './types';
import { COLLECTION_SPECS, extractUrlAction, type ExtractedAction } from './hydrant';
import { readJetstream, subscribeJetstream, type Subscribe } from './jetstream';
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
const DEFAULT_HYDRANT_URL = 'https://index.tangled.network';

function hydrantUrl(env: Env): string {
  return (env.HYDRANT_URL || DEFAULT_HYDRANT_URL).replace(/\/+$/, '');
}

export interface SyncDeps {
  subscribe: Subscribe;
  idleMs: number;
}

const defaultDeps: SyncDeps = {
  subscribe: subscribeJetstream,
  idleMs: 3000,
};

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

  // awaited rather than handed to waitUntil, which gets cut off long before
  // the 15 minutes a cron run is allowed
  async scheduled(event: ScheduledEvent, env: Env): Promise<void> {
    console.log(`[sitemap] Cron trigger fired at ${new Date().toISOString()} (cron: ${event.cron})`);
    try {
      const res = await syncFromHydrant(env);
      console.log(`[sitemap] Sync finished: success=${res.success}, events=${res.syncedEvents}, mutated=${res.mutatedUrls}, totalUrls=${res.totalUrls}, cursor=${res.newCursor}${res.error ? `, error=${res.error}` : ''}`);
    } catch (err) {
      console.error('[sitemap] Unhandled error during scheduled sync:', err);
    }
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

export async function syncFromHydrant(env: Env, deps: SyncDeps = defaultDeps): Promise<{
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
  const hydrant = hydrantUrl(env);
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

  let cursor = Number(state.cursor) || 0;
  let totalEventCount = 0;
  let totalMutationCount = 0;
  let page = 0;
  const MAX_PAGES = 10;
  const parsedBatch = parseInt(env.SYNC_BATCH_SIZE || '', 10);
  const BATCH_SIZE = !isNaN(parsedBatch) && parsedBatch > 0 ? parsedBatch : 10000;
  const collections = Object.keys(COLLECTION_SPECS);
  const startedUs = Date.now() * 1000;
  const seen = new Set<string>();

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
    const batch = await readJetstream(
      {
        url: hydrant,
        cursor,
        collections,
        maxEvents: BATCH_SIZE,
        idleMs: deps.idleMs,
        untilUs: startedUs,
        maxReconnects: 3,
        seen,
      },
      deps.subscribe,
    );
    if (batch.error && batch.events.length === 0) {
      if (page === 1) {
        return {
          success: false,
          syncedEvents: 0,
          mutatedUrls: 0,
          newCursor: state.cursor,
          totalUrls: state.totalUrls,
          error: batch.error,
        };
      }
      break;
    }

    totalEventCount += batch.events.length;
    const actions = batch.events.flatMap((evt) => extractUrlAction(evt, baseUrl, now) ?? []);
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

    cursor = batch.cursor;
    if (batch.error || !batch.full) {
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
  state.cursor = String(cursor);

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
