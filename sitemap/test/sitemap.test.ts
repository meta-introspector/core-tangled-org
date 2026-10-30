import type { JetstreamEvent } from '@atcute/jetstream';
import { describe, expect, it, vi } from 'vitest';
import { extractDeclaration, extractUrlAction } from '../src/hydrant';
import { hydrantRepos, withHandle } from '../src/identity';
import { formatShardFilename, getStaticUrls } from '../src/sitemap';
import type { ShardInfo, UrlEntry } from '../src/types';
import { commit, identity, manifest } from './events';
import {
  buildSitemapIndexXml,
  buildUrlsetXml,
  escapeXml,
  gzipCompress,
  gzipDecompress,
  measureXmlBytes,
  sanitizeLastmod,
} from '../src/xml';

describe('XML & Compression', () => {
  it('escapes XML entities safely', () => {
    const raw = '<script>alert("xss" & \'test\')</script>';
    const escaped = escapeXml(raw);
    expect(escaped).toBe('&lt;script&gt;alert(&quot;xss&quot; &amp; &apos;test&apos;)&lt;/script&gt;');
  });

  it('clamps future or ancient dates in sanitizeLastmod', () => {
    const now = new Date('2026-09-08T12:00:00Z');
    expect(sanitizeLastmod('2099-01-01T00:00:00Z', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('1999-01-01T00:00:00Z', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('invalid-date', now)).toBe('2026-09-08');
    expect(sanitizeLastmod('2026-05-10T15:30:00Z', now)).toBe('2026-05-10');
  });

  it('builds standard urlset XML with escaped entities', () => {
    const urls: UrlEntry[] = [
      { loc: 'https://tangled.org/', lastmod: '2026-09-08', changefreq: 'daily', priority: 1.0 },
      { loc: 'https://tangled.org/about', lastmod: '2026-09-08', changefreq: 'monthly', priority: 0.8 },
      { loc: 'https://tangled.org/alice/repo?foo=1&bar=2', lastmod: '2026-08-01', priority: 0.8 },
    ];

    const xml = buildUrlsetXml(urls);
    expect(xml).toContain('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">');
    expect(xml).toContain('<loc>https://tangled.org/alice/repo?foo=1&amp;bar=2</loc>');
    expect(xml.match(/<url>/g)).toHaveLength(3);
  });

  it('measures uncompressed XML byte length accurately', () => {
    const xml = '<test>hello world 🚀</test>';
    expect(measureXmlBytes(xml)).toBe(new TextEncoder().encode(xml).byteLength);
  });

  it('builds valid sitemapindex XML referencing shards', () => {
    const shards: ShardInfo[] = [
      { filename: 'sitemap-0001.xml.gz', lastmod: '2026-08-01' },
      { filename: 'sitemap-0002.xml.gz', lastmod: '2026-09-08' },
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

  it('builds repo urls from the manifest owner and name, keyed by the repo did', () => {
    const event = manifest(101, 'did:plc:repo1', 'did:plc:alice123', 'cool-tool', 'create', {
      createdAt: '2026-07-15T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action).toEqual({
      type: 'upsert',
      uri: 'at://did:plc:repo1/org.tangled.repo.manifest/self',
      did: 'did:plc:alice123',
      url: 'https://tangled.org/did:plc:alice123/cool-tool',
      claim: 'at://did:plc:alice123/org.tangled.repo.declaration/cool-tool',
      entry: {
        loc: 'https://tangled.org/did:plc:alice123/cool-tool',
        lastmod: '2026-07-15',
        changefreq: 'daily',
        priority: 0.8,
      },
    });
  });

  it('drops a manifest with no owner or name', () => {
    const event = commit(101, 'did:plc:repo1', 'org.tangled.repo.manifest', 'self', 'update', { declaration: { name: 'x' } });
    expect(extractUrlAction(event, baseUrl, now)).toEqual({
      type: 'delete',
      uri: 'at://did:plc:repo1/org.tangled.repo.manifest/self',
    });
  });

  it('reads which repo a declaration claims', () => {
    const uri = 'at://did:plc:alice123/org.tangled.repo.declaration/cool-tool';
    expect(extractDeclaration(commit(101, 'did:plc:alice123', 'org.tangled.repo.declaration', 'cool-tool', 'create', { repo: 'did:plc:repo1' }))).toEqual({
      uri,
      repo: 'did:plc:repo1',
    });
    expect(extractDeclaration(commit(102, 'did:plc:alice123', 'org.tangled.repo.declaration', 'cool-tool', 'delete'))).toEqual({ uri, repo: null });
    expect(extractDeclaration(commit(103, 'did:plc:alice123', 'org.tangled.actor.profile', 'self'))).toBeNull();
  });

  it('extracts profile creation event', () => {
    const event = commit(102, 'did:plc:bob456', 'org.tangled.actor.profile', 'self', 'create', {
      createdAt: '2026-06-01T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type === 'upsert' && action.url).toBe('https://tangled.org/did:plc:bob456');
  });

  it('extracts string creation event', () => {
    const event = commit(103, 'did:plc:alice123', 'org.tangled.snippet.string', 'tid-3xyz', 'create', {
      createdAt: '2026-08-01T00:00:00Z',
    });

    const action = extractUrlAction(event, baseUrl, now);
    expect(action?.type === 'upsert' && action.url).toBe('https://tangled.org/strings/did:plc:alice123/tid-3xyz');
    expect(action?.type === 'upsert' && action.entry.changefreq).toBe('weekly');
  });

  it('emits delete action with the record uri', () => {
    const event = commit(104, 'did:plc:alice123', 'org.tangled.snippet.string', '3mhgx3cxdfq22', 'delete');
    expect(extractUrlAction(event, baseUrl, now)).toEqual({
      type: 'delete',
      uri: 'at://did:plc:alice123/org.tangled.snippet.string/3mhgx3cxdfq22',
    });
  });

  it('ignores the pre-1.0 sh.tangled records, which the web no longer reads', () => {
    expect(extractUrlAction(commit(101, 'did:plc:alice123', 'sh.tangled.repo', '3mtid', 'create', { name: 'tool' }), baseUrl, now)).toBeNull();
    expect(extractUrlAction(commit(102, 'did:plc:alice123', 'sh.tangled.actor.profile', 'self'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(commit(103, 'did:plc:alice123', 'sh.tangled.string', '3mtid'), baseUrl, now)).toBeNull();
  });

  it('ignores pull requests, comments, identity and account events', () => {
    const account = {
      did: 'did:plc:alice123',
      time_us: 107,
      kind: 'account',
      account: { did: 'did:plc:alice123', active: true, seq: 1, time: now.toISOString() },
    } as JetstreamEvent;

    expect(extractUrlAction(commit(105, 'did:plc:alice123', 'org.tangled.repo.pull', 'pull-1'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(commit(106, 'did:plc:alice123', 'org.tangled.feed.comment', 'c-1'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(identity(100, 'did:plc:alice123', 'alice.tangled.org'), baseUrl, now)).toBeNull();
    expect(extractUrlAction(account, baseUrl, now)).toBeNull();
  });
});

describe('handles', () => {
  function hydrant(status: number, body: unknown) {
    const fetch = vi.fn(async (_url: URL, _init?: RequestInit) => new Response(JSON.stringify(body), { status }));
    return { fetch, repos: hydrantRepos({ fetch } as any, 'https://hydrant.test') };
  }

  it('swaps the owner segment for the handle and nothing else', () => {
    expect(withHandle('https://tangled.org/did:plc:alice/tool', 'did:plc:alice', 'alice.test')).toBe(
      'https://tangled.org/alice.test/tool',
    );
    expect(withHandle('https://tangled.org/strings/did:plc:alice/3mtid', 'did:plc:alice', 'alice.test')).toBe(
      'https://tangled.org/strings/alice.test/3mtid',
    );
    expect(withHandle('https://tangled.org/did:plc:alice/did:plc:alicex', 'did:plc:alice', 'alice.test')).toBe(
      'https://tangled.org/alice.test/did:plc:alicex',
    );
    expect(withHandle('https://tangled.org/did:plc:alice', 'did:plc:alice', null)).toBe('https://tangled.org/did:plc:alice');
    expect(withHandle('https://tangled.org/about', undefined, undefined)).toBe('https://tangled.org/about');
  });

  it('pages through the repos as json', async () => {
    const { fetch, repos } = hydrant(200, [
      { did: 'did:plc:alice', handle: 'Alice.Test', status: 'synced' },
      { did: 'did:plc:bob', status: 'synced' },
      { did: 'did:plc:carol', handle: 'handle.invalid' },
    ]);
    expect(await repos.list(undefined, 1000)).toEqual([
      { did: 'did:plc:alice', handle: 'alice.test' },
      { did: 'did:plc:bob', handle: null },
      { did: 'did:plc:carol', handle: null },
    ]);
    expect(String(fetch.mock.calls[0][0])).toBe('https://hydrant.test/repos?limit=1000');
    expect(fetch.mock.calls[0][1]?.headers).toEqual({ accept: 'application/json' });

    await repos.list('did:plc:carol', 2);
    expect(String(fetch.mock.calls[1][0])).toBe('https://hydrant.test/repos?limit=2&cursor=did%3Aplc%3Acarol');
  });

  it('reads one repo, with no handle for one hydrant never saw', async () => {
    const found = hydrant(200, { did: 'did:plc:alice', handle: 'Alice.Test' });
    expect(await found.repos.get('did:plc:alice')).toBe('alice.test');
    expect(String(found.fetch.mock.calls[0][0])).toBe('https://hydrant.test/repos/did:plc:alice');

    expect(await hydrant(404, 'repository not found').repos.get('did:plc:alice')).toBeNull();
  });

  it('throws when hydrant has no answer', async () => {
    const { repos } = hydrant(502, 'bad gateway');
    await expect(repos.get('did:plc:alice')).rejects.toThrow('http 502');
    await expect(repos.list(undefined, 1000)).rejects.toThrow('http 502');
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
      { SITEMAP_BUCKET: mockBucket as any, SITEMAP_DB: {} as any },
      {} as any,
    );

    expect(res.status).toBe(200);
    expect(res.headers.get('content-type')).toBe('application/gzip');
    expect(res.headers.get('content-encoding')).toBeNull();
  });
});
