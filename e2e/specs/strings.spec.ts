import { expect } from "@playwright/test";

import { getOk } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	button,
	type Ctx,
	flow,
	hydrant,
	link,
	menuItem,
	not,
	pds,
	placeholder,
	record,
	replacing,
	rkeyOf,
	starId,
	target,
	text,
	through,
	where
} from "../harness/flow";
import { get, until, xrpc } from "../harness/net";
import { acceptConfirm, pdsRecordUrl, recall, remember } from "../harness/shared";

const string = record("org.tangled.snippet.string");
const stringFilename = "notes.txt";
const stringBody = "the needle is in the haystack";
const newString = where("the new string form", () => "/strings/new");
const stringPage = where(
	"the string page",
	(ctx) => `/strings/${recall(ctx, "writer").handle}/${rkeyOf(ctx, string)}`
);
const stringsTab = where(
	"the writer's strings tab",
	(ctx) => `/${recall(ctx, "writer").handle}?tab=strings`
);
// the editor is a web component, its contenteditable is in a shadow root
const stringEditor = target("the string editor", (tab) =>
	tab.locator("diffs-container").getByRole("textbox")
);
const typeInEditor =
	(words: string, replace = false) =>
	async (ctx: Ctx) => {
		const editor = stringEditor.locate(ctx.page, ctx);
		const typed = ctx.page.getByText(`${Buffer.byteLength(words)} bytes`);
		// the editor drops keys when it redraws after the filename changes
		await until("the editor should hold what was typed", 30_000, async () => {
			await editor.click();
			await ctx.page.waitForTimeout(500);
			await ctx.page.keyboard.press("ControlOrMeta+a");
			if (!replace) await ctx.page.keyboard.press("Backspace");
			await editor.pressSequentially(words, { delay: 20 });
			const held = await typed.isVisible({ timeout: 1500 }).catch(() => false);
			return [held, held ? "it does" : "it does not"];
		});
	};

const stringOnPds = async (ctx: Ctx) => {
	const { value } = await getOk(
		pdsRecordUrl(recall(ctx, "writer").did, string.nsid, rkeyOf(ctx, string))
	);
	const blob = await get(
		xrpc(config.pdsUrl, "com.atproto.sync.getBlob", {
			did: recall(ctx, "writer").did,
			cid: value.snippet.content.ref.$link
		})
	);
	return { value, contents: blob.body as string };
};

const writtenString = (name: string) =>
	flow(name)
		.actor("writer")
		.step("remember the writer", remember("writer"))
		.open(newString)
		.fill(placeholder("main.rs"), stringFilename)
		.fill(placeholder("What this string is for"), "my notes")
		.step("types the content", typeInEditor(stringBody))
		.click(button("Publish"))
		.sends(
			string,
			pds,
			{
				record: {
					$type: string.nsid,
					snippet: { name: stringFilename },
					description: "my notes"
				}
			},
			"put"
		)
		.trace(string, through(pds, hydrant, bobbin))
		.at(stringPage)
		.sees(text(stringBody));

writtenString("creating a string")
	.step("the pds keeps the text in a blob", async (ctx) => {
		const { value, contents } = await stringOnPds(ctx);
		expect(value.snippet.name).toBe(stringFilename);
		expect(contents).toBe(stringBody);
	})
	.reload()
	.sees(text(stringBody))
	.sees(text("my notes"))
	.open(stringsTab)
	.sees(link(stringFilename));

const edited = "the needle moved to another haystack";

writtenString("editing a string")
	.click(button("Edit"))
	.fill(placeholder("What this string is for"), "my edited notes")
	.step("types the new content", typeInEditor(edited, true))
	.click(button("Save changes"))
	.sends(
		string,
		pds,
		replacing(string, {
			snippet: { name: stringFilename },
			description: "my edited notes"
		}),
		"put"
	)
	.trace(string, through(pds, hydrant, bobbin))
	.sees(text(edited))
	.sees(text("my edited notes"))
	.step("the pds keeps the new text", async (ctx) => {
		expect((await stringOnPds(ctx)).contents).toBe(edited);
	})
	.reload()
	.sees(text(edited))
	.sees(not(text(stringBody)));

writtenString("deleting a string")
	.step("agree to the confirm", acceptConfirm)
	.click(button(`More actions for ${stringFilename}`))
	.click(menuItem("Delete"))
	.sends(string, pds, replacing(string), "delete")
	.trace(string, through(pds, hydrant, bobbin))
	.at(stringsTab)
	.sees(not(link(stringFilename)))
	.open(stringPage)
	.sees(text("Page not found"));

writtenString("starring a string")
	.actor("fan")
	.open(stringPage)
	.click(button("Star"))
	.sends(
		starId,
		pds,
		(ctx) => ({
			record: {
				subject: {
					$type: "org.tangled.feed.star#record",
					record: { uri: ctx.get(string).uri, cid: ctx.get(string).cid }
				}
			}
		}),
		"create"
	)
	.sees(button("Starred"))
	.trace(starId, through(pds, hydrant, bobbin))
	.reload()
	.sees(button("Starred"))
	.open(where("the fan's starred tab", (ctx) => `/${ctx.actor.handle}?tab=starred`))
	.sees(
		target("the starred string", (tab, ctx) =>
			tab.getByRole("link", {
				name: `${recall(ctx, "writer").handle}/${rkeyOf(ctx, string)}`,
				exact: true
			})
		)
	);
