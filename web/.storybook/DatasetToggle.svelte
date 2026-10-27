<script lang="ts" generics="T extends string">
	import { addons } from "storybook/preview-api";

	interface Props {
		storyId: string;
		arg: string;
		value: T;
		options: { value: T; label: string }[];
	}

	let { storyId, arg, value, options }: Props = $props();

	// the arg lands in the manager url, so a reload keeps the chosen dataset
	const pick = (next: T) =>
		addons.getChannel().emit("updateStoryArgs", { storyId, updatedArgs: { [arg]: next } });
</script>

<div role="radiogroup" aria-label="Dataset" class="toggle">
	{#each options as option (option.value)}
		<button
			type="button"
			role="radio"
			aria-checked={option.value === value}
			class:active={option.value === value}
			onclick={() => pick(option.value)}
		>
			{option.label}
		</button>
	{/each}
</div>

<style>
	.toggle {
		position: fixed;
		bottom: 12px;
		left: 50%;
		z-index: 2147483647;
		display: flex;
		gap: 2px;
		max-width: calc(100vw - 16px);
		overflow-x: auto;
		padding: 3px;
		border-radius: 9px;
		background: #e5e5e5;
		font:
			12px/1 system-ui,
			sans-serif;
		color: #171717;
		transform: translateX(-50%);
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.15);
	}

	button {
		padding: 6px 10px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: inherit;
		font: inherit;
		white-space: nowrap;
		cursor: pointer;
	}

	button.active {
		background: #fff;
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.12);
	}
</style>
