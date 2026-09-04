<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import AvatarPicker from "$lib/components/ui/AvatarPicker.svelte";

	const { Story } = defineMeta({
		title: "UI/AvatarPicker",
		component: AvatarPicker,
		tags: ["autodocs"]
	});

	// a tiny 1x1 transparent PNG, just enough for the preview <img> to render
	// something rather than a broken-image icon.
	const PNG_BASE64 =
		"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
	const samplePng = () =>
		new File([Uint8Array.from(atob(PNG_BASE64), (c) => c.charCodeAt(0))], "avatar.png", {
			type: "image/png"
		});
</script>

<!-- fills its container's width (staying circular via aspect-square), so stories need
     to constrain that width themselves rather than letting it stretch full-bleed. -->
<Story name="Empty" asChild>
	<div class="w-48">
		<AvatarPicker />
	</div>
</Story>

<!-- seeding `file` drives the same $effect a real pick() would, so the preview renders
     for real rather than needing a mocked internal state. -->
<Story name="With preview" asChild>
	<div class="w-48">
		<AvatarPicker file={samplePng()} />
	</div>
</Story>
