import type { JetstreamEvent } from '@atcute/jetstream';
import type { RecordValue, UrlEntry } from './types';
import { sanitizeLastmod } from './xml';

// deletes carry no record and only the at-uri finds the url
export type ExtractedAction =
  | { type: 'delete'; uri: string }
  | { type: 'upsert'; uri: string; did: string; url: string; entry: UrlEntry };

interface CollectionSpec {
  locate: (did: string, rkey: string, record: RecordValue) => { owner: string; path: string } | null;
  changefreq: UrlEntry['changefreq'];
  priority: number;
}

export const COLLECTION_SPECS: Record<string, CollectionSpec> = {
  // lives in the repo's own did, and the web finds it by owner and name
  'org.tangled.repo.manifest': {
    locate: (_did, _rkey, record) => {
      const { owner, name } = (record.declaration ?? {}) as { owner?: unknown; name?: unknown };
      return typeof owner === 'string' && typeof name === 'string' && owner.startsWith('did:') && name
        ? { owner, path: `${owner}/${name}` }
        : null;
    },
    changefreq: 'daily',
    priority: 0.8,
  },
  'org.tangled.actor.profile': {
    locate: (did) => ({ owner: did, path: did }),
    changefreq: 'daily',
    priority: 0.8,
  },
  'org.tangled.snippet.string': {
    locate: (did, rkey) => ({ owner: did, path: `strings/${did}/${rkey}` }),
    changefreq: 'weekly',
    priority: 0.6,
  },
};

// owners are dids here so a url never moves when someone changes handle, and
// rendering swaps the handle in
export function extractUrlAction(
  event: JetstreamEvent,
  baseUrl: string,
  now = new Date(),
): ExtractedAction | null {
  if (event.kind !== 'commit') {
    return null;
  }

  const { collection, rkey } = event.commit;
  const spec = COLLECTION_SPECS[collection];
  if (!spec) {
    return null;
  }

  const uri = `at://${event.did}/${collection}/${rkey}`;
  if (event.commit.operation === 'delete') {
    return { type: 'delete', uri };
  }

  const record = event.commit.record as RecordValue;
  const located = spec.locate(event.did, rkey, record);
  if (!located) {
    return { type: 'delete', uri };
  }

  const url = `${baseUrl.replace(/\/+$/, '')}/${located.path}`;
  const lastmod = sanitizeLastmod(record.createdAt as string | undefined, now);
  return {
    type: 'upsert',
    uri,
    did: located.owner,
    url,
    entry: {
      loc: url,
      lastmod,
      changefreq: spec.changefreq,
      priority: spec.priority,
    },
  };
}
