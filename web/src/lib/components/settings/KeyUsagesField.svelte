<script lang="ts">
	import { KEY_USAGES, type KeyUsage } from "#lib/api/settings.ts";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";

	interface Props {
		usages: KeyUsage[];
		disabled?: boolean;
	}

	let { usages = $bindable(), disabled = false }: Props = $props();

	const labels: Record<KeyUsage, { title: string; description: string }> = {
		auth: { title: "Authentication", description: "Push to repositories over SSH." },
		sign: { title: "Signing", description: "Verify commits signed with this key." }
	};

	const toggle = (usage: KeyUsage, on: boolean) => {
		usages = KEY_USAGES.filter((u) => (u === usage ? on : usages.includes(u)));
	};
</script>

<div class="flex flex-col gap-xs">
	{#each KEY_USAGES as usage (usage)}
		<Checkbox
			class="items-start"
			{disabled}
			bind:checked={() => usages.includes(usage), (on) => toggle(usage, on)}
		>
			<span class="flex flex-col">
				<span class="typography-paragraph-regular text-foreground-default"
					>{labels[usage].title}</span
				>
				<span class="typography-paragraph-regular text-foreground-muted"
					>{labels[usage].description}</span
				>
			</span>
		</Checkbox>
	{/each}
	{#if usages.length === 0}
		<span class="typography-paragraph-regular text-foreground-danger"
			>Pick at least one use for this key.</span
		>
	{/if}
</div>
