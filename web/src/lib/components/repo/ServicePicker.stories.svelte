<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ServicePicker, { OTHER_SERVICE } from "#lib/components/repo/ServicePicker.svelte";

	const { Story } = defineMeta({
		title: "Repo/ServicePicker",
		component: ServicePicker,
		tags: ["autodocs"],
		args: {
			kind: "knot",
			hosts: Promise.resolve(["knot1.tangled.sh", "knot.example.com"]),
			official: "knot1.tangled.sh",
			choice: "knot1.tangled.sh",
			address: "",
			remember: true
		}
	});
</script>

<Story name="Knot" />
<Story
	name="Spindle"
	args={{
		kind: "spindle",
		hosts: Promise.resolve(["spindle.tangled.sh", "ci.example.org"]),
		official: "spindle.tangled.sh",
		none: "No spindle",
		choice: ""
	}}
/>
<Story name="Other host" args={{ choice: OTHER_SERVICE, address: "git.example.org" }} />
<Story name="Loading" args={{ hosts: new Promise<string[]>(() => {}) }} />
