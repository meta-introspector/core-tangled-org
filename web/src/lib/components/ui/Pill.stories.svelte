<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Hash from "$icon/hash";
	import Pill from "$lib/components/ui/Pill.svelte";

	const { Story } = defineMeta({
		title: "UI/Pill",
		component: Pill,
		tags: ["autodocs"],
		argTypes: {
			tone: {
				control: { type: "inline-radio" },
				options: ["default", "neutral", "success", "danger", "warning", "info", "highlight"]
			}
		},
		args: {
			tone: "default"
		}
	});
</script>

<Story name="Default">Pill</Story>
<Story name="Neutral" args={{ tone: "neutral" }}>Default</Story>
<Story name="Success" args={{ tone: "success" }}>Passed</Story>
<Story name="Danger" args={{ tone: "danger" }}>Failed</Story>
<Story name="Warning" args={{ tone: "warning" }}>Timed out</Story>
<Story name="Info" args={{ tone: "info" }}>Primary</Story>
<Story name="Highlight" args={{ tone: "highlight" }}>Interdiff</Story>
<Story name="WithIcon" args={{ icon: Hash }}>topic</Story>
