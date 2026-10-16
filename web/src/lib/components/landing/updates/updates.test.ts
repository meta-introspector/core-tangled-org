import { describe, expect, it } from "vitest";
import { ago, date, fromBskyFeed, type BskyFeed } from "#lib/components/landing/updates/updates.ts";

const author = {
	did: "did:plc:wshs7t2adsemcrrd4snkeqli",
	handle: "tangled.org",
	displayName: "Tangled",
	avatar: "https://cdn.bsky.app/avatar.jpg"
};

const post = (rkey: string, extra: Record<string, unknown> = {}) => ({
	post: {
		uri: `at://${author.did}/app.bsky.feed.post/${rkey}`,
		author,
		record: { text: `post ${rkey}`, createdAt: "2026-10-01T10:00:00.000Z" },
		indexedAt: "2026-10-01T10:00:01.000Z",
		likeCount: 3,
		repostCount: 2,
		replyCount: 1,
		...extra
	}
});

describe("fromBskyFeed", () => {
	it("maps a post to a social card linking to it on Bluesky", () => {
		const [card] = fromBskyFeed({ feed: [post("abc")] } as BskyFeed);
		expect(card).toMatchObject({
			kind: "social",
			href: "https://bsky.app/profile/tangled.org/post/abc",
			name: "Tangled",
			handle: "tangled.org",
			text: "post abc",
			counts: [3, 2, 1]
		});
	});

	it("takes a post's first picture, through record-with-media too", () => {
		const feed = {
			feed: [
				post("a", {
					embed: {
						$type: "app.bsky.embed.images#view",
						images: [{ thumb: "https://img/1", alt: "one" }, { thumb: "https://img/2" }]
					}
				}),
				post("b", {
					embed: {
						$type: "app.bsky.embed.recordWithMedia#view",
						media: {
							$type: "app.bsky.embed.images#view",
							images: [{ thumb: "https://img/3" }]
						}
					}
				})
			]
		} as BskyFeed;
		const [a, b] = fromBskyFeed(feed);
		expect(a).toMatchObject({ image: { src: "https://img/1", alt: "one" } });
		expect(b).toMatchObject({ image: { src: "https://img/3", alt: "" } });
	});

	it("keeps any other link as the post's link card", () => {
		const [card] = fromBskyFeed({
			feed: [
				post("l", {
					embed: {
						$type: "app.bsky.embed.external#view",
						external: {
							uri: "https://www.example.com/naut",
							title: "naut",
							description: "",
							thumb: "https://img/naut"
						}
					}
				})
			]
		} as BskyFeed);
		expect(card).toMatchObject({
			kind: "social",
			link: { host: "example.com", title: "naut", thumb: "https://img/naut" }
		});
		expect(card).toHaveProperty("image", undefined);
		expect(card).toHaveProperty("link.description", undefined);
	});

	it("turns a link to the blog into a blog card", () => {
		const [card] = fromBskyFeed({
			feed: [
				post("blog", {
					embed: {
						$type: "app.bsky.embed.external#view",
						external: {
							uri: "https://blog.tangled.org/bobbin",
							title: "Introducing Bobbin",
							description: "A diskless AppView.",
							thumb: "https://img/bobbin"
						}
					}
				})
			]
		} as BskyFeed);
		expect(card).toMatchObject({
			kind: "blog",
			href: "https://blog.tangled.org/bobbin",
			title: "Introducing Bobbin",
			summary: "A diskless AppView.",
			image: { src: "https://img/bobbin" }
		});
	});

	it("skips bare quote posts and shows a reposted post once", () => {
		const cards = fromBskyFeed({
			feed: [
				post("a"),
				post("a"),
				post("q", { embed: { $type: "app.bsky.embed.record#view" } }),
				post("b")
			]
		} as BskyFeed);
		expect(cards.map((c) => c.id.split("/").pop())).toEqual(["a", "b"]);
	});

	it("stops at the count", () => {
		const feed = { feed: ["a", "b", "c"].map((k) => post(k)) } as BskyFeed;
		expect(fromBskyFeed(feed, 2)).toHaveLength(2);
	});
});

describe("ago", () => {
	const now = Date.parse("2026-10-15T12:00:00Z");
	it.each([
		["2026-10-15T11:58:00Z", "2m"],
		["2026-10-15T09:00:00Z", "3h"],
		["2026-10-12T12:00:00Z", "3d"],
		["2026-09-01T12:00:00Z", "6w"],
		["2026-07-13T12:00:00Z", "Jul 13, 2026"]
	])("%s → %s", (at, out) => expect(ago(at, now)).toBe(out));
});

describe("date", () => {
	it("pads the day", () => expect(date("2026-10-08T12:00:00Z")).toBe("Oct 08, 2026"));
});
