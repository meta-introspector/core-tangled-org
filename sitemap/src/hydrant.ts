import type { HydrantEvent, HydrantRecordValue, UrlEntry } from './types';
import { sanitizeLastmod } from './xml';

// uri is the record's at-uri, deletes carry no record so it's what finds their url
export type ExtractedAction =
  | { type: 'delete'; uri: string; url: string }
  | { type: 'upsert'; uri: string; url: string; entry: UrlEntry };

interface CollectionSpec {
  buildPath: (owner: string, rkey: string, record?: HydrantRecordValue) => string;
  changefreq: UrlEntry['changefreq'];
  priority: number;
}

export const COLLECTION_SPECS: Record<string, CollectionSpec> = {
  'sh.tangled.repo': {
    buildPath: (owner, rkey, record) => `${owner}/${(record?.name as string) || rkey}`,
    changefreq: 'daily',
    priority: 0.8,
  },
  'sh.tangled.actor.profile': {
    buildPath: (owner) => owner,
    changefreq: 'daily',
    priority: 0.8,
  },
  'sh.tangled.string': {
    buildPath: (owner, rkey) => `${owner}/strings/${rkey}`,
    changefreq: 'weekly',
    priority: 0.6,
  },
};

// owners are dids rather than handles, so a url never moves when someone
// changes handle, and the web redirects it to the handle anyway
export function extractUrlAction(
  event: HydrantEvent,
  baseUrl: string,
  now = new Date(),
): ExtractedAction | null {
  if (event.type !== 'record' || !event.record) {
    return null;
  }

  const { collection, rkey, action, did, record } = event.record;
  const spec = COLLECTION_SPECS[collection];
  if (!spec) {
    return null;
  }

  const uri = `at://${did}/${collection}/${rkey}`;
  const normalizedBase = baseUrl.replace(/\/+$/, '');
  const path = spec.buildPath(did, rkey, record);
  const url = `${normalizedBase}/${path}`;

  if (action === 'delete') {
    return { type: 'delete', uri, url };
  }

  const lastmod = sanitizeLastmod(record?.createdAt as string | undefined, now);
  return {
    type: 'upsert',
    uri,
    url,
    entry: {
      loc: url,
      lastmod,
      changefreq: spec.changefreq,
      priority: spec.priority,
    },
  };
}
