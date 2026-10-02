import { describe, expect, it } from 'vitest';
import type { JetstreamEvent } from '@atcute/jetstream';
import { parseConfigLimits, syncFromHydrant, type SyncDeps } from '../src/index';
import type { Env } from '../src/types';
import { TestD1 } from './d1';
import { commit, deadJetstream, fakeJetstream, identity } from './events';
import { gzipDecompress } from '../src/xml';

class MockR2Object {
  constructor(private buffer: ArrayBuffer, public httpMetadata?: any) {}
  async arrayBuffer(): Promise<ArrayBuffer> {
    return this.buffer;
  }
}

class MockR2Bucket {
  store = new Map<string, { buffer: ArrayBuffer; httpMetadata?: any }>();
  putCount = 0;

  async get(key: string): Promise<MockR2Object | null> {
    const item = this.store.get(key);
    if (!item) return null;
    return new MockR2Object(item.buffer, item.httpMetadata);
  }

  async put(
    key: string,
    value: ArrayBuffer | Uint8Array | string,
    options?: { httpMetadata?: any },
  ): Promise<void> {
    this.putCount++;
    let buffer: ArrayBuffer;
    if (typeof value === 'string') {
      buffer = new TextEncoder().encode(value).buffer as ArrayBuffer;
    } else if (value instanceof Uint8Array) {
      buffer = value.buffer.slice(value.byteOffset, value.byteOffset + value.byteLength) as ArrayBuffer;
    } else {
      buffer = value;
    }
    this.store.set(key, { buffer, httpMetadata: options?.httpMetadata });
  }

  async list(): Promise<{ objects: { key: string }[]; truncated: false }> {
    return { objects: [...this.store.keys()].map((key) => ({ key })), truncated: false };
  }

  async delete(keys: string[]): Promise<void> {
    for (const key of keys) this.store.delete(key);
  }
}

function deps(subscribe: SyncDeps['subscribe']): SyncDeps {
  return { subscribe, idleMs: 5, closeMs: 5 };
}

function shardOf(db: TestD1, url: string): number | undefined {
  return db.query<{ shard: number }>('SELECT shard FROM urls WHERE url = ?', url)[0]?.shard;
}

function recordUrl(db: TestD1, uri: string): string | undefined {
  return db.query<{ url: string }>('SELECT url FROM records WHERE uri = ?', uri)[0]?.url;
}

function shardCounts(db: TestD1): number[] {
  return db.query<{ n: number }>('SELECT count(*) AS n FROM urls GROUP BY shard ORDER BY shard').map((row) => row.n);
}

