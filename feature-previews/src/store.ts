import { DurableObject } from "cloudflare:workers";
import { isDid } from "@atcute/lexicons/syntax";

export type Previews = Record<string, string[]>;

export interface Snapshot {
  body: string;
  etag: string;
}

// svfe refuses anything bigger, so refuse to store it
export const MAX_BYTES = 64 * 1024;

const FEATURE = /^[a-z0-9][a-z0-9-]{0,63}$/;
const EMPTY = "{}";

const encoder = new TextEncoder();

export const isFeature = (value: string): boolean => FEATURE.test(value);

// same rule as svfe's isMember
export const isMember = (value: unknown): boolean => typeof value === "string" && (value === "*" || isDid(value));

// RangeError is one of the few error types that keeps its class over rpc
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

// sorted and deduplicated so the same state always has the same bytes, and so the same etag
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

  // no prototype, so a feature called "constructor" is just a missing key
  #parse(body: string): Previews {
    return Object.assign(Object.create(null), JSON.parse(body));
  }

  #body(): string {
    return this.ctx.storage.kv.get<string>("previews") ?? EMPTY;
  }

  // the kv api is synchronous, so a read-modify-write can't interleave with another request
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

  // the last member out takes the feature with it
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
