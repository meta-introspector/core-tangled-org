// run after worker-build in sites/ with wrangler's miniflare on NODE_PATH
const assert = require('node:assert/strict');
const { generateKeyPairSync, sign } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const test = require('node:test');
const { Miniflare } = require('miniflare');

const owner = 'did:plc:owner';
const stranger = 'did:plc:stranger';
const oldRepo = 'did:plc:oldrepo';
const replacement = 'did:plc:newrepo';
const sibling = 'did:plc:sibling';
const domain = 'owner.tngl.io';
const knot = 'knot.example.com';
const audience = 'did:web:sites.example.com';
const cleanup = 'org.tangled.temp.repo.cleanupRepoSite';
const disable = 'org.tangled.temp.repo.disableSite';
const update = 'org.tangled.temp.repo.updateSiteConfig';
const siblingMapping = { sibling: { rkey: 'sibling', is_index: false } };
const oldMapping = { ...siblingMapping, old: { rkey: 'old', is_index: true } };

function signer() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const point = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url');
  const alphabet = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
  let n = BigInt('0xed01' + point.toString('hex'));
  let multibase = '';
  for (; n > 0n; n /= 58n) multibase = alphabet[Number(n % 58n)] + multibase;
  return { privateKey, multibase: 'z' + multibase };
}

function token(iss, key, lxm) {
  const b64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
  const payload = b64({ iss, aud: audience, lxm, exp: Math.floor(Date.now() / 1000) + 60 });
  const data = `${b64({ alg: 'EdDSA', typ: 'JWT' })}.${payload}`;
  return `${data}.${sign(null, Buffer.from(data), key).toString('base64url')}`;
}

function manifest(repo, name) {
  return Response.json({
    uri: `at://${repo}/org.tangled.repo.manifest/self`,
    value: { declaration: { owner, name } },
  });
}

async function fixture(t, { plcAnswer, knotAnswer, withoutConfig = false } = {}) {
  const serviceKey = signer();
  const ownerKey = signer();
  const strangerKey = signer();
  const service = `did:key:${serviceKey.multibase}`;
  const keys = { [service]: serviceKey, [owner]: ownerKey, [stranger]: strangerKey };
  const mf = new Miniflare({
    modules: true,
    modulesRules: [{ type: 'CompiledWasm', include: ['**/*.wasm'] }],
    scriptPath: join(__dirname, '../build/index.js'),
    compatibilityDate: '2026-02-27',
    bindings: {
      SITES_SD_DID: service,
      SITES_AUDIENCE_DID: audience,
      SITES_PLC_URL: 'https://plc.example.com',
      SITES_SD_URL: 'https://sitesd.example.com',
    },
    d1Databases: ['SITES_DB'],
    kvNamespaces: ['SITES'],
    r2Buckets: ['SITES_BUCKET'],
    async outboundService(request) {
      const url = new URL(request.url);
      if (url.hostname === 'plc.example.com') {
        const did = url.pathname.slice(1);
        if (keys[did]) {
          return Response.json({
            id: did,
            verificationMethod: [{ id: '#atproto', publicKeyMultibase: keys[did].multibase }],
          });
        }
        if (did === oldRepo && plcAnswer) return plcAnswer();
        assert.ok([oldRepo, sibling, replacement].includes(did), request.url);
        return Response.json({
          id: did,
          service: [{ id: '#tangled_knot', type: 'TangledKnot', serviceEndpoint: `https://${knot}` }],
        });
      }
      if (url.hostname === 'sitesd.example.com') {
        assert.equal(url.pathname, '/deploy');
        return Response.json({});
      }
      assert.equal(url.hostname, knot);
      assert.equal(url.pathname, '/xrpc/com.atproto.repo.getRecord');
      assert.equal(url.searchParams.get('collection'), 'org.tangled.repo.manifest');
      assert.equal(url.searchParams.get('rkey'), 'self');
      const repo = url.searchParams.get('repo');
      if (repo === oldRepo) return knotAnswer ? knotAnswer() : manifest(repo, 'old');
      assert.equal(repo, replacement);
      return manifest(repo, 'new');
    },
  });
  t.after(() => mf.dispose());
  const db = await mf.getD1Database('SITES_DB');
  for (const migration of ['0001_init.sql', '0002_site_deploys_manual.sql']) {
    const sql = readFileSync(join(__dirname, '../migrations', migration), 'utf8');
    await db.batch(sql.split(';').map((s) => s.trim()).filter(Boolean).map((s) => db.prepare(s)));
  }
  const query = (sql, ...args) => db.prepare(sql).bind(...args);
  await db.batch([
    query('INSERT INTO domain_claims (did, domain) VALUES (?, ?)', owner, domain),
    query('INSERT INTO site_repos VALUES (?, ?, ?, ?, ?)', oldRepo, owner, 'old', 'old', knot),
    query('INSERT INTO site_repos VALUES (?, ?, ?, ?, ?)', sibling, owner, 'sibling', 'sibling', knot),
    query("INSERT INTO repo_sites (repo_did, branch, is_index, created, updated) VALUES (?, 'main', 1, '', '')", oldRepo),
    query("INSERT INTO repo_sites (repo_did, branch, is_index, created, updated) VALUES (?, 'main', 0, '', '')", sibling),
    query("INSERT INTO site_deploys (repo_did, branch, status, trigger, created_at) VALUES (?, 'main', 'success', 'push', '')", oldRepo),
  ]);
  if (withoutConfig) await query('DELETE FROM repo_sites WHERE repo_did = ?', oldRepo).run();
  const kv = await mf.getKVNamespace('SITES');
  await kv.put(domain, JSON.stringify({ did: owner, repos: oldMapping }));
  const bucket = await mf.getR2Bucket('SITES_BUCKET');
  const oldObject = `${owner}/old/site.html`;
  const siblingObject = `${owner}/sibling/index.html`;
  await bucket.put(oldObject, 'may be reused');
  await bucket.put(siblingObject, 'sibling');

  async function call(method, issuer, body = { repoDid: oldRepo }, lxm = method) {
    const headers = { 'content-type': 'application/json' };
    if (issuer) headers.authorization = `Bearer ${token(issuer, keys[issuer].privateKey, lxm)}`;
    return mf.dispatchFetch(`https://sites.example.com/xrpc/${method}`, {
      method: 'POST', headers, body: JSON.stringify(body),
    });
  }

  async function verify(repos, { oldStillConfigured = false, newIndex = false, oldFiles = true } = {}) {
    for (const table of ['site_repos', 'repo_sites']) {
      assert.equal(await query(`SELECT COUNT(*) AS count FROM ${table} WHERE repo_did = ?`, oldRepo).first('count'),
        oldStillConfigured ? 1 : 0);
      assert.equal(await query(`SELECT COUNT(*) AS count FROM ${table} WHERE repo_did = ?`, sibling).first('count'), 1);
    }
    const indexes = await query('SELECT repo_did FROM repo_sites WHERE is_index = 1').all();
    assert.deepEqual(indexes.results.map((row) => row.repo_did), newIndex ? [replacement] : oldStillConfigured ? [oldRepo] : []);
    assert.deepEqual(await query('SELECT did, domain, deleted FROM domain_claims').first(), { did: owner, domain, deleted: null });
    assert.equal(await query('SELECT COUNT(*) AS count FROM site_deploys WHERE repo_did = ?', oldRepo).first('count'), 1);
    assert.deepEqual(await kv.get(domain, 'json'), { did: owner, repos });
    assert.equal(Boolean(await bucket.head(oldObject)), oldFiles);
    assert.ok(await bucket.head(siblingObject));
  }
  return { call, service, verify };
}

