<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Field from "./Field.svelte";
	import Select from "./Select.svelte";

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

<!-- Field wraps any form control via its `children` snippet, which receives the id the
     label points at, so the control never has to hardcode one. The snippet goes through
     `args` like any other prop, which also keeps it out of the controls' way. -->
{#snippet textInput({ id }: { id: string })}
	<input
		{id}
		type="text"
		placeholder="Placeholder"
		class="w-full rounded-sm border border-border-default bg-background-default px-3 py-2 typography-paragraph-small outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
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
<Story name="LabelOnly" args={{ subtitle: undefined, children: textInput }} />
<Story name="Required" args={{ required: true, children: textInput }} />
<Story name="WithSelect" args={{ children: select }} />
