<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationToast from "./NotificationToast.svelte";
	import { notifications } from "./mock";

	const mention = notifications[0];
	const created = notifications[1];
	const starred = notifications[2];
	const followed = notifications[4];
	const merged = notifications[6];

	const { Story } = defineMeta({
		title: "Notifications/NotificationToast",
		component: NotificationToast,
		tags: ["autodocs"],
		args: { notification: mention }
	});

	// sonner caps the stack at 26rem, so a bare card needs the same room around it
	const frame = "w-104";
</script>

<script lang="ts">
	import Button from "$lib/components/ui/Button.svelte";
	import Toaster from "$lib/components/ui/Toaster.svelte";
	import { showNotificationToast } from "./toast";

	const samples = [mention, created, starred, followed, merged];

	let fired = 0;

	const fire = () => {
		const source = samples[fired % samples.length];
		fired += 1;
		showNotificationToast({ ...source, id: 900 + fired, createdAt: new Date().toISOString() });
	};
</script>

<Story name="Mention" args={{ notification: mention }}>
	{#snippet template(args)}
		<div class={frame}><NotificationToast {...args} /></div>
	{/snippet}
</Story>

<Story name="Pull opened" args={{ notification: created }}>
	{#snippet template(args)}
		<div class={frame}><NotificationToast {...args} /></div>
	{/snippet}
</Story>

<Story name="Star" args={{ notification: starred }}>
	{#snippet template(args)}
		<div class={frame}><NotificationToast {...args} /></div>
	{/snippet}
</Story>

<Story name="Follow" args={{ notification: followed }}>
	{#snippet template(args)}
		<div class={frame}><NotificationToast {...args} /></div>
	{/snippet}
</Story>

<Story name="Merged pull" args={{ notification: merged }}>
	{#snippet template(args)}
		<div class={frame}><NotificationToast {...args} /></div>
	{/snippet}
</Story>

<Story name="In the stack">
	{#snippet template()}
		<Toaster />
		<Button variant="default" onclick={fire}>Send a notification</Button>
	{/snippet}
</Story>
