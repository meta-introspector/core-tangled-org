import type { Component } from "svelte";
import type { SvelteHTMLElements } from "svelte/elements";
import { tv, type VariantProps } from "tailwind-variants";
import type { TagVariants } from "./Tag.svelte";

/** one token in a rich Input. by itself, a tag is only a word. give it a `field`, and it reads
 *  as a filter, for example `author: eti`. so tags and filters sit in the same array, and the
 *  same action removes both. */
export interface InputTag {
	/** identity: what a duplicate check compares, and what a committed draft becomes */
	value: string;
	/** shown instead of `value`. `value` is still what the field matches against */
	label?: string;
	/** dim prefix inside the chip, which is what turns a tag into a filter */
	field?: string;
	color?: TagVariants["color"];
	icon?: Component<SvelteHTMLElements["svg"]>;
}

/** why the component turned away a draft: the footer names the reason, and a duplicate flashes
 *  the chip it matched. */
export type TagRejection = "duplicate" | "limit" | "invalid";

/** what turns a draft into a chip. pick any mix: `space` suits tags of one word, `comma` suits
 *  values that can hold spaces, and `enter` is the safe default, because it never removes a
 *  character the user wants to type. */
export type TagCommitKey = "enter" | "space" | "comma";

/** the character each key stands for. typing one commits the draft, and a pasted one splits it.
 *  this is why `enter` maps to a newline: a single-line input cannot accept a typed newline, but
 *  it can accept a pasted one. */
export const TAG_COMMIT_CHARS = {
	enter: "\n",
	space: " ",
	comma: ","
} satisfies Record<TagCommitKey, string>;

export const inputField = tv({
	base: "flex items-center rounded-sm border bg-background-default transition-colors",
	variants: {
		size: {
			small: "min-h-8 gap-1.5 px-1.5 py-1 typography-paragraph-small",
			regular: "min-h-9 gap-2 px-2 py-1 typography-paragraph-regular",
			large: "min-h-10 gap-2.5 px-3 py-1 typography-paragraph-large"
		},
		error: {
			false: "border-border-default focus-within:border-border-strong focus-within:ring-1 focus-within:ring-border-strong",
			true: "border-border-danger bg-background-danger-subtle text-foreground-danger focus-within:border-border-focus-danger focus-within:ring-1 focus-within:ring-border-focus-danger"
		},
		disabled: {
			false: "",
			true: "cursor-not-allowed bg-background-inset text-foreground-disabled"
		},
		rich: {
			// tags wrap onto more rows, so the box must be free to grow past the min-h its size
			// sets. items-stretch gives the full height to the tag list, and the list then
			// centers its own rows. that way, one row of tags sits exactly where a plain input's
			// text sits.
			true: "items-center",
			false: ""
		}
	},
	defaultVariants: {
		size: "regular",
		error: false,
		disabled: false,
		rich: false
	}
});

export type InputFieldVariants = VariantProps<typeof inputField>;
