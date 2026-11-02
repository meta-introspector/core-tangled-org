import { expect, userEvent, waitFor } from "storybook/test";
import type { PlayContext } from "#storybook/play.ts";
import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";

export const reactionSubjectUri = "at://did:plc:example/sh.tangled.repo.issue/3kabc";
export const reactionCid = "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e";

export const thumbsUp: ReactionGroup = {
	kind: "👍",
	count: 3,
	users: [
		{ did: "did:plc:bob", handle: "bob.tngl.sh" },
		{ did: "did:plc:charlie", handle: "charlie.tngl.sh" },
		{ did: "did:plc:david", handle: "david.tngl.sh" }
	],
	isReacted: false
};

export const reactionWrite = (pathname: string): Response =>
	pathname.includes("putRecord")
		? Response.json({
				uri: "at://did:plc:alice/org.tangled.feed.reaction/3lknew",
				cid: reactionCid
			})
		: Response.json({});

export const chip = (canvas: PlayContext["canvas"], kind: string) =>
	canvas.getByRole("button", { name: new RegExp(`^${kind}`) });

export const chipCount = (canvas: PlayContext["canvas"], kind: string, count: number) =>
	waitFor(() => expect(chip(canvas, kind)).toHaveAttribute("data-count", String(count)));

export const staleAfterChip = async ({ canvas }: PlayContext) => {
	await userEvent.click(await canvas.findByRole("button", { name: /^👍/ }));
	await chipCount(canvas, "👍", 4);
	await userEvent.click(canvas.getByRole("button", { name: "Re-read" }));
	await chipCount(canvas, "👍", 4);
};

export const staleAfterPicker = async ({ canvas }: PlayContext) => {
	await userEvent.click(await canvas.findByRole("button", { name: "React" }));
	await userEvent.click(await canvas.findByRole("button", { name: "React with 🎉" }));
	await chipCount(canvas, "🎉", 1);
	await userEvent.click(canvas.getByRole("button", { name: "Re-read" }));
	await chipCount(canvas, "🎉", 1);
};
