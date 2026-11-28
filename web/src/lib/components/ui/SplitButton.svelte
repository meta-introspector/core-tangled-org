<script module lang="ts">
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	export interface SplitButtonOption {
		label: string;
		description?: string;
		icon?: Component<SvelteHTMLElements["svg"]>;
		onclick?: () => void;
		danger?: boolean;
		disabled?: boolean;
	}
</script>

<script lang="ts">
	import ChevronDown from "$icon/chevron-down";
	import { cn } from "tailwind-variants";
	import Button, { buttonIcon, type ButtonVariants } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Dropdown, {
		type DropdownProps,
		type DropdownVariants
	} from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";

	interface Props {
		options: SplitButtonOption[];
		/** index of the armed option; two-way, so a caller can react to the choice */
		selected?: number;
		variant?: ButtonVariants["variant"];
		size?: ButtonVariants["size"];
		align?: DropdownVariants["align"];
		side?: DropdownProps["side"];
		menuLabel?: string;
		menuClass?: string;
		disabled?: boolean;
		loading?: boolean;
		class?: string;
		testid?: string;
	}

	let {
		options,
		selected = $bindable(0),
		variant = "default",
		size,
		align = "right",
		side,
		menuLabel = "More options",
		menuClass,
		disabled = false,
		loading = false,
		class: className,
		testid
	}: Props = $props();

	// options can be built from a filtered list, so neither an empty array nor a
	// stale index may reach options[selected]
	const picked = $derived(options[Math.min(Math.max(selected, 0), options.length - 1)]);
	const current = $derived(
		picked?.disabled ? (options.find((option) => !option.disabled) ?? picked) : picked
	);
</script>

{#if current}
	<ButtonGroup
		class={cn(
			(variant === "primary" || variant === "destructive") && "after:hidden",
			size === "small" && "rounded-sm after:rounded-sm",
			size === "mini" && "rounded-(--radius) after:rounded-(--radius)",
			className
		)}
		data-testid={testid}
	>
		<Button
			data-testid="primaryAction"
			class="flex-1"
			{variant}
			{size}
			{disabled}
			{loading}
			icon={current.icon}
			onclick={current.onclick}
		>
			<span>{current.label}</span>
		</Button>
		<!-- the menu stays open even when the armed option is disabled, so a caller
		     can gate one option (a conflicting merge, say) without trapping the user -->
		<Dropdown
			variant="button"
			square
			buttonVariant={variant}
			{size}
			{align}
			{side}
			label={menuLabel}
			{menuClass}
			testid="options"
		>
			{#snippet trigger()}
				<ChevronDown class={buttonIcon({ size })} />
			{/snippet}
			{#each options as option, index (option.label)}
				<DropdownItem
					data-testid="option"
					data-index={index}
					icon={option.icon}
					danger={option.danger}
					disabled={option.disabled}
					class={option.description ? "disabled:text-foreground-default" : undefined}
					{size}
					onclick={() => (selected = index)}
				>
					{#if option.description}
						<span class="flex flex-col">
							<span>{option.label}</span>
							<span class="typography-paragraph-small text-foreground-subtle"
								>{option.description}</span
							>
						</span>
					{:else}
						{option.label}
					{/if}
				</DropdownItem>
			{/each}
		</Dropdown>
	</ButtonGroup>
{/if}
