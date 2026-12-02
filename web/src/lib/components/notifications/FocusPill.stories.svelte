<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import Button from "#lib/components/ui/Button.svelte";
	import FocusPill from "#lib/components/notifications/FocusPill.svelte";

	const { Story } = defineMeta({
		title: "Notifications/FocusPill",
		component: FocusPill,
		args: {
			href: "/owner.test/repo/issues/1",
			remaining: 3,
			offTrack: false,
			onExit: fn(),
			onNext: fn()
		}
	});
</script>

<script lang="ts">
	let focusing = $state(false);
	let remaining = $state(3);
	let offTrack = $state(false);

	const begin = () => {
		remaining = 3;
		offTrack = false;
		focusing = true;
	};

	const next = () => {
		if (remaining === 0) focusing = false;
		else remaining -= 1;
	};
</script>

<Story name="Focusing" />

<Story name="Last item" args={{ remaining: 0 }} />

<Story name="Off track" args={{ offTrack: true }} />

<Story name="Session" asChild>
	<div class="flex gap-xs p-md">
		<Button variant="primary" onclick={begin}>Begin</Button>
		<Button onclick={() => (offTrack = !offTrack)}>Toggle off track</Button>
	</div>
	{#if focusing}
		<FocusPill
			href="/owner.test/repo/issues/1"
			{remaining}
			{offTrack}
			onExit={() => (focusing = false)}
			onNext={next}
		/>
	{/if}
</Story>
