import type { JetstreamEvent } from '@atcute/jetstream';
import { describe, expect, it } from 'vitest';
import { extractUrlAction } from '../src/hydrant';
import {
  formatShardFilename,
  getStaticUrls,
  parseUrlsetXml,
} from '../src/sitemap';
import type { ShardInfo, UrlEntry } from '../src/types';
import { commit, identity } from './events';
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
    const event = commit(101, 'did:plc:alice123', 'sh.tangled.repo', '3mhgx3cxdfq22', 'create', {
      name: 'cool-tool',
      createdAt: '2026-07-15T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('upsert');
    expect(action?.uri).toBe('at://did:plc:alice123/sh.tangled.repo/3mhgx3cxdfq22');
    expect(action?.url).toBe('https://tangled.org/did:plc:alice123/cool-tool');
    expect(action?.type === 'upsert' && action.entry.lastmod).toBe('2026-07-15');
    expect(action?.type === 'upsert' && action.entry.priority).toBe(0.8);
  });

  it('falls back to the rkey for repos named by it', () => {
    const event = commit(101, 'did:plc:alice123', 'sh.tangled.repo', 'cool-tool');
    expect(extractUrlAction(event, baseUrl, now)?.url).toBe('https://tangled.org/did:plc:alice123/cool-tool');
  });

  it('extracts profile creation event', () => {
    const event = commit(102, 'did:plc:bob456', 'sh.tangled.actor.profile', 'self', 'create', {
      createdAt: '2026-06-01T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('upsert');
    expect(action?.url).toBe('https://tangled.org/did:plc:bob456');
  });

  it('extracts string creation event', () => {
    const event = commit(103, 'did:plc:alice123', 'sh.tangled.string', 'tid-3xyz', 'create', {
      createdAt: '2026-08-01T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.url).toBe('https://tangled.org/did:plc:alice123/strings/tid-3xyz');
    expect(action?.type === 'upsert' && action.entry.changefreq).toBe('weekly');
  });

  it('emits delete action with the record uri', () => {
    const event = commit(104, 'did:plc:alice123', 'sh.tangled.repo', '3mhgx3cxdfq22', 'delete');

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type).toBe('delete');
    expect(action?.uri).toBe('at://did:plc:alice123/sh.tangled.repo/3mhgx3cxdfq22');
  });

  it('ignores pull requests, comments, identity and account events', () => {
    const account = {
      did: 'did:plc:alice123',
      time_us: 107,
      kind: 'account',
      account: { did: 'did:plc:alice123', active: true, seq: 1, time: now.toISOString() },
    } as JetstreamEvent;

    expect(extractUrlAction(commit(105, 'did:plc:alice123', 'sh.tangled.repo.pull', 'pull-1'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(commit(106, 'did:plc:alice123', 'sh.tangled.feed.comment', 'c-1'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(identity(100, 'did:plc:alice123', 'alice.tangled.org'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(account, baseUrl, now)).toBeNull();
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
