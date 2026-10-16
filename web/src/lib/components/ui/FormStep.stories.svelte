<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import FormStepDisclosure from "#lib/components/ui/FormStepDisclosure.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Radio from "#lib/components/ui/Radio.svelte";

	const { Story } = defineMeta({
		title: "UI/FormStep",
		component: FormStep,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<FormStep step={1} title="Details" description="Basic repository information.">
		<Input placeholder="repository-name" />
	</FormStep>
</Story>

<Story name="Sequence" asChild>
	<form class="max-w-narrow">
		<FormStep step={1} title="Details" description="Basic repository information.">
			<Input placeholder="repository-name" />
		</FormStep>
		<FormStep step={2} title="Configuration" description="Repository settings and hosting.">
			<Input value="main" />
		</FormStep>
		<FormStepDisclosure title="Advanced" last>
			<Radio value="" group="" name="spindle">No spindle</Radio>
		</FormStepDisclosure>
	</form>
</Story>

<Story name="Disclosure" asChild>
	<FormStepDisclosure title="Advanced" connected={false}>
		<Radio value="" group="" name="spindle">No spindle</Radio>
	</FormStepDisclosure>
</Story>
