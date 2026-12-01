import { DurableObject } from "cloudflare:workers";
import { isDid } from "@atcute/lexicons/syntax";

export type Previews = Record<string, string[]>;

export interface Snapshot {
  body: string;
  etag: string;
}

// svfe refuses anything bigger
export const MAX_BYTES = 64 * 1024;

const FEATURE = /^[a-z0-9][a-z0-9-]{0,63}$/;
const EMPTY = "{}";

const encoder = new TextEncoder();

export const isFeature = (value: string): boolean => FEATURE.test(value);

// svfe checks members the same way
export const isMember = (value: unknown): boolean => typeof value === "string" && (value === "*" || isDid(value));

// only a few errors keep their class over rpc, index.ts relies on RangeError
export const parse = (value: unknown): Previews => {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new RangeError("expected an object of features");
  }
  const previews: Previews = {};
  for (const [feature, members] of Object.entries(value)) {
    if (!isFeature(feature)) throw new RangeError(`invalid feature: ${feature}`);
    if (!Array.isArray(members) || !members.every(isMember)) {
      throw new RangeError(`members of ${feature} must be "*" or dids`);
    }
    previews[feature] = members;
  }
  return previews;
};

// the etag hashes these bytes, same state has to give same bytes
const serialize = (previews: Previews): string => {
  const body = JSON.stringify(
    Object.fromEntries(
      Object.entries(previews)
        .sort(([a], [b]) => (a < b ? -1 : 1))
        .map(([feature, members]) => [feature, [...new Set(members)].sort()]),
    ),
  );
  if (encoder.encode(body).byteLength > MAX_BYTES) throw new RangeError("previews are too large");
  return body;
};

const digest = async (body: string): Promise<string> => {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", encoder.encode(body)));
  return `"${[...hash.slice(0, 16)].map((byte) => byte.toString(16).padStart(2, "0")).join("")}"`;
};

export class PreviewStore extends DurableObject {
  #cached?: Snapshot;

  // no prototype, so a feature named "constructor" is an ordinary key
  #parse(body: string): Previews {
    return Object.assign(Object.create(null), JSON.parse(body));
  }

  #body(): string {
    return this.ctx.storage.kv.get<string>("previews") ?? EMPTY;
  }

  // kv is sync, no other request can run between the read and this write
  #save(previews: Previews): string {
    const body = serialize(previews);
    this.ctx.storage.kv.put("previews", body);
    return body;
  }

  async #snapshot(body: string): Promise<Snapshot> {
    if (this.#cached?.body !== body) this.#cached = { body, etag: await digest(body) };
    return this.#cached;
  }

  async read(): Promise<Snapshot> {
    return this.#snapshot(this.#body());
  }

  async replace(previews: Previews): Promise<Snapshot> {
    return this.#snapshot(this.#save(previews));
  }

  async add(feature: string, member: string): Promise<string[]> {
    const previews = this.#parse(this.#body());
    previews[feature] = [...(previews[feature] ?? []), member];
    return this.#members(this.#save(previews), feature);
  }

  async remove(feature: string, member: string): Promise<string[]> {
    const previews = this.#parse(this.#body());
    previews[feature] = (previews[feature] ?? []).filter((existing) => existing !== member);
    if (!previews[feature].length) delete previews[feature];
    return this.#members(this.#save(previews), feature);
  }

  #members(body: string, feature: string): string[] {
    return this.#parse(body)[feature] ?? [];
  }
}
