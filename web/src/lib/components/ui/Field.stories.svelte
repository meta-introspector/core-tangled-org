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

<!-- Field wraps any form control via its `children` snippet. -->
<Story name="Default">
	<Field label="Label" subtitle="Subtitle" for="field-default">
		<input
			id="field-default"
			type="text"
			placeholder="Placeholder"
			class="w-full rounded border border-border-default bg-background-default px-3 py-2 text-sm outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
		/>
	</Field>
</Story>

<Story name="LabelOnly">
	<Field label="Label" for="field-label-only">
		<input
			id="field-label-only"
			type="text"
			placeholder="Placeholder"
			class="w-full rounded border border-border-default bg-background-default px-3 py-2 text-sm outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
		/>
	</Field>
</Story>

<Story name="Required">
	<Field label="Label" subtitle="Subtitle" required for="field-required">
		<input
			id="field-required"
			type="text"
			placeholder="Placeholder"
			class="w-full rounded border border-border-default bg-background-default px-3 py-2 text-sm outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
		/>
	</Field>
</Story>

<Story name="WithSelect">
	<Field label="Label" subtitle="Subtitle" for="field-select">
		<Select id="field-select">
			<option value="" disabled selected>Select</option>
			<option value="one">One</option>
			<option value="two">Two</option>
		</Select>
	</Field>
</Story>

<Story name="WithInput">
	<Field label="Label" subtitle="Subtitle" for="field-input">
		<input
			id="field-input"
			type="text"
			placeholder="Placeholder"
			class="w-full rounded border border-border-default bg-background-default px-3 py-2 text-sm outline-none placeholder:text-foreground-placeholder focus:border-border-strong focus:ring-1 focus:ring-border-strong"
		/>
	</Field>
</Story>
