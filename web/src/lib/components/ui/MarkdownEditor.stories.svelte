<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import { isMac } from "#lib/components/ui/keyLabels.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const { Story } = defineMeta({
		title: "UI/MarkdownEditor",
		component: MarkdownEditor,
		tags: ["autodocs"],
		args: {
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			placeholder: "Describe your issue. Markdown is supported.",
			rows: 8
		}
	});

	const textareaOf = (canvas: PlayContext["canvas"]) =>
		canvas.getByPlaceholderText<HTMLTextAreaElement>(/describe your issue/i);

	const REPO_DID = "did:plc:core";

	const ticketItem = (rkey: string, state: string, title: string, createdAt: string) => ({
		uri: `at://${REPO_DID}/org.tangled.track.ticket/${rkey}`,
		state,
		value: { title: { text: title }, createdAt }
	});

	const installTicketFetch = () =>
		installFetch((url) => {
			if (url.pathname.endsWith("org.tangled.repo.listIssues")) {
				return Response.json({
					items: [
						ticketItem(
							"4780",
							"open",
							"Show more repositories on the trending page",
							"2026-11-10T09:12:00Z"
						),
						ticketItem(
							"4702",
							"completed",
							"Trending page loads slowly",
							"2026-11-02T11:00:00Z"
						)
					]
				});
			}
			if (url.pathname.endsWith("org.tangled.repo.listPulls")) {
				return Response.json({
					items: [
						ticketItem(
							"4774",
							"completed",
							"web: rank trending repositories by recent stars",
							"2026-11-08T16:40:00Z"
						)
					]
				});
			}
			return undefined;
		});

	const ticketPage = {
		sveltekit_experimental: {
			state: {
				page: {
					data: {
						publicConfig: { bobbinUrl: "https://bobbin.example.test" },
						repo: { repoDid: REPO_DID, ownerHandle: "tangled.org", name: "core" }
					}
				}
			}
		}
	};

	const content = "## Hello\n\nThis is a `MarkdownEditor` with some **content**.\n\n- one\n- two";
</script>

<Story name="Empty" />
<Story name="With content" args={{ value: content }} />
<Story name="Preview" args={{ value: content, preview: true }} />
<Story name="Disabled" args={{ value: content, disabled: true }} />
<Story name="Without toolbar" args={{ value: content, toolbar: false }} />
<Story
	name="Keyboard focus order"
	play={async ({ canvas, canvasElement }) => {
		const textarea = textareaOf(canvas);
		(canvasElement.ownerDocument.activeElement as HTMLElement | null)?.blur();
		await userEvent.tab();
		await expect(textarea).toHaveFocus();
		await userEvent.type(textarea, "hello");
		await userEvent.tab();
		await expect(canvasElement).not.toContainElement(
			canvasElement.ownerDocument.activeElement as HTMLElement
		);
		await userEvent.tab({ shift: true });
		await expect(textarea).toHaveFocus();
		await userEvent.tab({ shift: true });
		await expect(canvas.getByRole("switch", { name: "Preview" })).toHaveFocus();
		await userEvent.tab();
		await expect(textarea).toHaveFocus();
	}}
/>
<Story
	name="Selection toolbar"
	args={{ toolbar: "selection", rows: 3 }}
	play={async ({ canvas, canvasElement }) => {
		const textarea = textareaOf(canvas);
		const bar = () =>
			canvasElement.ownerDocument.querySelector<HTMLElement>('[role="toolbar"][popover]')!;
		await userEvent.type(textarea, "hello world");
		await expect(canvas.queryByRole("switch", { name: "Preview" })).toBeNull();
		await expect(bar()).not.toBeVisible();
		textarea.setSelectionRange(0, 5);
		textarea.dispatchEvent(new Event("select"));
		await waitFor(() => expect(bar()).toBeVisible());
		await userEvent.click(within(bar()).getByRole("button", { name: "Bold" }));
		await expect(textarea).toHaveValue("**hello** world");
		await expect(textarea).toHaveFocus();
		await userEvent.keyboard("{Escape}");
		await waitFor(() => expect(bar()).not.toBeVisible());
		textarea.setSelectionRange(0, 0);
		textarea.dispatchEvent(new Event("select"));
		await waitFor(() => expect(bar()).not.toBeVisible());
	}}
