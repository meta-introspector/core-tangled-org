<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { knotOf } from "#lib/api/syntax.ts";
	import MessageSquarePlus from "$icon/message-square-plus";
	import Pencil from "$icon/pencil";
	import CommentEditor from "#lib/components/comment/CommentEditor.svelte";
	import {
		sampleComments,
		sampleMarkup,
		sampleSubjectCid,
		sampleSubjectUri
	} from "#fixtures/comments.ts";

	const { mine } = sampleComments;

	const editArgs = {
		uri: mine.uri,
		createdAt: mine.createdAt,
		body: mine.body,
		placeholder: "Edit your comment. Markdown is supported.",
		submitLabel: "Save",
		submitIcon: Pencil,
		oncancel: () => undefined
	};

	const created: string[] = [];
	const pds = (pathname: string, init: RequestInit) => {
		if (pathname.includes("getServiceAuth"))
			return Response.json({ token: "service-auth-jwt" });
		if (!pathname.includes("createRecord")) return new Response(null, { status: 404 });
		const { collection } = JSON.parse(String(init.body)) as { collection: string };
		created.push(collection);
		return Response.json({
			uri: `at://did:plc:alice/${collection}/3lknew`,
			cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
		});
	};
	const servers = () => {
		created.length = 0;
		return installFetch((url) => {
			if (url.host === "bobbin.test")
				return url.pathname.endsWith("awaitRecord")
					? Response.json({ status: "indexed" })
					: Response.json({ error: "NotFound" }, { status: 404 });
			if (url.host !== "knot.test") return undefined;
			return Response.json({
				uri: "at://did:plc:repo/org.tangled.comment/3lkcomment",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		});
	};
	const posting = {
		auth: { respond: pds },
		sveltekit_experimental: {
			state: { page: { data: { publicConfig: { bobbinUrl: "https://bobbin.test" } } } }
		}
	};

	const comment = async (canvasElement: HTMLElement, onsubmitted: unknown) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByPlaceholderText(/add to the discussion/i), "hi");
		await userEvent.click(canvas.getByRole("button", { name: "Comment" }));
		await waitFor(() => expect(onsubmitted).toHaveBeenCalled());
	};

	const { Story } = defineMeta({
		title: "Comment/CommentEditor",
		component: CommentEditor,
		tags: ["autodocs"],
		args: {
			subjectUri: sampleSubjectUri,
			subjectCid: sampleSubjectCid,
			authorDid: mine.authorDid,
			authorHandle: mine.authorHandle,
			markup: sampleMarkup,
			rows: 4,
			placeholder: "Add to the discussion. Markdown is supported.",
			submitLabel: "Comment",
			submitIcon: MessageSquarePlus,
			target: PDS
		}
	});
</script>

<!-- composing a new comment: empty, "Comment" label, no cancel -->
<Story name="Compose" />

<Story
	name="Tab from the text to the submit button"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByPlaceholderText(/add to the discussion/i), "hello");
		await userEvent.tab();
		await expect(canvas.getByRole("button", { name: "Comment" })).toHaveFocus();
	}}
/>

<Story
	name="Commenting subscribes the author"
	args={{ onsubmitted: fn(), target: { knot: knotOf("knot.test"), private: false } }}
	parameters={posting}
	beforeEach={servers}
	play={async ({ canvasElement, args }) => {
		await comment(canvasElement, args.onsubmitted!);
		await waitFor(() => expect(created).toContain("org.tangled.feed.subscription"));
	}}
/>

<Story
	name="Commenting in a private repo subscribes nobody"
	args={{ onsubmitted: fn(), target: { knot: knotOf("knot.test"), private: true } }}
	parameters={posting}
	beforeEach={servers}
	play={async ({ canvasElement, args }) => {
		await comment(canvasElement, args.onsubmitted!);
		await new Promise((resolve) => setTimeout(resolve, 200));
		await expect(created).toEqual([]);
	}}
/>
<!-- editing an existing comment: prefilled body, "Save" label, cancel available -->
<Story name="Editing" args={editArgs} />

<!-- editing then failing to save against a fake agent that rejects -->
<Story
	name="Failed edit"
	args={editArgs}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
	}}
/>

<Story
	name="Composing with several accounts"
	parameters={{ auth: { accounts: 2 } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /comment as bob/i })).toBeVisible()
		);
	}}
/>

<Story
	name="Editing with several accounts"
	args={editArgs}
	parameters={{ auth: { accounts: 2 } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByRole("button", { name: /comment as/i })).toBeNull();
		await waitFor(() => expect(canvas.getByRole("button", { name: "Save" })).toBeVisible());
	}}
/>

<Story
	name="Expired session for the picked account"
	parameters={{ auth: { accounts: 3, expired: ["did:plc:bob"] } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await userEvent.type(canvas.getByPlaceholderText(/add to the discussion/i), "as bob");
		await userEvent.click(canvas.getByRole("button", { name: "Comment" }));
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/session expired/i)
		);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /comment as alice/i })).toBeVisible()
		);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await waitFor(() =>
			expect(canvas.getByRole("menuitem", { name: /charlie/i })).toBeVisible()
		);
		expect(canvas.queryByRole("menuitem", { name: /bob/i })).toBeNull();
	}}
/>
