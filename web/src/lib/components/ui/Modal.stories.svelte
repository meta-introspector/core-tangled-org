<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fireEvent, within } from "storybook/test";
	import Button from "#lib/components/ui/Button.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";

	let pageClicks = $state(0);

	const { Story } = defineMeta({
		title: "UI/Modal",
		component: Modal,
		tags: ["autodocs"]
	});
</script>

{#snippet body()}
	<p class="typography-paragraph-small text-foreground-subtle">
		Anything can go in here — a form, a confirmation, a summary.
	</p>
{/snippet}

{#snippet actions()}
	<Button variant="default" class="flex-1">Cancel</Button>
	<Button variant="primary" class="flex-1">Confirm</Button>
{/snippet}

<Story name="Default" asChild>
	<Modal open title="Delete this branch?" description="This cannot be undone." footer={actions}>
		{@render body()}
	</Modal>
</Story>

<Story name="Wide" asChild>
	<Modal open size="wide" title="Wide panel" footer={actions}>
		{@render body()}
	</Modal>
</Story>

<Story name="Body only" asChild>
	<Modal open>
		{@render body()}
	</Modal>
</Story>

<Story name="Drawer" asChild>
	<Modal
		open
		drawer
		title="Delete this branch?"
		description="This cannot be undone."
		footer={actions}
	>
		{@render body()}
	</Modal>
</Story>

<Story
	name="Dismissing click stays on the backdrop"
	asChild
	play={async ({ canvasElement }) => {
		pageClicks = 0;
		const behind = within(canvasElement).getByRole("button", { name: "Behind the modal" });
		const dialog = document.querySelector<HTMLDialogElement>("dialog[open]")!;
		const box = dialog.getBoundingClientRect();
		const backdrop = { clientX: box.left - 1, clientY: box.top - 1 };
		await fireEvent.pointerDown(dialog, backdrop);
		dialog.close();
		await fireEvent.click(behind);
		await expect(pageClicks).toBe(0);
		await fireEvent.click(behind);
		await expect(pageClicks).toBe(1);
		await fireEvent.pointerDown(dialog, backdrop);
		await fireEvent.keyDown(window, { key: "Enter" });
		await fireEvent.click(behind);
		await expect(pageClicks).toBe(2);
	}}
>
	<button type="button" onclick={() => pageClicks++}>Behind the modal</button>
	<Modal open drawer title="Delete this branch?">
		{@render body()}
	</Modal>
</Story>