/>
<Story
	name="Selection toolbar blocks"
	args={{ toolbar: "selection", rows: 3 }}
	play={async ({ canvas, canvasElement }) => {
		const textarea = textareaOf(canvas);
		const bar = () =>
			canvasElement.ownerDocument.querySelector<HTMLElement>('[role="toolbar"][popover]')!;
		await userEvent.type(textarea, "one{Enter}two");
		textarea.setSelectionRange(0, 7);
		textarea.dispatchEvent(new Event("select"));
		await waitFor(() => expect(bar()).toBeVisible());
		await userEvent.click(within(bar()).getByRole("button", { name: "Bulleted list" }));
		await expect(textarea).toHaveValue("- one\n- two");
		await userEvent.click(within(bar()).getByRole("button", { name: "Quote" }));
		await expect(textarea).toHaveValue("> - one\n> - two");
		await userEvent.click(within(bar()).getByRole("button", { name: "Quote" }));
		await expect(textarea).toHaveValue("- one\n- two");
	}}
/>
<Story
	name="Slash commands"
	args={{ toolbar: "selection", rows: 3 }}
	play={async ({ canvas }) => {
		const textarea = textareaOf(canvas);
		const commands = () => within(document.body).queryByRole("listbox", { name: "Formatting" });
		await userEvent.type(textarea, "/");
		const list = await waitFor(() => commands()!);
		const options = within(list).getAllByRole("option");
		await expect(options[0]).toHaveTextContent("Heading 1");
		await userEvent.keyboard("{ArrowUp}");
		const last = options[options.length - 1];
		await expect(last).toHaveAttribute("aria-selected", "true");
		await waitFor(() => {
			const box = list.getBoundingClientRect();
			const item = last.getBoundingClientRect();
			expect(item.bottom).toBeLessThanOrEqual(box.bottom + 1);
		});
		await userEvent.keyboard("{Escape}");
		await userEvent.clear(textarea);
		await userEvent.type(textarea, "title{Enter}/h2");
		await waitFor(() => expect(within(commands()!).getAllByRole("option")).toHaveLength(1));
		await userEvent.keyboard("{Enter}");
		await expect(textarea).toHaveValue("title\n## ");
		await userEvent.clear(textarea);
		await userEvent.type(textarea, "/hr{Enter}");
		await expect(textarea).toHaveValue("---");
		await userEvent.clear(textarea);
		await userEvent.type(textarea, "/zzz");
		await waitFor(() => expect(list.closest("[popover]")).not.toBeVisible());
		await userEvent.keyboard("{Enter}");
		await expect(textarea).toHaveValue("/zzz\n");
	}}
/>
<Story
	name="Without slash commands"
	play={async ({ canvas }) => {
		await userEvent.type(textareaOf(canvas), "/");
		const panel = document.body.querySelector('[role="listbox"]')?.closest("[popover]");
		await expect(panel).not.toBeVisible();
	}}
/>
<Story
	name="Formatting"
	play={async ({ canvas }) => {
		const textarea = textareaOf(canvas);
		await userEvent.type(textarea, "hello");
		textarea.setSelectionRange(0, 5);
		await userEvent.click(canvas.getByRole("button", { name: "Bold" }));
		await expect(textarea).toHaveValue("**hello**");
		await userEvent.keyboard(isMac() ? "{Meta>}i{/Meta}" : "{Control>}i{/Control}");
		await expect(textarea).toHaveValue("**_hello_**");
	}}
/>
<Story
	name="Preview fits its content"
	args={{ value: "Hello" }}
	play={async ({ canvas }) => {
		const textarea = textareaOf(canvas);
		const field = textarea.parentElement!;
		const body = field.parentElement!;
		const toggle = canvas.getByRole("switch", { name: "Preview" });
		const shown = async () => {
			await userEvent.click(toggle);
			await waitFor(() => expect(textarea).not.toBeVisible(), { timeout: 5000 });
			return field.nextElementSibling as HTMLElement;
		};

		const resting = field.offsetHeight;
		textarea.style.height = "400px";
		await expect((await shown()).offsetHeight).toBe(resting);
		await userEvent.click(toggle);
		await expect(field.offsetHeight).toBe(400);

		textarea.style.height = "120px";
		textarea.value = `${content}\n\n${"More text.\n\n".repeat(40)}`;
		textarea.dispatchEvent(new Event("input", { bubbles: true }));
		const pane = await shown();
		await expect(pane.offsetHeight).toBe(
			pane.querySelector<HTMLElement>(".markup")!.offsetHeight
		);
		await expect(pane.offsetHeight).toBeGreaterThan(400);
		await expect(body.offsetHeight).toBe(pane.offsetHeight);
		await userEvent.click(toggle);
		await expect(field.offsetHeight).toBe(120);
	}}
