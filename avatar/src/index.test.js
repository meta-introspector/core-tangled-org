import { createHmac } from "node:crypto";
import { afterEach, describe, expect, it, vi } from "vitest";
import worker from "./index.js";
import { avatarWidths } from "../../web/src/lib/avatarWidths.ts";
import { widthFor } from "./size.js";

const env = {
  AVATAR_SHARED_SECRET: "s3cret",
  BOBBIN_URL: "https://bobbin.test",
};
const did = "did:plc:alice";
const signed = (query) =>
  `https://avatar.test/${createHmac("sha256", "s3cret").update(did).digest("hex")}/${did}${query}`;

const upstream = (blobType) =>
  vi.fn(async (url) => {
    if (url.includes("resolveMiniDoc"))
      return Response.json({ did, pds: "https://pds.test" });
    if (url.includes("getRecord"))
      return Response.json({
        value: { avatar: { ref: { $link: "bafyavatar" } } },
      });
    return new Response("img", { headers: { "Content-Type": blobType } });
  });

const serve = async (query, fetch) => {
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("caches", {
    default: { match: async () => undefined, put: async () => {} },
  });
  return worker.fetch(new Request(signed(query)), env);
};

afterEach(() => vi.unstubAllGlobals());

describe("widthFor", () => {
  it.each(avatarWidths)("resizes to %i", (width) => {
    expect(widthFor(String(width))).toBe(width);
  });

  it.each([null, "", "100", "abc"])(
    "leaves %s at the original size",
    (size) => {
      expect(widthFor(size)).toBeNull();
    },
  );
});

describe("fetch", () => {
  it("asks cloudflare to resize every width the web app uses", async () => {
    const fetch = upstream("image/jpeg");
    const res = await serve("?size=192", fetch);
    expect(fetch.mock.calls.at(-1)[1]).toEqual({
      cf: { image: { format: "webp", width: 192, height: 192, fit: "cover" } },
    });
    expect(res.headers.get("Content-Type")).toBe("image/webp");
  });

  it("keeps the blob's type when it serves the original", async () => {
    const fetch = upstream("image/jpeg");
    const res = await serve("", fetch);
    expect(fetch.mock.calls.at(-1)[1]).toEqual({});
    expect(res.headers.get("Content-Type")).toBe("image/jpeg");
  });
});
