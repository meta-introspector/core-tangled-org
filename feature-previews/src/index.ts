// the feature previews map, kept in one durable object. only svfe reads it, with the read token
import { isHandle } from "@atcute/lexicons/syntax";
import { isFeature, isMember, MAX_BYTES, parse, type PreviewStore } from "./store";

export { PreviewStore } from "./store";

export interface Env {
  PREVIEWS: DurableObjectNamespace<PreviewStore>;
  FEATURE_PREVIEWS_TOKEN?: string;
  FEATURE_PREVIEWS_ADMIN_TOKEN?: string;
  RESOLVE_HANDLE_URL?: string;
}

type Role = "read" | "admin";

const RESOLVE_HANDLE_URL = "https://public.api.bsky.app/xrpc/com.atproto.identity.resolveHandle";
const ROUTE = /^\/previews(?:\/([^/]+)\/([^/]+))?$/;

const encoder = new TextEncoder();

const matches = (request: Request, token: string | undefined): boolean => {
  if (!token) return false;
  const given = encoder.encode(request.headers.get("authorization") ?? "");
  const want = encoder.encode(`Bearer ${token}`);
  return given.byteLength === want.byteLength && crypto.subtle.timingSafeEqual(given, want);
};

// both tokens are always compared so the time doesn't say which one was close
const authorize = (request: Request, env: Env): Role | undefined => {
  const admin = matches(request, env.FEATURE_PREVIEWS_ADMIN_TOKEN);
  const read = matches(request, env.FEATURE_PREVIEWS_TOKEN);
  return admin ? "admin" : read ? "read" : undefined;
};

const fail = (status: number, error: string, headers?: HeadersInit) => Response.json({ error }, { status, headers });

const etagMatches = (header: string | null, etag: string): boolean =>
  header?.split(",").some((candidate) => candidate.trim().replace(/^W\//, "") === etag) ?? false;

const resolve = async (handle: string, env: Env): Promise<string | Response> => {
  const url = new URL(env.RESOLVE_HANDLE_URL ?? RESOLVE_HANDLE_URL);
  url.searchParams.set("handle", handle);
  let res: Response;
  try {
    // workerd has no redirect: "error", and a redirect is a failure here anyway
    res = await fetch(url, { redirect: "manual", signal: AbortSignal.timeout(5_000) });
  } catch {
    return fail(502, "could not reach the handle resolver");
  }
  if (res.status >= 500) return fail(502, "the handle resolver failed");
  const did = res.ok ? ((await res.json().catch(() => null)) as { did?: unknown } | null)?.did : undefined;
  return typeof did === "string" && did !== "*" && isMember(did) ? did : fail(400, `could not resolve ${handle}`);
};

const member = async (value: string, env: Env): Promise<string | Response> => {
  if (isMember(value)) return value;
  return isHandle(value) ? resolve(value.toLowerCase(), env) : fail(400, "member must be *, a did or a handle");
};

const list = (store: DurableObjectStub<PreviewStore>, request: Request) =>
  store.read().then(({ body, etag }) => {
    const headers = { etag, "cache-control": "no-cache" };
    if (etagMatches(request.headers.get("if-none-match"), etag)) return new Response(null, { status: 304, headers });
    return new Response(request.method === "HEAD" ? null : body, {
      headers: { ...headers, "content-type": "application/json" },
    });
  });

const replace = async (store: DurableObjectStub<PreviewStore>, request: Request) => {
  const text = await request.text();
  if (encoder.encode(text).byteLength > MAX_BYTES) return fail(400, "previews are too large");
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return fail(400, "invalid json");
  }
  const { body, etag } = await store.replace(parse(value));
  return new Response(body, { headers: { etag, "content-type": "application/json" } });
};

const change = async (
  store: DurableObjectStub<PreviewStore>,
  request: Request,
  env: Env,
  feature: string,
  raw: string,
) => {
  if (!isFeature(feature)) return fail(400, "invalid feature");
  let value: string;
  try {
    value = decodeURIComponent(raw);
  } catch {
    return fail(400, "invalid member");
  }
  const did = await member(value, env);
  if (did instanceof Response) return did;
  const members = await (request.method === "POST" ? store.add(feature, did) : store.remove(feature, did));
  return Response.json({ feature, member: value, did, members });
};

const handle = async (request: Request, env: Env): Promise<Response> => {
  const role = authorize(request, env);
  if (!role) return fail(401, "unauthorized");

  const route = ROUTE.exec(new URL(request.url).pathname);
  if (!route) return fail(404, "not found");
  const [, feature, raw] = route;

  const allowed = feature ? ["POST", "DELETE"] : ["GET", "HEAD", "PUT"];
  if (!allowed.includes(request.method)) return fail(405, "method not allowed", { allow: allowed.join(", ") });
  if (role !== "admin" && request.method !== "GET" && request.method !== "HEAD") return fail(403, "forbidden");

  const store = env.PREVIEWS.get(env.PREVIEWS.idFromName("global"));
  try {
    if (feature) return await change(store, request, env, feature, raw);
    return request.method === "PUT" ? await replace(store, request) : await list(store, request);
  } catch (error) {
    if (error instanceof RangeError) return fail(400, error.message);
    throw error;
  }
};

export default { fetch: handle } satisfies ExportedHandler<Env>;
