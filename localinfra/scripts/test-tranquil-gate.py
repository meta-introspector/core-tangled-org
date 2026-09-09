"""Live Compose delegation smoke test; creates isolated development fixtures."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import urllib.parse
IMAGE = 'localhost/tangled_init-accounts:latest'
BASE = [os.environ.get('CONTAINER_ENGINE', 'podman'), 'run', '--rm', '--network', 'tangled_tngl', IMAGE]

def call(url, payload=None, token=None):
    args = BASE + ['curl', '--max-time', '30', '-sS', '-w', '\n%{http_code}', url]
    if payload is not None:
        args += ['-H', 'Content-Type: application/json', '-d', json.dumps(payload)]
    if token:
        args += ['-H', 'Authorization: Bearer ' + token]
    result = subprocess.run(args, text=True, capture_output=True, check=True).stdout
    body, status = result.rsplit('\n', 1)
    return (int(status), json.loads(body))

def expect(status, result, want):
    assert status == want, (status, result)
    return result
invite = subprocess.run([os.environ.get('CONTAINER_ENGINE', 'podman'), 'run', '--rm', '--network', 'tangled_tngl', '--env-file', 'localinfra/pds.env', IMAGE, 'sh', '-c', 'curl -fsS -u "admin:$PDS_ADMIN_PASSWORD" -H "Content-Type: application/json" -d \'{"useCount":1}\' http://pds:3000/xrpc/com.atproto.server.createInviteCode'], text=True, capture_output=True, check=True)
name = 'gc' + str(time.time_ns())[-12:]
s, account = call('http://pds:3000/xrpc/com.atproto.server.createAccount', {'handle': name + '.pds.tngl.boltless.dev', 'email': name + '@example.com', 'password': 'Gate-Smoke9!', 'inviteCode': json.loads(invite.stdout)['code']})
expect(s, account, 200)
actor = account['did']
access = account['accessJwt']
CREATE = 'farm.tranquil.delegation.createAccount'
LIST = 'farm.tranquil.delegation.listControlledAccounts'

def jwt(lxm=CREATE, aud='did:web:tranquil.tngl.boltless.dev', access=access, pds='pds'):
    s, b = call(f'http://{pds}:3000/xrpc/com.atproto.server.getServiceAuth?' + urllib.parse.urlencode({'aud': aud, 'lxm': lxm}), token=access)
    return expect(s, b, 200)['token']
endpoint = 'http://tranquil-gate:3100/xrpc/sh.tangled.delegation.createAccount'

def request(i, create=None, list_token=None):
    return call(endpoint, {'handle': f'{name}-{i}.tranquil.tngl.boltless.dev', 'listServiceAuth': list_token or jwt(LIST)}, create or jwt())
s, b = request(1)
expect(s, b, 403)
assert b['error'] == 'VerifiedEmailRequired', b
print('PASS unverified email denied', flush=True)
fixture = json.dumps({'did': actor, 'email': name + '@example.com'}) + '\n'
subprocess.run([os.environ.get('CONTAINER_ENGINE', 'podman'), 'exec', '-i', 'tangled_deliberi_1', 'sh', '-c', 'cat >/tmp/gate-smoke.jsonl && /usr/local/bin/deliberi-bootstrap --file /tmp/gate-smoke.jsonl'], input=fixture, text=True, capture_output=True, check=True)
if '--browser-fixture' in sys.argv:
    Path('/tmp/web-org-fixture.json').write_text(json.dumps({'handle': account['handle'], 'did': actor, 'org': 'wo' + str(time.time_ns())[-12:]}))
    sys.exit(0)
s, b = request(1, list_token=jwt(CREATE))
assert s == 403, (s, b)
print('PASS invalid list method denied', flush=True)
s, b = call(endpoint, {'handle': name + '-missing.tranquil.tngl.boltless.dev', 'listServiceAuth': jwt(LIST)})
expect(s, b, 401)
print('PASS missing service auth denied', flush=True)
created = []
for i in range(1, 4):
    if i == 3:
        subprocess.run([os.environ.get('CONTAINER_ENGINE', 'podman'), 'restart', 'tangled_tranquil-gate_1'], check=True, capture_output=True)
        for attempt in range(30):
            try:
                status, body = call('http://tranquil-gate:3100/xrpc/_health')
                if status == 200:
                    break
            except subprocess.CalledProcessError:
                pass
            time.sleep(1)
        else:
            raise AssertionError('Gate did not become healthy after restart')
        print('PASS gate restarted before checking persisted quota', flush=True)
    c = jwt()
    l = jwt(LIST)
    s, b = request(i, c, l)
    if i < 3:
        expect(s, b, 200)
        assert b['controllerDid'] == actor, b
        created.append(b['did'])
        print('PASS remote creation', i, flush=True)
    else:
        expect(s, b, 403)
        assert b['error'] == 'DelegateLimitReached', b
        print('PASS third delegate denied', flush=True)
    s, b = request(i, c, l)
    assert 400 <= s < 500, (s, b)
# A valid token for a different controller must not change whose quota is counted.
s, other = call('http://pds:3000/xrpc/com.atproto.server.createSession', {
    'identifier': 'bob.pds.tngl.boltless.dev', 'password': 'password'})
expect(s, other, 200)
s, b = request('mixed', list_token=jwt(LIST, access=other['accessJwt']))
expect(s, b, 403)
assert b['error'] == 'InvalidServiceAuth', b
print('PASS different list-token issuer rejected before creating a third account', flush=True)
s, b = call('http://tranquil:3000/xrpc/_delegation.listControlledAccounts', token=jwt(LIST))
expect(s, b, 200)
assert {a['did'] for a in b['accounts']} == set(created), b
assert all((a['grantedScopes'] and a['grantedAt'] for a in b['accounts'])), b
print('PASS issuer-based listing, scopes, grant times and replay protection', flush=True)
s, b = call('http://tranquil:3000/xrpc/_delegation.listControlledAccounts', token=jwt(CREATE))
assert 400 <= s < 500, (s, b)
s, b = call('http://tranquil:3000/xrpc/_delegation.listControlledAccounts', token=jwt(LIST, aud='did:web:wrong.example'))
assert 400 <= s < 500, (s, b)
print('PASS Tranquil rejects wrong method and audience', flush=True)
print(json.dumps({'actor': actor, 'name': name, 'delegates': created}), flush=True)
print('PASS all open-registration checks', flush=True)
