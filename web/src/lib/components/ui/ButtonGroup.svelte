<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import type { ButtonVariants } from "$lib/components/ui/Button.svelte";

	export const buttonGroup = tv({
		base: "inline-flex items-center",
		variants: {
			spaced: {
				true: "gap-xs",
				false: ""
			},
			segmented: {
				true: [
					"items-stretch rounded-md bg-background-inset p-0.5 ring ring-border-default/70 dark:bg-background-canvas",
					"[--seg-inset:4px] *:[--btn-radius:calc(var(--radius-md)-2px)]",
					"[&>*:focus-visible]:-outline-offset-2"
				],
				false: ""
			},
			direction: {
				horizontal: [""],
				vertical: ["flex-col"]
			}
		},
		compoundVariants: [
			{
				spaced: false,
				segmented: false,
				class: [
					"relative items-stretch gap-none overflow-hidden rounded-md bg-background-subtle dark:bg-background-canvas",
					"after:pointer-events-none after:absolute after:inset-0 after:z-20 after:rounded-md after:border after:border-border-default after:content-['']",
					"*:relative *:border-y-transparent",
					"[&>*:not(:first-child)]:-ml-px [&>*:not(:first-child)]:[--btn-radius-l:0px]",
					"[&>*:not(:last-child)]:[--btn-radius-r:0px]",
					// a Dropdown keeps its trigger one level down, and the radius vars only
					// inherit that far — Button re-declares them on itself, so the wrapper's
					// value loses. reach the nested trigger directly.
					"[&>*>button]:border-y-transparent",
					"[&>*:not(:first-child)>button]:[--btn-radius-l:0px]",
					"[&>*:not(:last-child)>button]:[--btn-radius-r:0px]",
					"[&>*:not([data-variant=ghost])]:z-10",
					"[&>*:focus-visible]:-outline-offset-2"
				]
			}
		],
		defaultVariants: {
			spaced: false,
			segmented: false,
			direction: "horizontal"
		}
	});

	export type ButtonGroupVariants = VariantProps<typeof buttonGroup>;

	export function segmentProps(
		selected: boolean,
		collapsible = false
	): {
		variant: ButtonVariants["variant"];
		class?: string;
	} {
		return selected
			? {
					variant: "default",
					class: "border-alpha-dark-10 shadow-sm hover:bg-background-default"
				}
			: {
					variant: "ghost",
					class: [
						"text-foreground-muted hover:bg-transparent hover:text-foreground-default",
						collapsible && "max-sm:pr-2.25"
					]
						.filter(Boolean)
						.join(" ")
				};
	}

	export function segmentLabel(selected: boolean): string | undefined {
		return selected ? undefined : "max-sm:sr-only";
	}
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		spaced?: ButtonGroupVariants["spaced"];
		segmented?: ButtonGroupVariants["segmented"];
		direction?: ButtonGroupVariants["direction"];
		class?: string;
		children: Snippet;
	}

	let {
		spaced = false,
		segmented = false,
		direction = "horizontal",
		class: className,
		children,
		...rest
	}: Props = $props();

	const classes = $derived(buttonGroup({ spaced, segmented, direction, class: className }));
</script>

<div class={classes} {...rest}>
	{@render children()}
</div>
