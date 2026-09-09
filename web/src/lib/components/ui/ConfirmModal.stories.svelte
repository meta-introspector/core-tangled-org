<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";

	const { Story } = defineMeta({
		title: "UI/ConfirmModal",
		component: ConfirmModal,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<ConfirmModal
		open
		title="Delete this?"
		description="This cannot be undone."
		confirmLabel="Delete"
		onconfirm={() => {}}
	/>
</Story>

<Story name="Loading" asChild>
	<ConfirmModal
		open
		title="Delete this?"
		description="This cannot be undone."
		confirmLabel="Delete"
		loading
		onconfirm={() => {}}
	/>
</Story>

<Story name="Primary confirm" asChild>
	<ConfirmModal
		open
		variant="primary"
		title="Publish this site?"
		description="It becomes reachable at its domain right away."
		confirmLabel="Publish"
		onconfirm={() => {}}
	/>
</Story>
