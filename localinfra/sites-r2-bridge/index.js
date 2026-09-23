// what sitesd's bridge client lists, puts and deletes in the worker's bucket
const BRIDGE_PATH = "/__tangled_r2/tangled-sites";

async function list(bucket, prefix) {
  const objects = [];
  let cursor;
  do {
    const page = await bucket.list({ prefix, cursor, limit: 1000 });
    for (const { key, size, etag } of page.objects) {
      objects.push({ key, size, etag });
    }
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  return Response.json(objects);
}

async function bridge(req, env, url) {
  const token = env.SITES_LOCAL_R2_TOKEN ?? "";
  if (!token || req.headers.get("Authorization") !== `Bearer ${token}`) {
    return new Response("Unauthorized", { status: 401 });
  }
  const bucket = env.SITES_BUCKET;
  if (req.method === "GET") {
    return list(bucket, url.searchParams.get("prefix") ?? "");
  }

  const key = url.searchParams.get("key");
  if (!key) return new Response("Bad Request", { status: 400 });
  switch (req.method) {
    case "PUT":
      await bucket.put(key, await req.arrayBuffer(), {
        httpMetadata: {
          contentType:
            req.headers.get("Content-Type") ?? "application/octet-stream",
        },
      });
      return new Response(null, { status: 204 });
    case "DELETE":
      await bucket.delete(key);
      return new Response(null, { status: 204 });
    default:
      return new Response("Method Not Allowed", { status: 405 });
  }
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    if (url.pathname === BRIDGE_PATH) return bridge(req, env, url);
    return env.SITES.fetch(req);
  },
};
