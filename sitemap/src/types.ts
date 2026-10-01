export interface Env {
  SITEMAP_KV: KVNamespace;
  SITEMAP_BUCKET: R2Bucket;
  BASE_URL?: string;
  HYDRANT_URL?: string;
  SHARD_MAX_URLS?: string;
  SHARD_MAX_BYTES?: string;
  SYNC_BATCH_SIZE?: string;
}

export interface RecordValue {
  name?: string;
  createdAt?: string;
  [key: string]: unknown;
}

export interface UrlEntry {
  loc: string;
  lastmod?: string;
  changefreq?: 'always' | 'hourly' | 'daily' | 'weekly' | 'monthly' | 'yearly' | 'never';
  priority?: number;
}

export interface ShardInfo {
  index: number;
  filename: string;
  count: number;
  uncompressedBytes: number;
  sealed: boolean;
  lastmod: string;
}

export interface WorkerState {
  cursor: string;
  lastSyncAt: string;
  totalUrls: number;
  shards: ShardInfo[];
}