async function expect(response, status, error) {
  const body = await response.json();
  assert.equal(response.status, status, JSON.stringify(body));
  if (error) assert.equal(body.error, error);
}
const notFound = () => Response.json({ error: 'RepoNotFound' }, { status: 400 });
const tombstone = () => Response.json({ message: `DID not available: ${oldRepo}` }, { status: 404 });
const saveReplacement = {
  repoDid: replacement, name: 'new', rkey: 'new', knot, branch: 'main', dir: '/', isIndex: true,
};

test('only sitesd can clean up a deleted repo; replay does nothing', async (t) => {
  const { call, service, verify } = await fixture(t, { knotAnswer: notFound });
  await expect(await call(cleanup), 403, 'AuthError');
  await expect(await call(cleanup, owner), 403, 'AuthError');
  await expect(await call(cleanup, service, undefined, update), 403, 'AuthError');
  await verify(oldMapping, { oldStillConfigured: true });
  await expect(await call(cleanup, service), 200);
  await verify(siblingMapping);
  await expect(await call(cleanup, service), 200);
  await verify(siblingMapping);
});

test('cleanup replay repairs KV when an earlier attempt only removed the config', async (t) => {
  const { call, service, verify } = await fixture(t, { knotAnswer: notFound, withoutConfig: true });
  await expect(await call(cleanup, service), 200);
  await verify(siblingMapping);
});

test('a deleted event for an unrelated DID or a live repo does not delete configs', async (t) => {
  const { call, service, verify } = await fixture(t);
  await expect(await call(cleanup, service, { repoDid: 'did:plc:unrelated' }), 200);
  await expect(await call(cleanup, service), 200);
  await verify(oldMapping, { oldStillConfigured: true });
});

test('the stored owner can disable a deleted repo without touching R2', async (t) => {
  const { call, verify } = await fixture(t, { knotAnswer: notFound });
  await expect(await call(disable, stranger), 404, 'RepoNotFound');
  await verify(oldMapping, { oldStillConfigured: true });
  await expect(await call(disable, owner), 200);
  await verify(siblingMapping);
});

test('disable still removes R2 files for a verified live repo', async (t) => {
  const { call, verify } = await fixture(t);
  await expect(await call(disable, owner), 200);
  await verify(siblingMapping, { oldFiles: false });
});

for (const [name, responses] of [
  ['knot RepoNotFound', { knotAnswer: notFound }],
  ['PLC tombstone', { plcAnswer: tombstone }],
]) {
  test(`an index save reclaims the slot after ${name}`, async (t) => {
    const { call, verify } = await fixture(t, responses);
    await expect(await call(update, owner, saveReplacement), 200);
    await verify({ ...siblingMapping, new: { rkey: 'new', is_index: true } }, { newIndex: true });
  });
}

for (const [name, responses] of [
  ['live repo', {}],
  ['temporary knot failure', { knotAnswer: () => Response.json({ error: 'RepoNotFound' }, { status: 503 }) }],
  ['generic knot 404', { knotAnswer: () => new Response('not found', { status: 404 }) }],
  ['missing manifest', { knotAnswer: () => Response.json({ error: 'RecordNotFound' }, { status: 400 }) }],
  ['missing PLC DID', { plcAnswer: () => Response.json({ message: `DID not registered: ${oldRepo}` }, { status: 404 }) }],
  ['temporary PLC failure', { plcAnswer: () => new Response('', { status: 504 }) }],
]) {
  test(`an index save leaves the other config alone on ${name}`, async (t) => {
    const { call, verify } = await fixture(t, responses);
    await expect(await call(update, owner, saveReplacement), 409, 'IndexSiteTaken');
    await verify(oldMapping, { oldStillConfigured: true });
  });
}
