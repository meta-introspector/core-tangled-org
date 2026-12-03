<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import StringForm from "#lib/components/strings/StringForm.svelte";

	const noop = () => undefined;

	const { Story } = defineMeta({
		title: "Strings/StringForm",
		component: StringForm,
		tags: ["autodocs"],
		args: {
			mode: "create",
			filename: "hello.rs",
			description: "a tiny snippet",
			content: 'fn main() {\n\tprintln!("hello");\n}',
			bobbinUrl: "https://bobbin.tangled.local",
			onsaved: noop,
			oncancel: noop
		}
	});
</script>

<Story name="Create" />

<Story
	name="Find and replace uses Tangled icons"
	play={async ({ canvasElement }) => {
		const host = canvasElement.querySelector("diffs-container");
		const editable = await waitFor(() => {
			const element = host?.shadowRoot?.querySelector<HTMLElement>('[contenteditable="true"]');
			if (!element) throw new Error("Editor is not ready");
			return element;
		});
		await userEvent.click(editable);
		await userEvent.keyboard("{Control>}{Alt>}f{/Alt}{/Control}");
		await waitFor(async () => {
			const icons = host?.shadowRoot?.querySelectorAll<SVGElement>("[data-search-icon] > svg");
			await expect(icons).toHaveLength(8);
			for (const icon of icons ?? []) {
				await expect(getComputedStyle(icon).maskImage).toContain("data:image/svg+xml");
			}
		});
	}}
/>

<Story
	parameters={{ auth: { accounts: 2 } }}
	name="Publishing as another account"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /publish as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /publish as bob/i })).toBeVisible()
		);
	}}
/>

<Story
	parameters={{ auth: { accounts: 2 } }}
	name="Editing has no picker"
	args={{ mode: "edit", rkey: "3l7abc" }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByRole("button", { name: /publish as/i })).toBeNull();
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Save changes" })).toBeVisible()
		);
	}}
/>
