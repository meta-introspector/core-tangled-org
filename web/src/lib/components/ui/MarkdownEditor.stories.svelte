<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import { editorLine, scrollEditorToLine } from "#lib/components/ui/markdownScroll.ts";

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

	const sections = Array.from(
		{ length: 60 },
		(_, index) => `## Section ${index}\n\nParagraph ${index}.\n`
	).join("\n");

	const offsetIn = (pane: HTMLElement, element: Element) =>
		element.getBoundingClientRect().top - pane.getBoundingClientRect().top;

	const content = "## Hello\n\nThis is a `MarkdownEditor` with some **content**.\n\n- one\n- two";
</script>

<Story name="Empty" />
<Story name="With content" args={{ value: content }} />
<Story name="Preview" args={{ value: content, preview: true }} />
<Story name="Disabled" args={{ value: content, disabled: true }} />
<Story name="Without toolbar" args={{ value: content, toolbar: false }} />
<Story
	name="Formatting"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const textarea = canvas.getByPlaceholderText<HTMLTextAreaElement>(/describe your issue/i);
		await userEvent.type(textarea, "hello");
		textarea.setSelectionRange(0, 5);
		await userEvent.click(canvas.getByRole("button", { name: "Bold" }));
		await expect(textarea).toHaveValue("**hello**");
		await userEvent.keyboard("{Control>}i{/Control}");
		await expect(textarea).toHaveValue("**_hello_**");
	}}
/>
<Story
	name="Preview keeps height"
	args={{ value: `${content}\n\n${"More text.\n\n".repeat(40)}` }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const textarea = canvas.getByPlaceholderText<HTMLTextAreaElement>(/describe your issue/i);
		textarea.style.height = "240px";
		const field = textarea.parentElement!;
		const height = field.offsetHeight;
		const toggle = canvas.getByRole("switch", { name: "Preview" });
		await userEvent.click(toggle);
		const pane = field.nextElementSibling as HTMLElement;
		await expect(textarea.checkVisibility() || pane.querySelector(".markup") !== null).toBe(
			true
		);
		await expect(pane).not.toHaveTextContent(/rendering/i);
		await waitFor(() => expect(textarea).not.toBeVisible(), { timeout: 5000 });
		await expect(pane.offsetHeight).toBe(height);
		await expect(field.parentElement!.offsetHeight).toBe(height);
		await waitFor(() => expect(pane.scrollHeight).toBeGreaterThan(pane.clientHeight));
		await userEvent.click(toggle);
		await expect(textarea).toBeVisible();
		await expect(field.offsetHeight).toBe(height);
	}}
/>
<Story
	name="Preview keeps scroll position"
	args={{ value: sections }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const textarea = canvas.getByPlaceholderText<HTMLTextAreaElement>(/describe your issue/i);
		const toggle = canvas.getByRole("switch", { name: "Preview" });
		scrollEditorToLine(textarea, 80);
		const editorScroll = textarea.scrollTop;

		const paneOf = () => textarea.parentElement!.nextElementSibling as HTMLElement;
		await userEvent.click(toggle);
		const pane = paneOf();
		await waitFor(() => expect(pane.querySelector('[data-line="80"]')).not.toBeNull(), {
			timeout: 5000
		});
		await waitFor(() =>
			expect(Math.abs(offsetIn(pane, pane.querySelector('[data-line="80"]')!))).toBeLessThan(
				24
			)
		);
		await userEvent.click(toggle);
		await expect(textarea.scrollTop).toBe(editorScroll);

		await userEvent.click(toggle);
		const again = paneOf();
		await waitFor(() =>
			expect(
				Math.abs(offsetIn(again, again.querySelector('[data-line="80"]')!))
			).toBeLessThan(24)
		);
		const scrolled = new Promise((resolve) =>
			again.addEventListener("scroll", resolve, { once: true })
		);
		again.scrollTop += offsetIn(again, again.querySelector('[data-line="160"]')!);
		await scrolled;
		await userEvent.click(toggle);
		await expect(Math.abs(editorLine(textarea) - 160)).toBeLessThan(1);
	}}
/>
<Story
	name="List menu"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const trigger = canvas.getByRole("button", { name: "List" });
		const tip = () =>
			Array.from(document.querySelectorAll<HTMLElement>('[role="tooltip"]')).find(
				(bubble) => bubble.textContent?.trim() === "List"
			);
		await userEvent.hover(trigger);
		await waitFor(() => expect(tip()?.matches(":popover-open")).toBe(true));
		await userEvent.click(trigger);
		await waitFor(() => expect(canvas.getByRole("menu")).toBeVisible());
		await expect(tip()?.matches(":popover-open")).toBe(false);
	}}
/>