/>
<Story
	name="List menu"
	play={async ({ canvas }) => {
		const trigger = canvas.getByRole("button", { name: "List" });
		const tip = () =>
			Array.from(document.querySelectorAll<HTMLElement>('[role="tooltip"]')).find(
				(bubble) => bubble.textContent?.trim() === "List"
			);
		await userEvent.hover(trigger);
		await waitFor(() => expect(tip()?.matches(":popover-open")).toBe(true));
		await userEvent.click(trigger);
		await waitFor(() => expect(canvas.getByRole("menu")).toBeVisible());
		await waitFor(() => expect(tip()?.matches(":popover-open")).toBe(false));
	}}
/>

<Story
	name="Bound mentions"
	args={{
		value: "@ada.test fixed #issue/12. `@code.test #99` #unknown/path",
		preview: true,
		markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
		mentions: [
			{
				$type: "org.tangled.markup.markdown#mentionUser",
				handle: "ada.test",
				did: "did:plc:original"
			},
			{
				$type: "org.tangled.markup.markdown#mentionRecord",
				label: "issue/12",
				record: {
					uri: "at://did:plc:repo/org.tangled.track.ticket/12",
					cid: "bafyticket"
				}
			}
		]
	}}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("link", { name: "@ada.test" })).toHaveAttribute(
				"href",
				"/did%3Aplc%3Aoriginal"
			)
		);
		await expect(canvas.getByRole("link", { name: "#issue/12" })).toHaveAttribute(
			"href",
			"/did%3Aplc%3Arepo/issues/12"
		);
		await expect(canvas.queryByRole("link", { name: "#unknown/path" })).toBeNull();
		await expect(canvas.queryByRole("link", { name: "@code.test" })).toBeNull();
	}}
/>

<Story
	name="Public mentions with an existing session"
	parameters={{ auth: { scope: "atproto" } }}
	args={{ value: "thanks @public-mentions.test" }}
	play={async ({ canvas }) => {
		const original = window.fetch;
		const requests: RequestInit[] = [];
		window.fetch = (async (input, init) => {
			const url = new URL(input instanceof Request ? input.url : String(input));
			if (url.hostname !== "bobbin.example.test") return original(input, init);
			requests.push(init ?? {});
			return Response.json({
				did: "did:plc:publicmention",
				handle: "public-mentions.test",
				pds: "https://pds.example.test"
			});
		}) as typeof fetch;
		try {
			await userEvent.click(canvas.getByRole("switch", { name: "Preview" }));
			await waitFor(() =>
				expect(canvas.getByRole("link", { name: "@public-mentions.test" })).toHaveAttribute(
					"href",
					"/did%3Aplc%3Apublicmention"
				)
			);
			await expect(requests).toHaveLength(1);
			await expect(new Headers(requests[0].headers).has("authorization")).toBe(false);
		} finally {
			window.fetch = original;
		}
	}}
/>
<Story
	name="Ticket references"
	parameters={ticketPage}
	beforeEach={installTicketFetch}
	play={async ({ canvas }) => {
		const textarea = textareaOf(canvas);
		await userEvent.type(textarea, "Ships with #47");
		const suggestions = canvas.getByRole("listbox", { name: "Suggestions" });
		await waitFor(() => expect(within(suggestions).getAllByRole("option")).toHaveLength(3));
		await expect(canvas.queryByRole("listbox", { name: "Show reference as" })).toBeNull();
		await userEvent.keyboard("{Enter}");
		await expect(textarea).toHaveValue("Ships with #4780 ");
	}}
/>
