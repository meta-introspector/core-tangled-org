import { describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";

const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";

let blobText = "";
const pdsFetch = vi.fn<Fetch>(async (input) => {
	expect(new Request(input).url).toBe(
		`https://pds.tangled.local/xrpc/com.atproto.sync.getBlob?did=did%3Aplc%3Aalice&cid=${BLOB_CID}`
	);
	return new Response(blobText);
});

const eventFor = (rkey: string, extra: Record<string, unknown> = {}) => ({
	params: { handle: "alice.tangled.org", rkey },
	fetch: pdsFetch,
	request: new Request(`https://tangled.org/strings/alice.tangled.org/${rkey}/raw`),
	...extra
});

const mockRecord = (cid: string, name: string, contents: string) => {
	blobText = contents;
	vi.doMock("#lib/server/config.ts", () => ({
		getPublicConfig: () => ({ bobbinUrl: "https://bobbin.tangled.local" })
	}));
	vi.doMock("#lib/api/identity.ts", () => ({
		resolveMiniDoc: async () => ({
			did: "did:plc:alice",
			handle: "alice.tangled.org",
			pds: "https://pds.tangled.local"
		})
	}));
	vi.doMock("#lib/api/records.ts", () => ({
		getString: async () => ({
			uri: "at://did:plc:alice/org.tangled.snippet.string/3l7abc",
			cid,
			value: {
				snippet: {
					name,
					content: {
						$type: "blob",
						ref: { $link: BLOB_CID },
						mimeType: "text/plain",
						size: 1
					}
				}
			}
		})
	}));
};

describe("strings route raw endpoint", () => {
	it("returns raw contents for a valid string", async () => {
		vi.resetModules();
		mockRecord("bafyrei123", "hello.rs", 'fn main() { println!("hello"); }');

		const { GET } = await import("./raw/+server");
		const response = await GET(eventFor("3l7abc") as unknown as Parameters<typeof GET>[0]);

		expect(response.status).toBe(200);
		expect(response.headers.get("content-type")).toBe("text/plain; charset=utf-8");
		expect(response.headers.get("etag")).toBe('"bafyrei123"');
		expect(response.headers.get("x-content-type-options")).toBe("nosniff");
		expect(response.headers.get("content-disposition")).toBe(
			`inline; filename="hello.rs"; filename*=UTF-8''hello.rs`
		);
		const text = await response.text();
		expect(text).toBe('fn main() { println!("hello"); }');
	});

	it("answers 304 when the cid still matches", async () => {
		vi.resetModules();
		mockRecord("bafyrei123", "hello.rs", "contents");

		const { GET } = await import("./raw/+server");
		const event = eventFor("3l7abc", {
			request: new Request("https://tangled.org/strings/alice.tangled.org/3l7abc/raw", {
				headers: { "if-none-match": '"bafyrei123"' }
			})
		});
		const response = await GET(event as unknown as Parameters<typeof GET>[0]);

		expect(response.status).toBe(304);
		expect(response.headers.get("etag")).toBe('"bafyrei123"');
		expect(await response.text()).toBe("");
	});

	it("strips quotes and newlines out of the disposition filename", async () => {
		vi.resetModules();
		mockRecord("bafyrei123", 'we"ird\nname.css', "contents");

		const { GET } = await import("./raw/+server");
		const response = await GET(eventFor("3l7abc") as unknown as Parameters<typeof GET>[0]);

		expect(response.headers.get("content-disposition")).toBe(
			"inline; filename=\"we_ird_name.css\"; filename*=UTF-8''we%22ird_name.css"
		);
	});

	it("keeps a non-latin-1 filename out of the quoted parameter", async () => {
		vi.resetModules();
		mockRecord("bafyrei123", "日本.txt", "contents");

		const { GET } = await import("./raw/+server");
		const response = await GET(eventFor("3l7abc") as unknown as Parameters<typeof GET>[0]);

		const disposition = response.headers.get("content-disposition") ?? "";
		expect(disposition.split("").every((char) => char.charCodeAt(0) < 0x80)).toBe(true);
		expect(disposition).toBe(
			"inline; filename=\"__.txt\"; filename*=UTF-8''%E6%97%A5%E6%9C%AC.txt"
		);
	});

	it("returns 404 when string does not exist", async () => {
		vi.resetModules();
		vi.doMock("#lib/server/config.ts", () => ({
			getPublicConfig: () => ({ bobbinUrl: "https://bobbin.tangled.local" })
		}));
		vi.doMock("#lib/api/identity.ts", () => ({
			resolveMiniDoc: async () => ({ did: "did:plc:alice", handle: "alice.tangled.org" })
		}));
		vi.doMock("#lib/api/records.ts", () => ({
			getString: async () => {
				throw new Error("not found");
			}
		}));

		const { GET } = await import("./raw/+server");
		await expect(
			GET(eventFor("3l7nonexistent") as unknown as Parameters<typeof GET>[0])
		).rejects.toMatchObject({ status: 404 });
	});
});
