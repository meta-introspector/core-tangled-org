import { describe, expect, it } from 'vitest';
import { extractUrlAction, resolveIdentity } from '../src/hydrant';
import {
  formatShardFilename,
  getStaticUrls,
  parseUrlsetXml,
} from '../src/sitemap';
import type { HydrantEvent, ShardInfo, UrlEntry } from '../src/types';
import {
  buildSitemapIndexXml,
  buildUrlsetXml,
  escapeXml,
  gzipCompress,
  gzipDecompress,
  measureXmlBytes,
  sanitizeLastmod,
  unescapeXml,
} from '../src/xml';

describe('XML & Compression', () => {
  it('escapes and unescapes XML entities safely', () => {
    const raw = '<script>alert("xss" & \'test\')</script>';
    const escaped = escapeXml(raw);
    expect(escaped).toBe('&lt;script&gt;alert(&quot;xss&quot; &amp; &apos;test&apos;)&lt;/script&gt;');
    expect(unescapeXml(escaped)).toBe(raw);
  });

  it('clamps future or ancient dates in sanitizeLastmod', () => {
    const now = new Date('2026-09-08T12:00:00Z');
    expect(sanitizeLastmod('2099-01-01T00:00:00Z', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('1999-01-01T00:00:00Z', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('invalid-date', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('2026-05-10T15:30:00Z', now)).toBe('2026-05-10');
  });

  it('builds standard urlset XML and roundtrips with parseUrlsetXml including entities', () => {
    const urls: UrlEntry[] = [
      { loc: 'https://tangled.org/', lastmod: '2026-09-08', changefreq: 'daily', priority: 1.0 },
      { loc: 'https://tangled.org/about', lastmod: '2026-09-08', changefreq: 'monthly', priority: 0.8 },
      { loc: 'https://tangled.org/alice/repo?foo=1&bar=2', lastmod: '2026-08-01', priority: 0.8 },
    ];

    const xml = buildUrlsetXml(urls);
    expect(xml).toContain('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">');
    expect(xml).toContain('<loc>https://tangled.org/alice/repo?foo=1&amp;bar=2</loc>');

    const parsed = parseUrlsetXml(xml);
    expect(parsed).toHaveLength(3);
    expect(parsed[0].loc).toBe('https://tangled.org/');
    expect(parsed[2].loc).toBe('https://tangled.org/alice/repo?foo=1&bar=2');
  });

  it('measures uncompressed XML byte length accurately', () => {
    const xml = '<test>hello world 🚀</test>';
    expect(measureXmlBytes(xml)).toBe(new TextEncoder().encode(xml).byteLength);
  });

  it('builds valid sitemapindex XML referencing shards', () => {
    const shards: ShardInfo[] = [
      { index: 1, filename: 'sitemap-0001.xml.gz', count: 50000, uncompressedBytes: 4500000, sealed: true, lastmod: '2026-08-01' },
      { index: 2, filename: 'sitemap-0002.xml.gz', count: 1200, uncompressedBytes: 120000, sealed: false, lastmod: '2026-09-08' },
    ];

    const xml = buildSitemapIndexXml(shards, 'https://tangled.org');
    expect(xml).toContain('<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">');
    expect(xml).toContain('<loc>https://tangled.org/sitemaps/sitemap-0001.xml.gz</loc>');
    expect(xml).toContain('<loc>https://tangled.org/sitemaps/sitemap-0002.xml.gz</loc>');
  });

  it('compresses and decompresses XML using native streams', async () => {
    const original = '<urlset><url><loc>https://tangled.org/test</loc></url></urlset>';
    const compressed = await gzipCompress(original);
    expect(compressed.length).toBeGreaterThan(0);

    const decompressed = await gzipDecompress(compressed);
    expect(decompressed).toBe(original);
  });
});

describe('Hydrant Event Processing', () => {
  const baseUrl = 'https://tangled.org';
  const now = new Date('2026-09-08T12:00:00Z');

  it('resolves handle via identity event', () => {
    const identityMap = new Map<string, string>();
    const identityEvt: HydrantEvent = {
      id: 100,
      type: 'identity',
      identity: {
        did: 'did:plc:alice123',
        handle: 'alice.tangled.org',
      },
    };

    const action = extractUrlAction(identityEvt, baseUrl, identityMap, now);
    expect(action).toBeNull();
    expect(identityMap.get('did:plc:alice123')).toBe('alice.tangled.org');
    expect(resolveIdentity('did:plc:alice123', undefined, identityMap)).toBe('alice.tangled.org');
    expect(resolveIdentity('did:plc:unknown', undefined, identityMap)).toBe('did:plc:unknown');
  });

  it('prefers explicit handle on record payload if present', () => {
    const identityMap = new Map<string, string>();
    const event: HydrantEvent = {
      id: 101,
      type: 'record',
      record: {
        did: 'did:plc:bob456',
        handle: 'bob-explicit',
        collection: 'sh.tangled.repo',
        rkey: 'my-project',
        action: 'create',
        record: { createdAt: '2026-08-01T00:00:00Z' },
      },
    };

    const action = extractUrlAction(event, baseUrl, identityMap, now);
    expect(action?.url).toBe('https://tangled.org/bob-explicit/my-project');
    expect(identityMap.get('did:plc:bob456')).toBe('bob-explicit');
  });

  it('extracts repo creation event with resolved handle', () => {
    const identityMap = new Map([['did:plc:alice123', 'alice']]);
    const event: HydrantEvent = {
      id: 101,
      type: 'record',
      record: {
        did: 'did:plc:alice123',
        collection: 'sh.tangled.repo',
        rkey: 'cool-tool',
        action: 'create',
        record: {
          name: 'cool-tool',
          createdAt: '2026-07-15T00:00:00Z',
        },
      },
    };

    const action = extractUrlAction(event, baseUrl, identityMap, now);
    expect(action).not.toBeNull();
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/alice/cool-tool');
    expect(action?.entry?.lastmod).toBe('2026-07-15');
    expect(action?.entry?.priority).toBe(0.8);
  });

  it('extracts profile creation event', () => {
    const identityMap = new Map([['did:plc:bob456', 'bob']]);
    const event: HydrantEvent = {
      id: 102,
      type: 'record',
      record: {
        did: 'did:plc:bob456',
        collection: 'sh.tangled.actor.profile',
        rkey: 'self',
        action: 'create',
        record: {
          createdAt: '2026-06-01T00:00:00Z',
        },
      },
    };

    const action = extractUrlAction(event, baseUrl, identityMap, now);
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/bob');
  });

  it('extracts string creation event', () => {
    const identityMap = new Map([['did:plc:alice123', 'alice']]);
    const event: HydrantEvent = {
      id: 103,
      type: 'record',
      record: {
        did: 'did:plc:alice123',
        collection: 'sh.tangled.string',
        rkey: 'tid-3xyz',
        action: 'create',
        record: {
          createdAt: '2026-08-01T00:00:00Z',
        },
      },
    };

    const action = extractUrlAction(event, baseUrl, identityMap, now);
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/alice/strings/tid-3xyz');
    expect(action?.entry?.changefreq).toBe('weekly');
  });

  it('emits delete action when a repo is deleted', () => {
    const identityMap = new Map([['did:plc:alice123', 'alice']]);
    const event: HydrantEvent = {
      id: 104,
      type: 'record',
      record: {
        did: 'did:plc:alice123',
        collection: 'sh.tangled.repo',
        rkey: 'deleted-repo',
        action: 'delete',
      },
    };

    const action = extractUrlAction(event, baseUrl, identityMap, now);
    expect(action?.type).toBe('delete');
    expect(action?.url).toBe('https://tangled.org/alice/deleted-repo');
  });

  it('ignores pull requests, diffs, comments, and unknown collections', () => {
    const identityMap = new Map();
    const pullEvent: HydrantEvent = {
      id: 105,
      type: 'record',
      record: {
        did: 'did:plc:alice123',
        collection: 'sh.tangled.repo.pull',
        rkey: 'pull-1',
        action: 'create',
      },
    };

    expect(extractUrlAction(pullEvent, baseUrl, identityMap, now)).toBeNull();

    const commentEvent: HydrantEvent = {
      id: 106,
      type: 'record',
      record: {
        did: 'did:plc:alice123',
        collection: 'sh.tangled.feed.comment',
        rkey: 'comment-1',
        action: 'create',
      },
    };

    expect(extractUrlAction(commentEvent, baseUrl, identityMap, now)).toBeNull();
  });
});

describe('Shard Management', () => {
  it('formats shard filenames with zero padding', () => {
    expect(formatShardFilename(1)).toBe('sitemap-0001.xml.gz');
    expect(formatShardFilename(42)).toBe('sitemap-0042.xml.gz');
    expect(formatShardFilename(1000)).toBe('sitemap-1000.xml.gz');
  });

  it('seeds static URLs for the initial sitemap', () => {
    const urls = getStaticUrls('https://tangled.org');
    expect(urls).toHaveLength(2);
    expect(urls.map((u) => u.loc)).toEqual([
      'https://tangled.org/',
      'https://tangled.org/about',
    ]);
  });

  it('serves shard files with application/gzip and no Content-Encoding header', async () => {
    const mockBucket = {
      get: async (key: string) => {
        if (key === 'sitemaps/sitemap-0001.xml.gz') {
          return { body: new Uint8Array([0x1f, 0x8b, 0x08]) };
        }
        return null;
      },
    };

    const worker = (await import('../src/index')).default;
    const res = await worker.fetch(
      new Request('https://next.tangled.org/sitemaps/sitemap-0001.xml.gz'),
      { SITEMAP_BUCKET: mockBucket as any, SITEMAP_KV: {} as any },
      {} as any,
    );

    expect(res.status).toBe(200);
    expect(res.headers.get('content-type')).toBe('application/gzip');
    expect(res.headers.get('content-encoding')).toBeNull();
  });
});
