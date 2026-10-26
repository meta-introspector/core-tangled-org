<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import KeysStep from "#lib/components/welcome/KeysStep.svelte";

	const keys = [
		{
			rkey: "3lzkey1",
			name: "my-laptop",
			fingerprint: "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
			createdAt: "2026-10-20T10:00:00.000Z"
		},
		{
			rkey: "3lzkey2",
			name: "work-desktop",
			fingerprint: "SHA256:1zFmCdeP3pGMjD4GqSu6NQ1T4GxW0bZ9GgXcW7h7mEs",
			createdAt: "2026-10-22T10:00:00.000Z"
		}
	];

	const { Story } = defineMeta({
		title: "Welcome/KeysStep",
		component: KeysStep,
		tags: ["autodocs"],
		args: {
			keys,
			onAdd: fn(async () => {}),
			onDelete: fn(async () => {})
		}
	});
</script>

<Story name="With keys" />

<Story name="No keys yet" args={{ keys: [] }} />
