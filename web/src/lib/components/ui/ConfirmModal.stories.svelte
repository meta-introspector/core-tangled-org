<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";

	const { Story } = defineMeta({
		title: "UI/ConfirmModal",
		component: ConfirmModal,
		tags: ["autodocs"],
		args: {
			open: true,
			title: "Delete this?",
			description: "This cannot be undone.",
			confirmLabel: "Delete",
			onconfirm: fn()
		}
	});
</script>

<Story name="Default" />

<Story name="Loading" args={{ loading: true }} />

<Story
	name="Primary confirm"
	args={{
		variant: "primary",
		title: "Publish this site?",
		description: "It becomes reachable at its domain right away.",
		confirmLabel: "Publish"
	}}
/>
