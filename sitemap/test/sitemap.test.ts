import { describe, expect, it } from 'vitest';
import { extractUrlAction } from '../src/hydrant';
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

  it('builds repo urls from the owner did and the record name', () => {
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

    const action = extractUrlAction(event, baseUrl, now);
    expect(action).not.toBeNull();
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/did:plc:alice123/cool-tool');
    expect(action?.type === 'upsert' && action.entry.lastmod).toBe('2026-07-15');
    expect(action?.type === 'upsert' && action.entry.priority).toBe(0.8);
  });

  it('extracts profile creation event', () => {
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

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/did:plc:bob456');
  });

  it('extracts string creation event', () => {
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

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/did:plc:alice123/strings/tid-3xyz');
    expect(action?.type === 'upsert' && action.entry.changefreq).toBe('weekly');
  });

  it('emits delete action with the record uri', () => {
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

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('delete');
    expect(action?.uri).toBe('at://did:plc:alice123/sh.tangled.repo/deleted-repo');
  });

  it('ignores pull requests, comments, identity events and unknown collections', () => {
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

    expect(extractUrlAction(pullEvent, baseUrl, now)).toBeNull();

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

    expect(extractUrlAction(commentEvent, baseUrl, now)).toBeNull();

    const identityEvent: HydrantEvent = {
      id: 107,
      type: 'identity',
      identity: { did: 'did:plc:alice123', handle: 'alice.tangled.org' },
    };
    expect(extractUrlAction(identityEvent, baseUrl, now)).toBeNull();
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
