import { describe, it, expect } from "bun:test";
import worker, { decodePayload } from "../index";

describe("worker fetch and GET payload decoding", () => {
  it("decodes JSON payload directly", () => {
    const obj = { type: "repository", repoName: "test" };
    expect(decodePayload(JSON.stringify(obj))).toEqual(obj);
  });

  it("decodes base64url payload", () => {
    const obj = { type: "repository", repoName: "test" };
    const jsonStr = JSON.stringify(obj);
    const b64 = Buffer.from(jsonStr, "utf-8").toString("base64url");
    expect(decodePayload(b64)).toEqual(obj);
  });

  it("decodes multibyte UTF-8 payload with emoji and CJK characters", () => {
    const obj = { type: "issue", title: "バグ修正 🦀 & 🚀", repoName: "core" };
    const jsonStr = JSON.stringify(obj);
    const b64 = Buffer.from(jsonStr, "utf-8").toString("base64url");
    expect(decodePayload(b64)).toEqual(obj);
  });

  it("rejects non-GET/POST methods", async () => {
    const req = new Request("http://localhost/card", { method: "DELETE" });
    const res = await worker.fetch(req, { ENVIRONMENT: "test" });
    expect(res.status).toBe(405);
  });

  it("returns 400 for GET without payload", async () => {
    const req = new Request("http://localhost/card", { method: "GET" });
    const res = await worker.fetch(req, { ENVIRONMENT: "test" });
    expect(res.status).toBe(400);
  });
});
