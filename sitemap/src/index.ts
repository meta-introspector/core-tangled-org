import { applyChanges, countUrls, getState, markSynced } from './db';
import { COLLECTION_SPECS, extractUrlAction } from './hydrant';
import { readJetstream, subscribeJetstream, type Subscribe } from './jetstream';
import { getStaticUrls, renderShards } from './sitemap';
import type { Env } from './types';
import { PROTOCOL_MAX_BYTES, PROTOCOL_MAX_URLS } from './xml';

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

export async function syncFromHydrant(env: Env, deps: SyncDeps = defaultDeps): Promise<{
  success: boolean;
  syncedEvents: number;
  mutatedUrls: number;
  newCursor: string;
  totalUrls: number;
  error?: string;
}> {
  const db = env.SITEMAP_DB;
  const baseUrl = env.BASE_URL || 'https://tangled.org';
  const limits = parseConfigLimits(env);
  const now = new Date();

  const startCursor = (await getState(db, 'cursor')) ?? '0';
  let cursor = Number(startCursor) || 0;
  let totalEventCount = 0;
  let totalMutationCount = 0;

  if ((await countUrls(db)) === 0) {
    const seeds = getStaticUrls(baseUrl, now).map((entry) => ({ type: 'upsert' as const, url: entry.loc, entry }));
    totalMutationCount += await applyChanges(db, seeds, limits, String(cursor), now);
  }

  const MAX_PAGES = 10;
  const parsedBatch = parseInt(env.SYNC_BATCH_SIZE || '', 10);
  const BATCH_SIZE = !isNaN(parsedBatch) && parsedBatch > 0 ? parsedBatch : 10000;
  const collections = Object.keys(COLLECTION_SPECS);
  const startedUs = Date.now() * 1000;
  const seen = new Set<string>();

  for (let page = 1; page <= MAX_PAGES; page++) {
    const batch = await readJetstream(
      {
        url: hydrantUrl(env),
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
          newCursor: startCursor,
          totalUrls: await countUrls(db),
          error: batch.error,
        };
      }
      break;
    }

    if (batch.events.length > 0) {
      totalEventCount += batch.events.length;
      const changes = batch.events.flatMap((evt) => extractUrlAction(evt, baseUrl, now) ?? []);
      totalMutationCount += await applyChanges(db, changes, limits, String(batch.cursor), now);
      cursor = batch.cursor;
    }
    if (batch.error || !batch.full) {
      break;
    }
  }

  await renderShards(db, env.SITEMAP_BUCKET, baseUrl, now);
  if (totalEventCount > 0) await markSynced(db, now);

  return {
    success: true,
    syncedEvents: totalEventCount,
    mutatedUrls: totalMutationCount,
    newCursor: String(cursor),
    totalUrls: await countUrls(db),
  };
}