describe('Full syncFromHydrant workflow with Sharding & Multi-Sync', () => {
  it('handles multi-sync, updates historical shards in-place, and enforces caps', async () => {
    const db = new TestD1();
    const bucket = new MockR2Bucket();

    // ==========================================
    // SYNC 1: Initial creation + multi-shard rollover
    // ==========================================
    const sync1Events: JetstreamEvent[] = [
      identity(1, 'did:plc:dawn', 'dawn.tngl.sh'),
      commit(2, 'did:plc:dawn', 'sh.tangled.actor.profile', 'self', 'create', { createdAt: '2026-08-01T00:00:00Z' }),
    ];

    // 58 repo events -> 61 total URLs (2 static + 1 profile + 58 repos)
    for (let i = 1; i <= 58; i++) {
      sync1Events.push(
        commit(10 + i, 'did:plc:dawn', 'sh.tangled.repo', `repo-${i}`, 'create', {
          name: `repo-${i}`,
          createdAt: '2026-08-15T00:00:00Z',
        }),
      );
    }

    let currentMockEvents = sync1Events;
    const jetstream = fakeJetstream(() => currentMockEvents);

    const env: Env = {
      SITEMAP_DB: db.asD1(),
      SITEMAP_BUCKET: bucket as any,
      BASE_URL: 'https://tangled.org',
      SHARD_MAX_URLS: '25', // 25 max per shard
    };

    const res1 = await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(res1.syncedEvents).toBe(60);
    expect(res1.totalUrls).toBe(61);
    expect(res1.newCursor).toBe('68000000');

    expect(shardCounts(db)).toEqual([25, 25, 11]);
    expect(shardOf(db, 'https://tangled.org/did:plc:dawn/repo-1')).toBe(1);

    // ==========================================
    // SYNC 2:
    // - Asserts in-place update in historical shard 1 (repo-2)
    // - Asserts delete against historical sealed shard 1 (repo-1)
    // ==========================================
    currentMockEvents = [
      commit(100, 'did:plc:dawn', 'sh.tangled.repo', 'new-tool', 'create', { createdAt: '2026-09-01T00:00:00Z' }),
      commit(101, 'did:plc:dawn', 'sh.tangled.repo', 'repo-1', 'delete'),
      commit(102, 'did:plc:dawn', 'sh.tangled.repo', 'repo-2', 'update', { createdAt: '2026-09-05T00:00:00Z' }),
    ];
    const r2PutsBeforeSync2 = bucket.putCount;
    const res2 = await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(res2.syncedEvents).toBe(3);
    expect(res2.mutatedUrls).toBe(3);
    expect(res2.newCursor).toBe('102000000');
    expect(res2.totalUrls).toBe(61); // -1 deleted, +1 in-place updated, +1 new in active shard

    // shard 1 for the update and delete, shard 3 for new-tool, and the index
    expect(bucket.putCount - r2PutsBeforeSync2).toBe(3);

    // the second run picked up 10s before where the first one stopped
    expect(jetstream.cursors).toEqual([0, 58000000]);

    expect(shardOf(db, 'https://tangled.org/did:plc:dawn/new-tool')).toBe(3);
    // repo-2 is updated where it is, in the full shard 1
    expect(shardOf(db, 'https://tangled.org/did:plc:dawn/repo-2')).toBe(1);
    expect(shardOf(db, 'https://tangled.org/did:plc:dawn/repo-1')).toBeUndefined();
    expect(shardCounts(db)).toEqual([24, 25, 12]);

    const shard1Obj = await bucket.get('sitemaps/sitemap-0001.xml.gz');
    const shard1Xml = await gzipDecompress(await shard1Obj!.arrayBuffer());
    expect(shard1Xml.match(/<url>/g)).toHaveLength(24);
    expect(shard1Xml).not.toContain('<loc>https://tangled.org/did:plc:dawn/repo-1</loc>');
    expect(shard1Xml).toContain('<loc>https://tangled.org/did:plc:dawn/repo-2</loc>');
    expect(shard1Xml).toContain('<lastmod>2026-09-05</lastmod>');

    // ==========================================
    // SYNC 3: a sync with nothing new writes nothing
    // ==========================================
    const r2PutsBefore = bucket.putCount;
    const dbWritesBefore = db.writes;

    currentMockEvents = [];
    const res3 = await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(res3.syncedEvents).toBe(0);
    expect(res3.mutatedUrls).toBe(0);

    expect(bucket.putCount).toBe(r2PutsBefore);
    expect(db.writes).toBe(dbWritesBefore);

    // ==========================================
    // SYNC 4: Connection failure propagation
    // ==========================================
    // throwing is what makes the workflow retry the step
    await expect(syncFromHydrant(env, deps(deadJetstream))).rejects.toThrow('disconnected');
    expect(db.query<{ value: string }>("SELECT value FROM state WHERE key = 'cursor'")[0].value).toBe('102000000');
  });

  it('finds deleted and renamed repos through their record uri', async () => {
    const db = new TestD1();
    const bucket = new MockR2Bucket();
    let events = [
      commit(1, 'did:plc:alice', 'sh.tangled.repo', '3mtid1', 'create', { name: 'old-name' }),
      commit(2, 'did:plc:alice', 'sh.tangled.repo', '3mtid2', 'create', { name: 'doomed' }),
    ];
    const jetstream = fakeJetstream(() => events);
    const env: Env = { SITEMAP_DB: db.asD1(), SITEMAP_BUCKET: bucket as any, BASE_URL: 'https://tangled.org' };

    await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(recordUrl(db, 'at://did:plc:alice/sh.tangled.repo/3mtid2')).toBe('https://tangled.org/did:plc:alice/doomed');

    events = [
      commit(20, 'did:plc:alice', 'sh.tangled.repo', '3mtid1', 'update', { name: 'new-name' }),
      commit(21, 'did:plc:alice', 'sh.tangled.repo', '3mtid2', 'delete'),
    ];
    await syncFromHydrant(env, deps(jetstream.subscribe));

    const shard = await gzipDecompress(await (await bucket.get('sitemaps/sitemap-0001.xml.gz'))!.arrayBuffer());
    expect(shard).toContain('<loc>https://tangled.org/did:plc:alice/new-name</loc>');
    expect(shard).not.toContain('old-name');
    expect(shard).not.toContain('doomed');
    expect(shardOf(db, 'https://tangled.org/did:plc:alice/old-name')).toBeUndefined();
    expect(shardOf(db, 'https://tangled.org/did:plc:alice/doomed')).toBeUndefined();
    expect(recordUrl(db, 'at://did:plc:alice/sh.tangled.repo/3mtid2')).toBeUndefined();
  });

  it('paginates across multiple batches to catch up in a single sync run', async () => {
    const db = new TestD1();
    const bucket = new MockR2Bucket();

    const allEvents = [
      identity(0, 'did:plc:multi', 'multi-user'),
      ...Array.from({ length: 15 }, (_, i) =>
        commit(i + 1, 'did:plc:multi', 'sh.tangled.repo', `repo-${i + 1}`, 'create', {
          createdAt: '2026-08-01T00:00:00Z',
        }),
      ),
    ];
    const jetstream = fakeJetstream(() => allEvents);

    const env: Env = {
      SITEMAP_DB: db.asD1(),
      SITEMAP_BUCKET: bucket as any,
      BASE_URL: 'https://tangled.org',
      SYNC_BATCH_SIZE: '4',
    };

    const res = await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(res.syncedEvents).toBe(16);
    expect(res.newCursor).toBe('15000000');
    expect(jetstream.cursors).toHaveLength(5); // 4 full pages of 4, then a quiet one

    for (let i = 1; i <= 15; i++) {
      expect(shardOf(db, `https://tangled.org/did:plc:multi/repo-${i}`)).toBe(1);
    }
  });

  it('enforces byte-size cap rollover', async () => {
    const db = new TestD1();
    const bucket = new MockR2Bucket();
    const jetstream = fakeJetstream(() => [
      identity(1, 'did:plc:alice', 'alice'),
      commit(2, 'did:plc:alice', 'sh.tangled.repo', 'long-repository-name-to-consume-bytes'),
    ]);

    // Tiny 350-byte max cap -> will force rollover after ~2 URLs
    const env: Env = {
      SITEMAP_DB: db.asD1(),
      SITEMAP_BUCKET: bucket as any,
      BASE_URL: 'https://tangled.org',
      SHARD_MAX_BYTES: '350', // very low byte limit
    };

    const res = await syncFromHydrant(env, deps(jetstream.subscribe));

    expect(shardCounts(db).length).toBeGreaterThanOrEqual(2);
    for (const { shard } of db.query<{ shard: number }>('SELECT DISTINCT shard FROM urls')) {
      const obj = await bucket.get(`sitemaps/sitemap-${String(shard).padStart(4, '0')}.xml.gz`);
      expect(new TextEncoder().encode(await gzipDecompress(await obj!.arrayBuffer())).byteLength).toBeLessThanOrEqual(350);
    }
  });

  it('starts over from an empty sitemap on reset', async () => {
    const db = new TestD1();
    const bucket = new MockR2Bucket();
    let events = [1, 2, 3].map((i) => commit(i, 'did:plc:alice', 'sh.tangled.repo', `old-repo-${i}`));
    const jetstream = fakeJetstream(() => events);
    const env: Env = { SITEMAP_DB: db.asD1(), SITEMAP_BUCKET: bucket as any, BASE_URL: 'https://tangled.org', SHARD_MAX_URLS: '2' };

    await syncFromHydrant(env, deps(jetstream.subscribe));
    expect(bucket.store.has('sitemaps/sitemap-0003.xml.gz')).toBe(true);

    events = [commit(5, 'did:plc:alice', 'sh.tangled.repo', 'new-repo')];
    const res = await syncFromHydrant(env, deps(jetstream.subscribe), undefined, { reset: true });
    expect(jetstream.cursors.at(-1)).toBe(0);
    expect(res.totalUrls).toBe(3);
    expect(db.query("SELECT url FROM urls WHERE url LIKE '%old-repo%'")).toEqual([]);
    expect(shardOf(db, 'https://tangled.org/did:plc:alice/new-repo')).toBe(2);
    expect([...bucket.store.keys()].sort()).toEqual(['sitemap.xml', 'sitemaps/sitemap-0001.xml.gz', 'sitemaps/sitemap-0002.xml.gz']);
  });

  it('validates config limits and handles NaN safely', () => {
    expect(parseConfigLimits({ SITEMAP_DB: {} as any, SITEMAP_BUCKET: {} as any, SHARD_MAX_URLS: 'abc' })).toEqual({
      maxUrls: 50000,
      maxBytes: 52428800,
    });
    expect(parseConfigLimits({ SITEMAP_DB: {} as any, SITEMAP_BUCKET: {} as any, SHARD_MAX_URLS: '-5' })).toEqual({
      maxUrls: 50000,
      maxBytes: 52428800,
    });
    expect(parseConfigLimits({ SITEMAP_DB: {} as any, SITEMAP_BUCKET: {} as any, SHARD_MAX_URLS: '1000' })).toEqual({
      maxUrls: 1000,
      maxBytes: 52428800,
    });
  });
});
