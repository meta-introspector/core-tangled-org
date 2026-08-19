<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationsPreview from "./NotificationsPreview.svelte";

	const { Story } = defineMeta({
		title: "Timeline/NotificationsPreview",
		component: NotificationsPreview,
		tags: ["autodocs"],
		args: { signedIn: true }
	});
</script>

<!-- there is no notification item yet, so both stories are empty states -->
<Story name="Empty" />

<Story name="LoggedOut" args={{ signedIn: false }} />
