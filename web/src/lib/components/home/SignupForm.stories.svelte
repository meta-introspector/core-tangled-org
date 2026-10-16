<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SignupForm from "#lib/components/home/SignupForm.svelte";

	const { Story } = defineMeta({
		title: "Home/SignupForm",
		component: SignupForm,
		tags: ["autodocs"],
		args: { class: "max-w-narrow" }
	});
</script>

<Story name="Default" />
