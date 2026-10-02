<script lang="ts">
	import ArrowRight from "$icon/arrow-right";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";

	interface Props {
		label?: string;
		class?: string;
	}

	let { label = "Join now", class: className = "" }: Props = $props();
</script>

<form
	method="get"
	action="/signup"
	class="flex w-full items-center gap-2xs rounded-[calc(var(--radius-md)+var(--spacing)+1px)] border border-border-default bg-background-default p-1 shadow-small transition-[border-color] duration-200 focus-within:border-border-strong {className}"
>
	<Input
		type="email"
		name="id"
		size="large"
		required
		label="Email"
		placeholder="you@example.com"
		class="min-w-0 flex-1 border-transparent bg-transparent px-md focus-within:border-transparent focus-within:ring-0 hover:border-transparent"
	/>
	<Button
		type="submit"
		variant="primary"
		size="large"
		icon={ArrowRight}
		iconSide="right"
		insetShadow={true}
	>
		{label}
	</Button>
</form>
