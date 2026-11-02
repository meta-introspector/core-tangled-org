<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Field from "#lib/components/ui/Field.svelte";
	import Select from "#lib/components/ui/Select.svelte";

	const { Story } = defineMeta({
		title: "UI/Field",
		component: Field,
		tags: ["autodocs"],
		argTypes: {
			label: { control: "text" },
			subtitle: { control: "text" },
			required: { control: "boolean" }
		},
		args: {
			label: "Label",
			subtitle: "Subtitle",
			required: false
		}
	});
</script>

<!-- The snippet goes through
     `args` like any other prop, which also keeps it out of the controls' way. -->
{#snippet textInput({ id }: { id: string })}
	<input
		{id}
		type="text"
		placeholder="Placeholder"
		class="w-full rounded-md border border-border-default bg-background-default px-sm py-xs typography-paragraph-small outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
	/>
{/snippet}

{#snippet select({ id }: { id: string })}
	<Select
		{id}
		placeholder="Select"
		options={[
			{ value: "one", label: "One" },
			{ value: "two", label: "Two" }
		]}
	/>
{/snippet}

<Story name="Default" args={{ children: textInput }} />
<Story name="Label only" args={{ subtitle: undefined, children: textInput }} />
<Story name="Required" args={{ required: true, children: textInput }} />
<Story name="With select" args={{ children: select }} />
